//! The projects shown on the first screen: names, lengths and pictures, read on a thread of their own.

use crate::platform::{Picture, Platform};
use crate::recorder::worker::MARKER;
use egui::{ColorImage, TextureHandle, TextureOptions};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::SystemTime;
use takeo_core::model::Project;
use takeo_core::time::Us;
use takeo_core::timeline::TimelineMap;
use takeo_engine::ProjectDir;

#[derive(Debug, Clone, PartialEq)]
pub enum Found {
    Loading,
    Ready {
        name: String,
        duration: Us,
        changed: Option<SystemTime>,
    },
    /// Moved, deleted or on a disk that is not connected.
    Missing,
    /// Exists but does not open: why.
    Damaged(String),
}
pub struct Entry {
    pub path: PathBuf,
    pub found: Found,
    pub cover: Option<TextureHandle>,
}
impl Entry {
    pub fn name(&self) -> String {
        match &self.found {
            Found::Ready { name, .. } if !name.trim().is_empty() => name.clone(),
            _ => self
                .path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
        }
    }
}
enum News {
    Found(PathBuf, Found),
    Cover(PathBuf, TextureHandle),
    Interrupted(Vec<PathBuf>),
}

pub struct Library {
    pub entries: Vec<Entry>,
    /// Folders with a recording that ended with the program.
    pub interrupted: Vec<PathBuf>,
    jobs: Sender<Vec<PathBuf>>,
    news: Receiver<News>,
    listed: Vec<PathBuf>,
}

impl Library {
    pub fn new(ctx: &egui::Context, platform: Arc<dyn Platform>, projects: PathBuf) -> Self {
        let (jobs, rx) = channel::<Vec<PathBuf>>();
        let (tx, news) = channel();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("takeo-library".into())
            .spawn(move || {
                let _ = tx.send(News::Interrupted(interrupted(&projects)));
                ctx.request_repaint();
                while let Ok(mut list) = rx.recv() {
                    // Only the newest list matters.
                    while let Ok(l) = rx.try_recv() {
                        list = l;
                    }
                    read(&ctx, &*platform, &tx, list);
                }
            });
        if let Err(e) = spawned {
            tracing::error!("library: {e}");
        }
        Self {
            entries: vec![],
            interrupted: vec![],
            jobs,
            news,
            listed: vec![],
        }
    }
    /// Reads the list again: new projects, new names, new pictures.
    pub fn refresh(&mut self, recent: &[PathBuf]) {
        self.entries.retain(|e| recent.contains(&e.path));
        for p in recent {
            if !self.entries.iter().any(|e| e.path == *p) {
                self.entries.push(Entry {
                    path: p.clone(),
                    found: Found::Loading,
                    cover: None,
                });
            }
        }
        self.entries
            .sort_by_key(|e| recent.iter().position(|p| *p == e.path));
        self.listed = recent.to_vec();
        let _ = self.jobs.send(recent.to_vec());
    }
    pub fn poll(&mut self, recent: &[PathBuf]) {
        if self.listed != recent {
            self.refresh(recent);
        }
        while let Ok(n) = self.news.try_recv() {
            let entry = |all: &mut Vec<Entry>, p: &Path| all.iter().position(|e| e.path == p);
            match n {
                News::Interrupted(v) => self.interrupted = v,
                News::Found(p, f) => {
                    if let Some(i) = entry(&mut self.entries, &p) {
                        self.entries[i].found = f;
                    }
                }
                News::Cover(p, t) => {
                    if let Some(i) = entry(&mut self.entries, &p) {
                        self.entries[i].cover = Some(t);
                    }
                }
            }
        }
    }
}

fn read(ctx: &egui::Context, platform: &dyn Platform, tx: &Sender<News>, list: Vec<PathBuf>) {
    let mut open = vec![];
    // Names first: pictures take longer and nobody should wait for them to read the list.
    for path in list {
        let found = if !path.exists() {
            Found::Missing
        } else {
            match platform.open_project(&path) {
                Ok(o) => {
                    let (dir, p) = (o.dir, o.project);
                    let f = Found::Ready {
                        name: p.name.clone(),
                        duration: TimelineMap::new(&p).duration,
                        changed: changed(&dir),
                    };
                    open.push((path.clone(), dir, p));
                    f
                }
                Err(e) => Found::Damaged(format!("{e:#}")),
            }
        };
        if tx.send(News::Found(path, found)).is_err() {
            return;
        }
        ctx.request_repaint();
    }
    for (path, dir, p) in open {
        let Some((w, h, px)) = cover(platform, &dir, &p) else {
            continue;
        };
        if px.len() != w as usize * h as usize * 4 {
            continue;
        }
        let img = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &px);
        let tex = ctx.load_texture(path.to_string_lossy(), img, TextureOptions::LINEAR);
        if tx.send(News::Cover(path, tex)).is_err() {
            return;
        }
        ctx.request_repaint();
    }
}
fn changed(dir: &ProjectDir) -> Option<SystemTime> {
    std::fs::metadata(dir.dir.join("project.json"))
        .and_then(|m| m.modified())
        .ok()
}
/// Drawing it opens the video, so the result is kept in the project's cache until the project changes.
fn cover(platform: &dyn Platform, dir: &ProjectDir, p: &Project) -> Option<Picture> {
    let file = dir.dir.join("cache").join("cover.png");
    let kept = std::fs::metadata(&file)
        .and_then(|m| m.modified())
        .ok()
        .filter(|t| changed(dir).is_some_and(|c| *t >= c))
        .and_then(|_| image::open(&file).ok());
    if let Some(i) = kept {
        let i = i.into_rgba8();
        return Some((i.width(), i.height(), i.into_raw()));
    }
    let (w, h, px) = platform
        .cover(dir, p, 640)
        .inspect_err(|e| tracing::debug!("cover of {}: {e:#}", dir.dir.display()))
        .ok()?;
    let save = || -> Option<()> {
        std::fs::create_dir_all(file.parent()?).ok()?;
        image::save_buffer(&file, &px, w, h, image::ExtendedColorType::Rgba8).ok()
    };
    if save().is_none() {
        tracing::debug!("cover not kept: {}", file.display());
    }
    Some((w, h, px))
}
fn interrupted(projects: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(projects)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join(MARKER).is_file())
        .collect()
}
