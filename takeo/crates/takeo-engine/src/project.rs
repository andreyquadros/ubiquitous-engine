//! The project folder: creating, opening with repair, saving without ever leaving half a file, and bringing files in.

use crate::{Error, Result};
use anyhow::{bail, Context};
use serde_json::Value;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use takeo_core::model::*;
use takeo_core::ops::{repair, validate};
use takeo_core::telemetry::Telemetry;
use takeo_core::timeline::{keep_music, TimelineMap};
use takeo_media::MediaError;

pub const DOCUMENT: &str = "project.json";
const EXTENSION: &str = "takeo";
const BACKUPS: &str = "backups";
const MEDIA: &str = "media";
const CACHE: &str = "cache";
/// A copy of the document is kept at most this often, so ten of them reach far enough back to be useful.
const BACKUP_EVERY: Duration = Duration::from_secs(120);
const BACKUPS_KEPT: usize = 10;
/// A document this big is not one of ours; reading it would only fill the memory.
const MAX_DOCUMENT: u64 = 512 << 20;

/// `Name.takeo/`. Saving writes to a temporary file and renames, so a crash never leaves half a project.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectDir {
    pub dir: PathBuf,
}

/// What [`ProjectDir::open_with_notes`] found.
#[derive(Debug, Clone, PartialEq)]
pub struct Opened {
    pub dir: ProjectDir,
    pub project: Project,
    /// What had to be repaired and which files are missing, ready to show. Empty for a healthy project.
    pub notes: Vec<String>,
}

impl ProjectDir {
    /// Creates `parent/<name>.takeo`, adding a number if it exists.
    pub fn create(parent: &Path, name: &str) -> Result<Self> {
        let name = safe_name(name, "Sem título");
        std::fs::create_dir_all(parent)
            .with_context(|| format!("não foi possível criar a pasta {}", parent.display()))?;
        for n in 1..10_000 {
            let dir = parent.join(if n == 1 {
                format!("{name}.{EXTENSION}")
            } else {
                format!("{name} {n}.{EXTENSION}")
            });
            match std::fs::create_dir(&dir) {
                Ok(()) => return Ok(Self { dir }),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => {
                    return Err(e)
                        .with_context(|| format!("não foi possível criar o projeto em {}", dir.display()))
                }
            }
        }
        bail!("já existem projetos demais com o nome {name}")
    }

    /// Accepts the folder or its `project.json`. Repairs what it can and explains what is missing.
    pub fn open(path: &Path) -> Result<(Self, Project)> {
        let o = Self::open_with_notes(path)?;
        for n in &o.notes {
            tracing::warn!(project = %o.dir.dir.display(), "{n}");
        }
        Ok((o.dir, o.project))
    }
    /// `open`, telling what was wrong.
    pub fn open_with_notes(path: &Path) -> Result<Opened> {
        let path = std::path::absolute(path)?;
        let dir = if path.is_dir() {
            path
        } else if path.file_name().is_some_and(|n| n == DOCUMENT) {
            path.parent().map(Path::to_path_buf).unwrap_or(path)
        } else if path.exists() {
            bail!("{} não é um projeto do Takeo", path.display());
        } else {
            return Err(MediaError::NotFound(path).into());
        };
        let me = Self { dir };
        let mut notes = vec![];
        let document = me.dir.join(DOCUMENT);
        let mut project = match read_document(&document) {
            Ok(p) => p,
            // An older copy would silently lose what the newer program wrote.
            Err(e) if e.is::<Error>() => return Err(e),
            Err(e) => {
                let missing = !document.exists();
                let Some((from, p)) = me.newest_backup() else {
                    if missing {
                        bail!("{} não é um projeto do Takeo", me.dir.display());
                    }
                    return Err(e.context("o projeto está danificado e não há cópia de segurança"));
                };
                if !missing {
                    // Kept aside: it may hold work that somebody can still rescue by hand.
                    let aside = me.dir.join("project.damaged.json");
                    if let Err(e) = std::fs::rename(&document, &aside) {
                        tracing::warn!(error = %e, "the damaged document stays where it was");
                    }
                }
                tracing::warn!(error = %format!("{e:#}"), "document unreadable, using a backup");
                notes.push(format!(
                    "O projeto estava danificado e foi recuperado da cópia de segurança {}.",
                    ago(from)
                ));
                p
            }
        };
        let before = notes.len();
        let mut newer = false;
        for_each_path(&mut project, &mut |p, _| {
            newer |= p.starts_with(takeo_scenery::PREFIX) && takeo_scenery::from_path(p).is_none();
            if let Some(clean) = confined(p) {
                notes.push(format!("O caminho {p} saía da pasta do projeto."));
                *p = clean;
            }
        });
        notes.extend(validate(&project));
        if notes.len() > before {
            repair(&mut project);
        }
        if newer {
            // It stays in the document, for when the program is updated.
            notes.push(
                "O fundo é uma paisagem de uma versão mais nova do Takeo: atualize o programa para vê-la."
                    .into(),
            );
        }
        for m in me.missing(&project, false) {
            notes.push(format!("Arquivo não encontrado: {m}"));
        }
        Ok(Opened {
            dir: me,
            project,
            notes,
        })
    }

    pub fn save(&self, p: &Project) -> Result<()> {
        let json = serde_json::to_vec_pretty(p)?;
        let document = self.dir.join(DOCUMENT);
        if let Err(e) = self.back_up(&document) {
            // Not being able to copy the old document is no reason to lose the new one.
            tracing::warn!(error = %e, "no backup made");
        }
        replace(&document, &json).map_err(|e| crate::explain(e.into(), "não foi possível salvar o projeto"))
    }

    fn back_up(&self, document: &Path) -> std::io::Result<()> {
        if !document.exists() {
            return Ok(());
        }
        let mut all = self.backups();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        // A clock that went back must not stop the copies.
        if all
            .last()
            .is_some_and(|(t, _)| *t <= now && now - t < BACKUP_EVERY.as_secs())
        {
            return Ok(());
        }
        let dir = self.dir.join(BACKUPS);
        std::fs::create_dir_all(&dir)?;
        let to = dir.join(format!("project-{now}.json"));
        let part = dir.join(".part");
        std::fs::copy(document, &part)?;
        std::fs::rename(&part, &to)?;
        all.push((now, to));
        all.sort();
        for (_, old) in all.iter().take(all.len().saturating_sub(BACKUPS_KEPT)) {
            std::fs::remove_file(old)?;
        }
        Ok(())
    }
    /// `(seconds since 1970, file)`, oldest first.
    fn backups(&self) -> Vec<(u64, PathBuf)> {
        let mut v: Vec<(u64, PathBuf)> = std::fs::read_dir(self.dir.join(BACKUPS))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let name = e.file_name();
                let t = name
                    .to_str()?
                    .strip_prefix("project-")?
                    .strip_suffix(".json")?
                    .parse()
                    .ok()?;
                Some((t, e.path()))
            })
            .collect();
        v.sort();
        v
    }
    fn newest_backup(&self) -> Option<(u64, Project)> {
        self.backups()
            .into_iter()
            .rev()
            .find_map(|(t, f)| Some((t, read_document(&f).ok()?)))
    }

    /// Where a path of the document is on the disk: always inside the folder, whatever it says.
    pub fn resolve(&self, path: &str) -> PathBuf {
        self.dir.join(inside(path))
    }
    /// Folder for what can be computed again.
    pub fn cache_dir(&self) -> PathBuf {
        self.dir.join(CACHE)
    }

    /// Copies a file into the project and returns its relative path. Pictures, sounds and videos only: anything
    /// else would fail much later, in the middle of an export.
    pub fn import(&self, file: &Path) -> Result<String> {
        let file = std::path::absolute(file)?;
        let meta = match std::fs::metadata(&file) {
            Ok(m) if m.is_file() => m,
            Ok(_) => bail!("{} não é um arquivo", file.display()),
            Err(_) => return Err(MediaError::NotFound(file).into()),
        };
        check_kind(&file)?;
        // Already here (dragged from the project's own folder).
        if let Ok(inner) = file.strip_prefix(&self.dir) {
            return portable(inner);
        }
        let dir = self.dir.join(MEDIA);
        std::fs::create_dir_all(&dir)?;
        let stem = safe_name(&file.file_stem().unwrap_or_default().to_string_lossy(), "arquivo");
        let ext = file
            .extension()
            .map(|e| safe_name(&e.to_string_lossy().to_lowercase(), "bin"))
            .map(|e| format!(".{e}"))
            .unwrap_or_default();
        for n in 1..10_000 {
            let name = if n == 1 {
                format!("{stem}{ext}")
            } else {
                format!("{stem} {n}{ext}")
            };
            let to = dir.join(&name);
            if let Ok(m) = std::fs::metadata(&to) {
                if m.len() == meta.len() && same_content(&file, &to)? {
                    return Ok(format!("{MEDIA}/{name}"));
                }
                continue;
            }
            let part = dir.join(format!(".{}.part", new_id("import")));
            let copied = std::fs::copy(&file, &part).and_then(|_| std::fs::rename(&part, &to));
            if let Err(e) = copied {
                // It may not even have been created.
                let _ = std::fs::remove_file(&part);
                return Err(crate::explain(
                    e.into(),
                    &format!("não foi possível copiar {}", file.display()),
                ));
            }
            return Ok(format!("{MEDIA}/{name}"));
        }
        bail!("já existem arquivos demais com o nome {stem}{ext}")
    }

    /// Imports an existing video as a take.
    pub fn import_video(&self, file: &Path) -> Result<Take> {
        let info = takeo_media::probe(file)?;
        if info.width == 0 || info.height == 0 {
            bail!("{} não tem imagem", file.display());
        }
        if info.duration <= 0 {
            bail!("{} está vazio", file.display());
        }
        let path = self.import(file)?;
        Ok(Take {
            name: file
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
            screen: MediaRef {
                has_audio: info.has_audio,
                ..MediaRef::new(path)
            },
            duration: info.duration,
            width: info.width,
            height: info.height,
            fps: whole_fps(info.fps),
            ..Default::default()
        })
    }

    /// Prefix for the files of the next recording (`take-3`), unused even by one that ended in a crash.
    pub fn next_prefix(&self) -> String {
        let used: Vec<String> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        (1..)
            .map(|n| format!("take-{n}"))
            .find(|p| {
                !used.iter().any(|u| {
                    u.strip_prefix(p.as_str())
                        .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_digit()))
                })
            })
            .unwrap_or_default()
    }

    /// What was recorded of the hand, for the takes that have it. An unreadable file costs the zooms, not the
    /// video: it is reported to `warn` and left out.
    pub fn telemetry(&self, p: &Project, warn: &mut dyn FnMut(String)) -> Vec<(Id, Telemetry)> {
        let mut out = vec![];
        for t in &p.takes {
            let Some(path) = t.telemetry.as_deref().filter(|p| !p.is_empty()) else {
                continue;
            };
            match self.read_telemetry(path) {
                Ok(tel) => out.push((t.id.clone(), tel)),
                Err(e) => warn(format!(
                    "Os movimentos do mouse de “{}” não puderam ser lidos: {e:#}",
                    label(t)
                )),
            }
        }
        out
    }
    pub(crate) fn read_telemetry(&self, path: &str) -> Result<Telemetry> {
        let f = self.resolve(path);
        let len = std::fs::metadata(&f)
            .map_err(|_| MediaError::NotFound(f.clone()))?
            .len();
        if len > MAX_DOCUMENT {
            bail!("arquivo grande demais");
        }
        serde_json::from_slice(&std::fs::read(&f)?).context("arquivo danificado")
    }

    /// Files of the document that are not on the disk. With `used`, only those that the finished video needs.
    pub fn missing(&self, p: &Project, used: bool) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        let mut p = p.clone();
        let on_track: Vec<Id> = p
            .clips
            .iter()
            .filter_map(|c| c.take_id().map(str::to_string))
            .collect();
        for_each_path(&mut p, &mut |path, take| {
            let needed = !used || take.is_none_or(|t| on_track.contains(t));
            let absent = !path.is_empty() && !path.starts_with("builtin:") && !self.resolve(path).is_file();
            if needed && absent && !out.contains(path) {
                out.push(path.clone());
            }
        });
        out
    }
}

pub(crate) fn label(t: &Take) -> &str {
    if t.name.is_empty() {
        "gravação"
    } else {
        &t.name
    }
}
pub(crate) fn whole_fps(fps: f64) -> u32 {
    if fps.is_finite() {
        (fps.round() as u32).clamp(1, 240)
    } else {
        30
    }
}

/// Every path of the document, with the take it belongs to.
fn for_each_path(p: &mut Project, f: &mut dyn FnMut(&mut String, Option<&Id>)) {
    fn background(b: &mut Background, f: &mut dyn FnMut(&mut String, Option<&Id>)) {
        if let Background::Image { path, .. } = b {
            f(path, None);
        }
    }
    for t in &mut p.takes {
        let id = t.id.clone();
        f(&mut t.screen.path, Some(&id));
        for m in [&mut t.camera, &mut t.mic, &mut t.system].into_iter().flatten() {
            f(&mut m.path, Some(&id));
        }
        if let Some(path) = &mut t.telemetry {
            f(path, Some(&id));
        }
    }
    background(&mut p.canvas.background, f);
    if let Some(l) = &mut p.brand.logo {
        f(l, None);
    }
    for c in &mut p.clips {
        if let ClipSource::Card { card } = &mut c.source {
            if let Some(b) = &mut card.background {
                background(b, f);
            }
        }
    }
    for o in &mut p.overlays {
        if let OverlayKind::Image { path, .. } = &mut o.kind {
            f(path, None);
        }
    }
    for m in p.music.iter_mut().filter(|m| !m.path.starts_with("builtin:")) {
        f(&mut m.path, None);
    }
}

/// The parts of a path that stay in the folder. A document may come from someone else, and `../..` or `/home` in it
/// would put files of this computer in the video; on Windows, only looking for `\\server\share` sends the login to
/// that server. Nothing here writes absolute paths: what is brought in is copied.
fn inside(path: &str) -> PathBuf {
    Path::new(path)
        .components()
        .filter(|c| matches!(c, Component::Normal(_)))
        .collect()
}
/// The path as it should have been, when it tries to leave the folder.
fn confined(path: &str) -> Option<String> {
    let p = Path::new(path);
    if p.components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return None;
    }
    portable(&inside(path)).ok()
}
/// With `/` on every system, so that a project can move from Windows to macOS.
fn portable(p: &Path) -> Result<String> {
    let parts: Option<Vec<&str>> = p.components().map(|c| c.as_os_str().to_str()).collect();
    Ok(parts
        .with_context(|| format!("nome de arquivo inválido: {}", p.display()))?
        .join("/"))
}

/// A name that every system accepts.
pub(crate) fn safe_name(s: &str, fallback: &str) -> String {
    let s: String = s
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    // Bytes, because that is what file systems count.
    let mut end = s.len().min(100);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    let s = s[..end].trim_matches(|c: char| c == '.' || c == ' ');
    let base = s.split('.').next().unwrap_or_default().to_uppercase();
    let numbered = |p: &str| {
        base.strip_prefix(p)
            .is_some_and(|n| n.len() == 1 && n.chars().all(|c| c.is_ascii_digit()))
    };
    if s.is_empty() {
        fallback.into()
    } else if matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL") || numbered("COM") || numbered("LPT") {
        format!("_{s}")
    } else {
        s.into()
    }
}

fn read_document(path: &Path) -> Result<Project> {
    if std::fs::metadata(path)?.len() > MAX_DOCUMENT {
        bail!("arquivo grande demais");
    }
    let v: Value = serde_json::from_slice(&std::fs::read(path)?)?;
    let schema = v.get("schema").and_then(Value::as_u64);
    if schema.is_some_and(|s| s > SCHEMA_VERSION as u64) {
        return Err(Error::NewerProject.into());
    }
    // `{}` reads as an empty project, but is not one somebody saved.
    if schema.is_none() {
        bail!("o documento não diz a versão");
    }
    // An older one is complete: what was not in it yet has a default, and there is nothing to tell the person.
    Ok(Project {
        schema: SCHEMA_VERSION,
        ..serde_json::from_value(v)?
    })
}
/// Writes beside the file and renames over it.
pub(crate) fn replace(to: &Path, data: &[u8]) -> std::io::Result<()> {
    let part = to.with_file_name(format!(".{}.part", new_id("save")));
    let written = std::fs::File::create(&part).and_then(|mut f| {
        f.write_all(data)?;
        // Without it the rename may reach the disk before the content, and a power cut leaves an empty file.
        f.sync_all()?;
        drop(f);
        std::fs::rename(&part, to)
    });
    if written.is_err() {
        // It may not even have been created.
        let _ = std::fs::remove_file(&part);
    }
    written
}
fn same_content(a: &Path, b: &Path) -> std::io::Result<bool> {
    use std::io::{BufRead, BufReader};
    let open = |p| Ok::<_, std::io::Error>(BufReader::with_capacity(1 << 20, std::fs::File::open(p)?));
    let (mut a, mut b) = (open(a)?, open(b)?);
    loop {
        let (x, y) = (a.fill_buf()?, b.fill_buf()?);
        let n = x.len().min(y.len());
        if n == 0 {
            return Ok(x.is_empty() && y.is_empty());
        }
        if x[..n] != y[..n] {
            return Ok(false);
        }
        a.consume(n);
        b.consume(n);
    }
}
fn check_kind(file: &Path) -> Result<()> {
    let reader = image::ImageReader::open(file).and_then(|r| r.with_guessed_format());
    if let Ok(r) = reader {
        if r.format().is_some() {
            return match r.into_dimensions() {
                Ok(_) => Ok(()),
                Err(e) => Err(MediaError::Unsupported(format!("{}: {e}", file.display())).into()),
            };
        }
    }
    takeo_media::probe(file)
        .map(|_| ())
        .map_err(|e| anyhow::Error::new(e).context(format!("não dá para usar {}", file.display())))
}

fn ago(t: u64) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let s = now.saturating_sub(t);
    match s {
        0..=119 => "de instantes atrás".into(),
        120..=7199 => format!("de {} minutos atrás", s / 60),
        7200..=172_799 => format!("de {} horas atrás", s / 3600),
        _ => format!("de {} dias atrás", s / 86_400),
    }
}
/// Now, as RFC 3339 in UTC.
fn timestamp() -> String {
    let s = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    rfc3339(s)
}
fn rfc3339(s: i64) -> String {
    // Howard Hinnant's days-to-civil algorithm.
    let z = s.div_euclid(86_400) + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (
        doy - (153 * mp + 2) / 5 + 1,
        if mp < 10 { mp + 3 } else { mp - 9 },
    );
    let y = yoe + era * 400 + i64::from(m <= 2);
    let t = s.rem_euclid(86_400);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        t / 3600,
        t / 60 % 60,
        t % 60
    )
}

// ------------------------------------------------------------------------------------ after recording

/// Preferences of the person that a new project starts with.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NewProject {
    /// What the person called it. Empty uses the name of the folder, which is never shown as a title.
    pub name: String,
    pub brand: BrandKit,
    pub export: ExportSettings,
    /// `None` keeps what the document model suggests.
    pub canvas: Option<Canvas>,
    pub camera: Option<CameraStyle>,
}
impl NewProject {
    /// An empty project with these preferences.
    pub fn project(&self, dir: &ProjectDir) -> Project {
        let auto_name = if self.name.trim().is_empty() {
            dir.dir
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()
        } else {
            String::new()
        };
        let mut p = Project {
            name: if auto_name.is_empty() {
                self.name.trim().into()
            } else {
                auto_name.clone()
            },
            auto_name,
            created_at: timestamp(),
            brand: self.brand.clone(),
            export: self.export.clone(),
            ..Default::default()
        };
        if let Some(c) = &self.canvas {
            p.canvas = c.clone();
        }
        if let Some(c) = &self.camera {
            p.camera = c.clone();
        }
        p
    }
}

/// Adds a take that `takeo-capture` recorded into `dir` (or that was imported) at the end of the project, and
/// saves. Without a project, `new` starts one. What the recorder could not know (sizes, the length of a recording
/// that was interrupted) is read from the files. The automatic edit is a step of its own: [`crate::auto_edit`].
pub fn finish_recording(
    dir: &ProjectDir,
    project: Option<Project>,
    mut take: Take,
    new: &NewProject,
) -> Result<Project> {
    let mut p = project.unwrap_or_else(|| new.project(dir));
    let screen = takeo_media::probe(&dir.resolve(&take.screen.path))
        .context("a gravação da tela não pode ser lida")?;
    if screen.width == 0 || screen.height == 0 {
        bail!("a gravação da tela não tem imagem");
    }
    (take.width, take.height) = (screen.width, screen.height);
    if take.duration <= 0 {
        take.duration = screen.duration + take.screen.offset;
    }
    if take.duration <= 0 {
        bail!("a gravação está vazia");
    }
    if let Some(c) = &take.camera {
        match takeo_media::probe(&dir.resolve(&c.path)) {
            Ok(i) if i.width > 0 => (take.camera_width, take.camera_height) = (i.width, i.height),
            r => {
                // The screen and the voice are still a video.
                tracing::warn!(path = %c.path, error = ?r.err(), "camera file unusable, left out");
                take.camera = None;
            }
        }
    }
    for track in [&mut take.mic, &mut take.system] {
        let bad = track.as_ref().is_some_and(|m| {
            !takeo_media::probe(&dir.resolve(&m.path)).is_ok_and(|i| i.has_audio && i.duration > 0)
        });
        if bad {
            tracing::warn!(?track, "sound file unusable, left out");
            *track = None;
        }
    }
    if take.name.trim().is_empty() {
        take.name = format!("Gravação {}", p.takes.len() + 1);
    }
    while p.takes.iter().any(|t| t.id == take.id) {
        take.id = new_id("take");
    }
    let before = TimelineMap::new(&p).duration;
    p.clips.push(Clip::take(&take.id, 0, take.duration));
    p.takes.push(take);
    let now = TimelineMap::new(&p).duration;
    keep_music(&mut p.music, before, now);
    repair(&mut p);
    dir.save(&p)?;
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use takeo_core::geom::Rect;

    fn picture(at: &Path) {
        image::RgbImage::from_pixel(4, 2, image::Rgb([200, 10, 10]))
            .save(at)
            .unwrap();
    }
    fn folder() -> (tempfile::TempDir, ProjectDir) {
        let t = tempfile::tempdir().unwrap();
        let d = ProjectDir::create(t.path(), "Aula").unwrap();
        (t, d)
    }

    #[test]
    fn names_are_safe_and_never_collide() {
        let t = tempfile::tempdir().unwrap();
        let a = ProjectDir::create(t.path(), "../Aula: 1/2?").unwrap();
        assert_eq!(a.dir, t.path().join("Aula 1 2.takeo"));
        assert_eq!(
            ProjectDir::create(t.path(), "Aula: 1/2").unwrap().dir,
            t.path().join("Aula 1 2 2.takeo")
        );
        for (name, want) in [
            ("", "Sem título"),
            ("..", "Sem título"),
            ("con", "_con"),
            ("Com1.txt", "_Com1.txt"),
            ("Comum", "Comum"),
            ("a\0b\n", "a b"),
        ] {
            assert_eq!(safe_name(name, "Sem título"), want);
        }
        let long = safe_name(&"ção".repeat(200), "x");
        assert!(long.len() <= 100 && !long.is_empty());
    }

    #[test]
    fn what_is_saved_comes_back() {
        let (_t, d) = folder();
        let p = Project {
            name: "Aula".into(),
            ..NewProject::default().project(&d)
        };
        assert_eq!(p.created_at.len(), 20);
        d.save(&p).unwrap();
        let o = ProjectDir::open_with_notes(&d.dir.join(DOCUMENT)).unwrap();
        assert_eq!((o.dir, o.project, o.notes), (d.clone(), p, vec![]));
        assert!(ProjectDir::open(&d.dir).is_ok());
        // No temporary file is left behind.
        assert_eq!(std::fs::read_dir(&d.dir).unwrap().count(), 1);
    }

    #[test]
    fn the_name_of_the_folder_is_not_one_the_person_gave() {
        let (_t, d) = folder();
        let name = |name: &str| {
            let new = NewProject {
                name: name.into(),
                ..Default::default()
            };
            let p = new.project(&d);
            (p.name, p.auto_name)
        };
        assert_eq!(name(" "), ("Aula".into(), "Aula".into()));
        assert_eq!(name(" Aula "), ("Aula".into(), "".into()));
    }
    #[test]
    fn a_damaged_document_is_recovered_and_set_aside() {
        let (_t, d) = folder();
        let mut p = NewProject::default().project(&d);
        d.save(&p).unwrap();
        p.name = "Segunda".into();
        d.save(&p).unwrap(); // Copies the first version.
        p.name = "Terceira".into();
        d.save(&p).unwrap(); // Too soon for another copy.
        assert_eq!(d.backups().len(), 1);
        std::fs::write(d.dir.join(DOCUMENT), &serde_json::to_vec(&p).unwrap()[..200]).unwrap();
        let o = ProjectDir::open_with_notes(&d.dir).unwrap();
        assert_eq!(o.project.name, "Aula");
        assert!(o.notes[0].contains("recuperado"), "{:?}", o.notes);
        assert!(d.dir.join("project.damaged.json").exists());

        // Without a readable copy it says so instead of opening an empty project.
        std::fs::write(d.dir.join(DOCUMENT), "{}").unwrap();
        std::fs::write(&d.backups()[0].1, "nada").unwrap();
        assert!(ProjectDir::open(&d.dir).is_err());
    }

    #[test]
    fn old_backups_go_away() {
        let (_t, d) = folder();
        d.save(&Project::default()).unwrap();
        std::fs::create_dir_all(d.dir.join(BACKUPS)).unwrap();
        for t in 0..30 {
            std::fs::write(d.dir.join(format!("{BACKUPS}/project-{}.json", 1000 + t)), "{}").unwrap();
        }
        d.save(&Project::default()).unwrap();
        let b = d.backups();
        assert_eq!(b.len(), BACKUPS_KEPT);
        assert!(b.last().unwrap().0 > 1_000_000);
    }

    #[test]
    fn a_newer_project_is_refused_and_not_replaced_by_a_backup() {
        let (_t, d) = folder();
        d.save(&Project::default()).unwrap();
        d.save(&Project::default()).unwrap();
        let mut v = serde_json::to_value(Project::default()).unwrap();
        v["schema"] = (SCHEMA_VERSION + 1).into();
        let text = v.to_string();
        std::fs::write(d.dir.join(DOCUMENT), &text).unwrap();
        let e = ProjectDir::open(&d.dir).unwrap_err();
        assert!(e.to_string().contains("versão mais nova"), "{e}");
        assert_eq!(std::fs::read_to_string(d.dir.join(DOCUMENT)).unwrap(), text);
    }

    /// The version before saves only what it knows: with the number that it had, the colours of the camera would be gone
    /// without a word.
    #[test]
    fn what_the_version_before_would_lose_is_saved_with_a_number_that_it_refuses() {
        let (_t, d) = folder();
        let document = d.dir.join(DOCUMENT);
        let number = || {
            let v: Value = serde_json::from_slice(&std::fs::read(&document).unwrap()).unwrap();
            v["schema"].as_u64().unwrap()
        };
        let mut v = serde_json::to_value(Project::default()).unwrap();
        v["schema"] = 1.into();
        std::fs::write(&document, v.to_string()).unwrap();
        // Looking at an old project neither changes it nor complains about it.
        let o = ProjectDir::open_with_notes(&d.dir).unwrap();
        assert_eq!((o.notes, number()), (vec![], 1));
        let p = Project {
            id: o.project.id.clone(),
            ..Project::default()
        };
        assert_eq!(o.project, p);
        d.save(&o.project).unwrap();
        assert!(number() > 1);
    }

    #[test]
    fn paths_never_leave_the_folder() {
        let (t, d) = folder();
        std::fs::write(t.path().join("segredo.png"), "x").unwrap();
        assert_eq!(d.resolve("../segredo.png"), d.dir.join("segredo.png"));
        assert_eq!(
            d.resolve("media/../../segredo.png"),
            d.dir.join("media/segredo.png")
        );
        let mut p = Project::default();
        p.overlays.push(Overlay {
            span: Span::timeline(0, 1_000_000),
            kind: OverlayKind::Image {
                rect: Rect::UNIT,
                path: "../segredo.png".into(),
                radius: 0.0,
            },
            ..Default::default()
        });
        std::fs::write(d.dir.join(DOCUMENT), serde_json::to_vec(&p).unwrap()).unwrap();
        let o = ProjectDir::open_with_notes(&d.dir).unwrap();
        assert!(
            matches!(&o.project.overlays[0].kind, OverlayKind::Image { path, .. } if path == "segredo.png")
        );
        assert!(
            o.notes.iter().any(|n| n.contains("saía da pasta")),
            "{:?}",
            o.notes
        );
        assert!(o.notes.iter().any(|n| n == "Arquivo não encontrado: segredo.png"));
    }

    #[test]
    fn a_landscape_that_only_a_newer_version_has_is_told_once_and_kept() {
        let (_t, d) = folder();
        let open = |path: &str| {
            let background = Background::Image {
                path: path.into(),
                blur: 0.0,
                dim: 0.0,
            };
            let card = Card {
                background: Some(background.clone()),
                ..Default::default()
            };
            let mut p = Project::default();
            p.canvas.background = background;
            p.clips.push(Clip::card(card, 1_000_000));
            d.save(&p).unwrap();
            let o = ProjectDir::open_with_notes(&d.dir).unwrap();
            assert_eq!(o.project.canvas.background, p.canvas.background);
            assert!(
                d.missing(&o.project, true).is_empty(),
                "an export does not stop for it"
            );
            o.notes
        };
        assert_eq!(open("builtin:scenery/aurora"), [""; 0]);
        let notes = open("builtin:scenery/moon");
        assert!(matches!(&notes[..], [n] if n.contains("mais nova")), "{notes:?}");
    }

    #[test]
    fn a_full_path_is_not_followed() {
        let (t, d) = folder();
        let secret = t.path().join("segredo.png");
        picture(&secret);
        let path = secret.to_string_lossy().into_owned();
        let mut p = Project::default();
        p.canvas.background = Background::Image {
            path: path.clone(),
            blur: 0.0,
            dim: 0.0,
        };
        p.brand.logo = Some(path.clone());
        p.takes.push(Take {
            id: "t".into(),
            screen: MediaRef::new(path.clone()),
            telemetry: Some(path.clone()),
            duration: 1_000_000,
            width: 4,
            height: 2,
            ..Default::default()
        });
        assert!(d.resolve(&path).starts_with(&d.dir));
        std::fs::write(d.dir.join(DOCUMENT), serde_json::to_vec(&p).unwrap()).unwrap();
        let o = ProjectDir::open_with_notes(&d.dir).unwrap();
        assert!(
            o.notes.iter().any(|n| n.contains("saía da pasta")),
            "{:?}",
            o.notes
        );
        let mut found = 0;
        for_each_path(&mut o.project.clone(), &mut |p, _| {
            found += 1;
            assert!(Path::new(p).is_relative() && !d.resolve(p).exists(), "{p}");
        });
        assert_eq!(found, 4);
    }

    #[cfg(windows)]
    #[test]
    fn another_computer_is_never_asked_for_a_file() {
        let (_t, d) = folder();
        for (path, want) in [
            (r"\\evil.host\share\x.png", "x.png"),
            (r"\\?\UNC\evil.host\share\x.png", "x.png"),
            (r"//evil.host/share/x.png", "x.png"),
            (r"C:\Users\x.png", "Users/x.png"),
            (r"C:x.png", "x.png"),
        ] {
            assert_eq!(confined(path).as_deref(), Some(want));
            assert_eq!(d.resolve(path), d.dir.join(want), "{path}");
        }
    }

    #[test]
    fn importing_copies_once_and_only_what_can_be_used() {
        let (t, d) = folder();
        let pic = t.path().join("Meu logo.PNG");
        picture(&pic);
        let a = d.import(&pic).unwrap();
        assert_eq!(a, "media/Meu logo.png");
        assert_eq!(d.import(&pic).unwrap(), a);
        assert_eq!(d.import(&d.resolve(&a)).unwrap(), a);
        // Another picture with the same name.
        let other = t.path().join("x");
        std::fs::create_dir(&other).unwrap();
        image::RgbImage::new(9, 9)
            .save(other.join("Meu logo.png"))
            .unwrap();
        assert_eq!(
            d.import(&other.join("Meu logo.png")).unwrap(),
            "media/Meu logo 2.png"
        );

        std::fs::write(t.path().join("nota.txt"), "oi").unwrap();
        assert!(d.import(&t.path().join("nota.txt")).is_err());
        assert!(d.import(t.path()).is_err());
        assert!(d.import(&t.path().join("nada.png")).is_err());
        assert_eq!(std::fs::read_dir(d.dir.join(MEDIA)).unwrap().count(), 2);
    }

    #[test]
    fn the_next_recording_never_overwrites_another() {
        let (_t, d) = folder();
        assert_eq!(d.next_prefix(), "take-1");
        std::fs::write(d.dir.join("take-1-screen.mp4"), "").unwrap();
        std::fs::write(d.dir.join("take-20-mic.wav"), "").unwrap();
        assert_eq!(d.next_prefix(), "take-2");
    }

    #[test]
    fn dates() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(951_782_399), "2000-02-28T23:59:59Z");
        assert_eq!(rfc3339(1_709_210_096), "2024-02-29T12:34:56Z");
    }
}
