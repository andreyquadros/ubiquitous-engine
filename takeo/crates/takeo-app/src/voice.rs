//! Downloads of the voice models, shared by the first steps and the settings.

use crate::platform::Platform;
use crate::said::said;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use takeo_speech::{ModelInfo, SpeechError};

#[derive(Debug, Clone, PartialEq)]
pub enum Model {
    Absent,
    /// 0..1
    Downloading(f32),
    Installed,
    Failed(String),
}
struct Download {
    got: Arc<AtomicU64>,
    total: u64,
    cancel: Arc<AtomicBool>,
    end: Receiver<Result<(), SpeechError>>,
}
pub struct Voice {
    platform: Arc<dyn Platform>,
    running: HashMap<&'static str, Download>,
    known: HashMap<&'static str, Model>,
    /// The model that could not be removed, and why.
    pub stuck: Option<(String, String)>,
}
impl Voice {
    pub fn new(platform: Arc<dyn Platform>) -> Self {
        let known = platform
            .models()
            .iter()
            .map(|m| {
                let there = platform.model_installed(m.id);
                (m.id, if there { Model::Installed } else { Model::Absent })
            })
            .collect();
        Self {
            platform,
            running: HashMap::new(),
            known,
            stuck: None,
        }
    }
    pub fn models(&self) -> &[ModelInfo] {
        self.platform.models()
    }
    /// The one used when nothing was chosen.
    pub fn chosen(&self, id: Option<&str>) -> Option<&ModelInfo> {
        let all = self.models();
        id.and_then(|id| all.iter().find(|m| m.id == id))
            .or_else(|| all.iter().find(|m| m.recommended))
            .or_else(|| all.first())
    }
    pub fn state(&self, id: &str) -> Model {
        if let Some(d) = self.running.get(id) {
            return Model::Downloading(d.got.load(Relaxed) as f32 / d.total.max(1) as f32);
        }
        self.known.get(id).cloned().unwrap_or(Model::Absent)
    }
    pub fn busy(&self) -> bool {
        !self.running.is_empty()
    }
    pub fn download(&mut self, ctx: &egui::Context, id: &str) {
        let Some(m) = self.platform.models().iter().find(|m| m.id == id) else {
            return;
        };
        if self.running.contains_key(m.id) {
            return;
        }
        let (got, cancel) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)));
        let (tx, end) = channel();
        let (p, ctx, id) = (self.platform.clone(), ctx.clone(), m.id);
        let (g, c) = (got.clone(), cancel.clone());
        let started = std::thread::Builder::new()
            .name("takeo-model".into())
            .spawn(move || {
                let mut shown = 0;
                let r = p.download_model(
                    id,
                    &mut |now, total| {
                        g.store(now, Relaxed);
                        // A hundred updates are enough for a bar.
                        if now < shown || now - shown > total / 100 {
                            shown = now;
                            ctx.request_repaint();
                        }
                    },
                    &c,
                );
                let _ = tx.send(r);
                ctx.request_repaint();
            });
        if started.is_ok() {
            self.running.insert(
                m.id,
                Download {
                    got,
                    total: m.bytes,
                    cancel,
                    end,
                },
            );
        }
    }
    /// For the space, or because the file was damaged: downloading again is the way out.
    pub fn remove(&mut self, id: &str) {
        self.stuck = None;
        match self.platform.remove_model(id) {
            Ok(()) => {
                if let Some(m) = self.known.get_mut(id) {
                    *m = Model::Absent;
                }
            }
            Err(e) => self.stuck = Some((id.into(), e.to_string())),
        }
    }
    /// What was already downloaded is kept for the next time.
    pub fn cancel(&mut self, id: &str) {
        if let Some(d) = self.running.get(id) {
            d.cancel.store(true, Relaxed);
        }
    }
    pub fn poll(&mut self) {
        let mut ended = vec![];
        for (id, d) in &self.running {
            match d.end.try_recv() {
                Ok(Ok(())) => ended.push((*id, Model::Installed)),
                Ok(Err(SpeechError::Cancelled)) => ended.push((*id, Model::Absent)),
                Ok(Err(e)) => ended.push((*id, Model::Failed(said(&e)))),
                Err(TryRecvError::Disconnected) => ended.push((*id, Model::Failed(String::new()))),
                Err(TryRecvError::Empty) => {}
            }
        }
        for (id, m) in ended {
            self.running.remove(id);
            self.known.insert(id, m);
        }
    }
}
impl Drop for Voice {
    fn drop(&mut self) {
        for d in self.running.values() {
            d.cancel.store(true, Relaxed);
        }
    }
}
