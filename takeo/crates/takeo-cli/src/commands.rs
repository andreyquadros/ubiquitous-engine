use crate::args::{Command, Demo, Edit, Export, Record, Transcribe, HELP};
use crate::screen::{clock, end_line, progress};
use crate::{doctor, STOP};
use anyhow::{anyhow, bail, Context, Result};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use takeo_ai::{AiConfig, DirectorOptions, Provider};
use takeo_capture::{self as capture, Missing, RecordConfig, RecordStatus, Source};
use takeo_core::autoedit::AutoEditOptions;
use takeo_core::model::{ExportFormat, ExportSettings, Project};
use takeo_core::time::{to_secs, Us};
use takeo_engine::{
    auto_edit, demo_project, finish_recording, AutoRequest, Error, ExportJob, NewProject, ProjectDir, Stage,
    Transcriber,
};

/// False when the command worked and its answer is "no".
pub fn run(c: Command) -> Result<bool> {
    match c {
        Command::Help(t) => println!("{}", if t.is_empty() { HELP } else { t }),
        Command::Version => println!(
            "takeo {}",
            option_env!("TAKEO_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"))
        ),
        Command::Doctor => return Ok(doctor::run()),
        Command::List => list()?,
        Command::Record(r) => record(r)?,
        Command::Edit(e) => edit(e)?,
        Command::Export(e) => {
            let (dir, p) = open(&e.project)?;
            let s = settings(&p, &e);
            let out = match e.out {
                Some(o) => {
                    may_write(&o, e.overwrite)?;
                    o
                }
                None => beside(
                    &dir.dir,
                    if s.format == ExportFormat::Gif {
                        "gif"
                    } else {
                        "mp4"
                    },
                ),
            };
            export(&dir, p, &s, &out)?;
        }
        Command::Demo(d) => demo(d)?,
    }
    Ok(true)
}

fn open(path: &Path) -> Result<(ProjectDir, Project)> {
    let o = ProjectDir::open_with_notes(path)?;
    for n in &o.notes {
        eprintln!("aviso: {n}");
    }
    Ok((o.dir, o.project))
}
fn projects_dir() -> PathBuf {
    dirs::video_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_default()
        .join("Takeo")
}
/// The same folder as the app, so that a model is downloaded once.
fn models_dir() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_default()
        .join("Takeo")
        .join("models")
}

// ------------------------------------------------------------------------------------------- recording

fn list() -> Result<()> {
    println!("Monitores:");
    for (i, d) in capture::displays()?.iter().enumerate() {
        let main = if d.primary { ", principal" } else { "" };
        println!("  {}. {} ({}x{}{main})", i + 1, d.name, d.width, d.height);
    }
    println!("Janelas:");
    for w in capture::windows()? {
        println!("  {} ({})", w.title, w.app);
    }
    println!("Câmeras:");
    for c in capture::cameras()? {
        println!("  {}", c.name);
    }
    println!("Microfones:");
    for m in capture::microphones()? {
        println!("  {}{}", m.name, if m.default { " (padrão)" } else { "" });
    }
    Ok(())
}
fn device(all: Vec<capture::DeviceInfo>, wanted: &str, what: &str) -> Result<String> {
    let low = wanted.to_lowercase();
    let found = if low == "default" {
        all.iter().find(|d| d.default).or_else(|| all.first())
    } else {
        all.iter().find(|d| d.name.to_lowercase().contains(&low))
    };
    found
        .map(|d| d.id.clone())
        .with_context(|| format!("{what} não encontrado: {wanted} (veja “takeo record --list”)"))
}
fn source(r: &Record) -> Result<Source> {
    if let Some(w) = &r.window {
        let low = w.to_lowercase();
        return capture::windows()?
            .into_iter()
            .find(|i| i.title.to_lowercase().contains(&low) || i.app.to_lowercase().contains(&low))
            .map(|i| Source::Window(i.id))
            .with_context(|| format!("nenhuma janela com “{w}” (veja “takeo record --list”)"));
    }
    let all = capture::displays()?;
    let d = match r.display {
        Some(n) => all.get(n - 1),
        None => all.iter().find(|d| d.primary).or_else(|| all.first()),
    };
    d.map(|d| Source::Display(d.id))
        .context("monitor não encontrado (veja “takeo record --list”)")
}

/// What the recording goes without, and for how long.
#[derive(Default)]
struct Lost {
    all: Vec<(Missing, Us)>,
    last: Us,
}
impl Lost {
    /// What to say now. Once is enough: whoever knows and goes on wants it so.
    fn see(&mut self, s: &RecordStatus) -> Vec<Missing> {
        let step = s.elapsed - std::mem::replace(&mut self.last, s.elapsed);
        let mut new = vec![];
        for m in &s.missing {
            match self.all.iter_mut().find(|(kind, _)| kind == m) {
                Some((_, time)) => *time += step,
                None => {
                    self.all.push((*m, 0));
                    new.push(*m);
                }
            }
        }
        new
    }
    /// What was so for most of the recording.
    fn most(&self) -> Vec<Missing> {
        let most = self.all.iter().filter(|(_, time)| time * 2 > self.last);
        most.map(|(kind, _)| *kind).collect()
    }
}
/// While there is something to do about it, and at the end.
fn words(m: Missing) -> [&'static str; 2] {
    match m {
        Missing::Muted => [
            "nenhum som chega do microfone; veja se ele está no mudo, ou escolha outro com --mic",
            "o microfone ficou sem som na maior parte da gravação",
        ],
        Missing::NoVoice => [
            "o microfone ainda não ouviu nenhuma voz; veja se é o certo, ou escolha outro com --mic",
            "nenhuma voz foi ouvida na maior parte da gravação",
        ],
        Missing::Playing => [
            "o computador está tocando som, que não está sendo gravado; use --system-audio",
            "o computador tocou som na maior parte da gravação, e ele não foi gravado",
        ],
        Missing::Dark => [
            "a câmera não mostra nada; veja se ela está tampada ou com o cabo solto, ou escolha outra com --camera",
            "a câmera não mostrou nada na maior parte da gravação",
        ],
    }
}

fn record(r: Record) -> Result<()> {
    let source = source(&r)?;
    let camera = r
        .camera
        .as_deref()
        .map(|c| device(capture::cameras()?, c, "câmera"))
        .transpose()?;
    let mic = r
        .mic
        .as_deref()
        .map(|m| device(capture::microphones()?, m, "microfone"))
        .transpose()?;
    let new = NewProject {
        name: r.name.clone(),
        ..Default::default()
    };
    let (dir, project) = match &r.project {
        Some(p) => {
            let (d, p) = open(p)?;
            (d, Some(p))
        }
        None => {
            let name = if r.name.trim().is_empty() {
                "Gravação"
            } else {
                r.name.trim()
            };
            (
                ProjectDir::create(&r.out.clone().unwrap_or_else(projects_dir), name)?,
                None,
            )
        }
    };
    let fresh = project.is_none();
    let prefix = dir.next_prefix();
    let started = capture::start(RecordConfig {
        source,
        fps: r.fps.unwrap_or(60),
        camera,
        mic,
        system_audio: r.system_audio,
        mind_system: true,
        dir: dir.dir.clone(),
        prefix: prefix.clone(),
        view: None,
    });
    let recording = match started {
        Ok(s) => s,
        Err(e) => {
            if fresh {
                // Only succeeds while it is empty, so nothing recorded can be lost.
                let _ = std::fs::remove_dir(&dir.dir);
            }
            return Err(e.into());
        }
    };
    eprintln!("Gravando. Ctrl+C para terminar.");
    let limit = r.duration.map(|s| (s * 1e6) as i64);
    let mut lost = Lost::default();
    let status = loop {
        std::thread::sleep(Duration::from_millis(100));
        let s = recording.status();
        for m in lost.see(&s) {
            // The progress is drawn over itself.
            end_line();
            eprintln!("aviso: {}", words(m)[0]);
        }
        let k = limit.map_or(0.0, |l| s.elapsed as f32 / l as f32);
        progress(
            "Gravando",
            k,
            &format!(
                "{}  {} quadros, {} perdidos",
                clock(s.elapsed),
                s.frames,
                s.dropped
            ),
        );
        if STOP.load(Ordering::Relaxed) || s.failure.is_some() || limit.is_some_and(|l| s.elapsed >= l) {
            break s;
        }
    };
    end_line();
    // From here on Ctrl+C is about what follows, not about the recording.
    STOP.store(false, Ordering::Relaxed);
    for m in lost.most() {
        eprintln!("aviso: {}", words(m)[1]);
    }
    for w in status.warnings.iter().chain(&status.failure) {
        eprintln!("aviso: {w}");
    }
    let take = recording.stop()?;
    let p = finish_recording(&dir, project, take, &new)?;
    capture::forget_starts(&dir.dir, &prefix);
    println!("{}", dir.dir.display());
    if r.edit {
        let e = Edit::default();
        run_edit(&dir, p, &e, &request(&e)?)?;
    }
    Ok(())
}

// --------------------------------------------------------------------------------------------- editing

fn key(p: Provider) -> Result<String> {
    let own = match p {
        Provider::Anthropic => "ANTHROPIC_API_KEY",
        Provider::OpenAi => "OPENAI_API_KEY",
        Provider::Gemini => "GEMINI_API_KEY",
        Provider::Groq => "GROQ_API_KEY",
        Provider::Compatible => "TAKEO_AI_KEY",
    };
    for name in ["TAKEO_AI_KEY", own] {
        if let Some(k) = std::env::var(name).ok().filter(|k| !k.trim().is_empty()) {
            return Ok(k.trim().into());
        }
    }
    // A server on this computer usually wants none.
    if p == Provider::Compatible {
        return Ok(String::new());
    }
    Err(anyhow!("defina a chave da IA na variável de ambiente {own}"))
}
fn is_project(path: &Path) -> bool {
    path.is_dir() || path.file_name().is_some_and(|n| n == takeo_engine::DOCUMENT)
}
fn edit(e: Edit) -> Result<()> {
    if let Some(out) = &e.export {
        may_write(out, e.overwrite)?;
    }
    let req = request(&e)?;
    let (dir, p) = if is_project(&e.input) {
        open(&e.input)?
    } else {
        let input = std::path::absolute(&e.input)?;
        // Before creating a folder for something that is not a video.
        takeo_media::probe(&input)?;
        let name = input
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let parent = match &e.out {
            Some(o) => o.clone(),
            None => input.parent().map(Path::to_path_buf).unwrap_or_default(),
        };
        let dir = ProjectDir::create(&parent, &name)?;
        let take = dir.import_video(&input)?;
        let p = finish_recording(&dir, None, take, &NewProject::default())?;
        (dir, p)
    };
    run_edit(&dir, p, &e, &req)
}

/// Everything that was asked for, checked before anything is created.
fn request(e: &Edit) -> Result<AutoRequest> {
    let ai =
        e.ai.map(|provider| {
            Ok::<_, anyhow::Error>(AiConfig {
                provider,
                model: e.model.clone(),
                base_url: e.base_url.clone(),
                key: key(provider)?,
            })
        })
        .transpose()?;
    let models_dir = models_dir();
    let transcriber = match e.transcribe {
        Transcribe::Off => Transcriber::Off,
        Transcribe::Cloud => match &ai {
            Some(c) if takeo_ai::supports_transcription(c.provider) => Transcriber::Cloud(c.clone()),
            _ => bail!("só a OpenAI e a Groq transcrevem na nuvem"),
        },
        Transcribe::Local | Transcribe::IfPossible => match speech_model(e, &models_dir)? {
            Some(id) => Transcriber::Local(id),
            None if e.transcribe == Transcribe::Local => {
                bail!("nenhum modelo de voz instalado: escolha um com --speech-model")
            }
            None => {
                eprintln!(
                    "aviso: sem modelo de voz instalado, o que ainda não foi transcrito fica sem legendas e sem destaques animados (veja --speech-model)"
                );
                Transcriber::Off
            }
        },
    };
    Ok(AutoRequest {
        options: AutoEditOptions {
            captions: !e.no_captions,
            zooms: !e.no_zoom,
            opening_card: !e.no_cards,
            talk_full: !e.no_talk_camera,
            highlights: !e.no_highlights,
            music: e.music,
            ..Default::default()
        },
        transcriber,
        lang: e.lang.clone(),
        ai: ai.map(|c| {
            let o = DirectorOptions {
                instructions: e.instructions.clone(),
                ..Default::default()
            };
            (c, o)
        }),
        models_dir,
        only: None,
    })
}

fn run_edit(dir: &ProjectDir, p: Project, e: &Edit, req: &AutoRequest) -> Result<()> {
    let done = auto_edit(
        dir,
        &p,
        req,
        &mut |stage, k| {
            let what = match stage {
                Stage::Analyzing => "Analisando",
                Stage::Transcribing => "Transcrevendo",
                Stage::Editing => "Editando",
                Stage::Directing => "IA revisando",
            };
            progress(what, k, "");
        },
        &STOP,
    )?;
    end_line();
    dir.save(&done.project)?;
    for w in &done.warnings {
        eprintln!("aviso: {w}");
    }
    let r = &done.report;
    println!(
        "De {} para {}. Cortes: {}, {} e {}. Também: {}, {}, {} e {}.",
        clock(r.original),
        clock(r.edited),
        count(r.silences_cut, "pausa", "pausas"),
        count(r.fillers_cut, "hesitação", "hesitações"),
        count(r.retakes_cut, "repetição", "repetições"),
        count(r.sped_up, "trecho acelerado", "trechos acelerados"),
        count(r.zooms, "zoom", "zooms"),
        count(r.camera, "momento só com a câmera", "momentos só com a câmera"),
        count(r.highlights, "destaque animado", "destaques animados")
    );
    if !done.summary.is_empty() {
        println!("{}", done.summary);
    }
    println!("{}", dir.dir.display());
    if let Some(out) = &e.export {
        let s = done.project.export.clone();
        export(dir, done.project, &for_file(s, out), out)?;
    }
    Ok(())
}
fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}
/// The model to use, downloading the one that was asked for.
fn speech_model(e: &Edit, dir: &Path) -> Result<Option<String>> {
    let Some(id) = &e.speech_model else {
        let mut all: Vec<_> = takeo_speech::models().iter().collect();
        all.sort_by_key(|m| !m.recommended);
        return Ok(all
            .into_iter()
            .find(|m| takeo_speech::installed(dir, m.id).is_some())
            .map(|m| m.id.to_string()));
    };
    if !takeo_speech::models().iter().any(|m| m.id == id) {
        let known: Vec<&str> = takeo_speech::models().iter().map(|m| m.id).collect();
        bail!("modelo de voz desconhecido: {id} (existem: {})", known.join(", "));
    }
    if takeo_speech::installed(dir, id).is_none() {
        takeo_speech::download(
            dir,
            id,
            &mut |n, total| {
                progress(
                    "Baixando o modelo de voz",
                    n as f32 / total.max(1) as f32,
                    &format!("de {} MB", total / 1_000_000),
                )
            },
            &STOP,
        )?;
        end_line();
    }
    Ok(Some(id.clone()))
}

// ------------------------------------------------------------------------------------------- exporting

fn settings(p: &Project, e: &Export) -> ExportSettings {
    let mut s = p.export.clone();
    if e.gif {
        s.format = ExportFormat::Gif;
        // Its colours and its size do not go well with more.
        s.resolution = s.resolution.min(720);
        s.fps = s.fps.min(20);
    } else if e.hevc {
        s.format = ExportFormat::Mp4Hevc;
    } else if let Some(o) = &e.out {
        s = for_file(s, o);
    }
    s.resolution = e.resolution.unwrap_or(s.resolution);
    s.fps = e.fps.unwrap_or(s.fps);
    s.quality = e.quality.unwrap_or(s.quality);
    s.burn_captions &= !e.no_captions;
    s.sidecar_captions |= e.srt;
    s
}
fn for_file(mut s: ExportSettings, out: &Path) -> ExportSettings {
    let gif = out.extension().is_some_and(|e| e.eq_ignore_ascii_case("gif"));
    if gif != (s.format == ExportFormat::Gif) {
        s.format = if gif {
            ExportFormat::Gif
        } else {
            ExportFormat::Mp4H264
        };
        if gif {
            s.resolution = s.resolution.min(720);
            s.fps = s.fps.min(20);
        }
    }
    s
}
fn exists(f: &Path) -> bool {
    std::fs::symlink_metadata(f).is_ok()
}
/// A file that is there is only replaced by who asked for it.
fn may_write(out: &Path, overwrite: bool) -> Result<()> {
    if exists(out) && !overwrite {
        bail!(
            "{} já existe: escolha outro nome ou use --overwrite para substituir",
            out.display()
        );
    }
    Ok(())
}
/// Where the video of a project goes when nobody said it. The video that was edited is often right there, with
/// the same name: that one is never touched.
fn beside(project: &Path, ext: &str) -> PathBuf {
    let name = project.file_stem().unwrap_or_default().to_string_lossy();
    let mut f = project.with_extension(ext);
    let mut n = 2;
    while exists(&f) {
        f = project.with_file_name(format!("{name} ({n}).{ext}"));
        n += 1;
    }
    f
}
fn export(dir: &ProjectDir, p: Project, s: &ExportSettings, out: &Path) -> Result<()> {
    let job = ExportJob::start(dir, Arc::new(p), s, out)?;
    let last = loop {
        std::thread::sleep(Duration::from_millis(100));
        if STOP.load(Ordering::Relaxed) {
            job.cancel();
        }
        let p = job.progress();
        match p.preparing {
            Some(k) if p.frames == 0 => progress("Medindo o som", k, ""),
            _ => progress(
                "Exportando",
                p.frames as f32 / p.total.max(1) as f32,
                &format!("{:.1} quadros/s, {}", p.speed, p.encoder),
            ),
        }
        if p.done.is_some() {
            break p;
        }
    };
    end_line();
    for w in &last.warnings {
        eprintln!("aviso: {w}");
    }
    let out = job.wait()?;
    let len = std::fs::metadata(&out)?.len();
    println!(
        "{} ({:.1} MB, {} quadros a {:.1} por segundo, {})",
        out.display(),
        len as f64 / 1e6,
        last.frames,
        last.speed,
        last.encoder
    );
    Ok(())
}

fn demo(d: Demo) -> Result<()> {
    if let Some(out) = &d.export {
        may_write(out, d.overwrite)?;
    }
    let parent = d.out.clone().unwrap_or(std::env::current_dir()?);
    let new = NewProject {
        name: d.name.clone(),
        ..Default::default()
    };
    let (dir, p) = demo_project(
        &parent,
        &new,
        &mut |k| progress("Criando a demonstração", k, ""),
        &STOP,
    )?;
    end_line();
    if STOP.load(Ordering::Relaxed) {
        return Err(Error::Cancelled.into());
    }
    if d.raw {
        println!("{} ({:.0} s)", dir.dir.display(), to_secs(p.takes[0].duration));
        if let Some(out) = &d.export {
            let s = for_file(p.export.clone(), out);
            export(&dir, p, &s, out)?;
        }
        return Ok(());
    }
    let e = Edit {
        // It comes with its own words.
        transcribe: Transcribe::Off,
        export: d.export,
        ..Default::default()
    };
    run_edit(&dir, p, &e, &request(&e)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use takeo_core::time::SEC;

    #[test]
    fn what_is_missing_is_said_once_and_again_at_the_end_if_it_lasted() {
        let (mut lost, mut said) = (Lost::default(), vec![]);
        // An hour. The microphone was muted for most of it, and two short videos played.
        for s in 0..3600 {
            let now = [
                (Missing::Muted, (5..2400).contains(&s)),
                (Missing::Playing, s % 1800 > 1700),
            ];
            said.extend(lost.see(&RecordStatus {
                elapsed: s * SEC,
                missing: now.into_iter().filter(|m| m.1).map(|m| m.0).collect(),
                ..Default::default()
            }));
        }
        assert_eq!(said, [Missing::Muted, Missing::Playing]);
        assert_eq!(lost.most(), [Missing::Muted]);
        assert_eq!(Lost::default().most(), []);
    }

    #[test]
    fn the_name_of_the_file_chooses_the_format() {
        let s = |out: &str| for_file(ExportSettings::default(), Path::new(out));
        assert_eq!(
            (s("a.GIF").format, s("a.gif").resolution),
            (ExportFormat::Gif, 720)
        );
        assert_eq!(s("a.mp4"), ExportSettings::default());
    }
    #[test]
    fn a_file_that_exists_is_replaced_only_when_asked() {
        let t = tempfile::tempdir().unwrap();
        let project = t.path().join("palestra.v2.takeo");
        let at = |n: &str| t.path().join(n);
        assert_eq!(beside(&project, "mp4"), at("palestra.v2.mp4"));
        std::fs::write(at("palestra.v2.mp4"), "o original").unwrap();
        assert_eq!(beside(&project, "mp4"), at("palestra.v2 (2).mp4"));
        std::fs::write(at("palestra.v2 (2).mp4"), "o primeiro").unwrap();
        assert_eq!(beside(&project, "mp4"), at("palestra.v2 (3).mp4"));
        assert_eq!(beside(&project, "gif"), at("palestra.v2.gif"));

        let e = may_write(&at("palestra.v2.mp4"), false).unwrap_err().to_string();
        assert!(e.contains("já existe") && e.contains("--overwrite"), "{e}");
        assert!(may_write(&at("palestra.v2.mp4"), true).is_ok());
        assert!(may_write(&at("novo.mp4"), false).is_ok());
        // Before anything is created.
        let d = Demo {
            out: Some(at("pasta")),
            export: Some(at("palestra.v2.mp4")),
            ..Default::default()
        };
        assert!(demo(d).is_err() && !at("pasta").exists());
    }
    #[test]
    fn what_was_typed_wins_over_the_project() {
        let mut p = Project::default();
        p.export.fps = 30;
        let e = Export {
            resolution: Some(2160),
            no_captions: true,
            ..Default::default()
        };
        let s = settings(&p, &e);
        assert_eq!((s.resolution, s.fps, s.burn_captions), (2160, 30, false));
        let g = settings(
            &p,
            &Export {
                gif: true,
                ..Default::default()
            },
        );
        assert_eq!((g.format, g.resolution, g.fps), (ExportFormat::Gif, 720, 20));
    }
}
