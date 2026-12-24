//! Waveforms: peaks loaded in the background, kept in halving levels so that any zoom reads a handful of values.

use crate::editor::engine::Engine;
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use takeo_engine::ProjectDir;

const RATE: u32 = 100;

pub struct Peaks {
    rate: f64,
    levels: Vec<Vec<u8>>,
}
impl Peaks {
    pub fn new(rate: u32, v: &[f32]) -> Self {
        // Speech is quiet next to its own peaks: the root makes it visible without clipping.
        let max = v
            .iter()
            .copied()
            .filter(|v| v.is_finite())
            .fold(0.05f32, f32::max);
        let base: Vec<u8> = v
            .iter()
            .map(|v| {
                let v = if v.is_finite() {
                    (v / max).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                (v.powf(0.7) * 255.0) as u8
            })
            .collect();
        let mut levels = vec![base];
        while levels.last().is_some_and(|l| l.len() > 256) {
            let next = levels[levels.len() - 1]
                .chunks(2)
                .map(|c| c.iter().copied().max().unwrap_or(0))
                .collect();
            levels.push(next);
        }
        Self {
            rate: rate as f64,
            levels,
        }
    }
    /// Loudest value between two instants of the file, in seconds, 0..1. `None` before it begins and after it ends.
    pub fn max(&self, a: f64, b: f64) -> Option<f32> {
        if b <= 0.0 || a * self.rate >= self.levels[0].len() as f64 {
            return None;
        }
        let want = ((b - a) * self.rate).max(1.0);
        let n = (want.log2().floor() as usize).min(self.levels.len() - 1);
        let r = self.rate / (1u64 << n) as f64;
        let l = &self.levels[n];
        let i = ((a.max(0.0) * r) as usize).min(l.len());
        let j = ((b * r).ceil() as usize).clamp(i, l.len());
        Some(l[i..j].iter().copied().max().unwrap_or(0) as f32 / 255.0)
    }
}

type Loaded = (String, Option<Arc<Peaks>>);
pub struct Waves {
    files: HashMap<String, Option<Arc<Peaks>>>,
    tx: Sender<Loaded>,
    rx: Receiver<Loaded>,
}
impl Default for Waves {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self {
            files: HashMap::new(),
            tx,
            rx,
        }
    }
}
impl Waves {
    pub fn poll(&mut self) {
        while let Ok((path, p)) = self.rx.try_recv() {
            self.files.insert(path, p);
        }
    }
    /// The peaks of a file; asks for them the first time.
    pub fn get(
        &mut self,
        ctx: &egui::Context,
        engine: &Arc<dyn Engine>,
        dir: &ProjectDir,
        path: &str,
    ) -> Option<Arc<Peaks>> {
        if path.is_empty() {
            return None;
        }
        if let Some(p) = self.files.get(path) {
            return p.clone();
        }
        self.files.insert(path.to_owned(), None);
        let (tx, engine, dir, path, ctx) = (
            self.tx.clone(),
            engine.clone(),
            dir.clone(),
            path.to_owned(),
            ctx.clone(),
        );
        std::thread::spawn(move || {
            let peaks = match engine.waveform(&dir, &path, RATE) {
                Ok(v) => Some(Arc::new(Peaks::new(RATE, &v))),
                Err(e) => {
                    // Without a drawing of the sound everything still works.
                    tracing::warn!("waveform of {path}: {e:#}");
                    None
                }
            };
            let _ = tx.send((path, peaks));
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        });
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_click_is_visible_at_any_zoom() {
        let mut v = vec![0.0; 60_000];
        v[30_000] = 1.0;
        let p = Peaks::new(100, &v);
        assert_eq!(p.max(0.0, 600.0), Some(1.0), "whole file");
        assert_eq!(p.max(299.0, 301.0), Some(1.0));
        assert_eq!(p.max(300.0, 300.01), Some(1.0));
        assert_eq!(p.max(10.0, 20.0), Some(0.0));
    }
    #[test]
    fn impossible_samples_do_not_hide_the_rest() {
        let p = Peaks::new(10, &[f32::NAN, 0.5, f32::INFINITY, -1.0]);
        assert_eq!(p.max(0.1, 0.2), Some(1.0));
        assert_eq!(p.max(0.0, 0.1), Some(0.0));
    }
    #[test]
    fn silence_is_not_the_same_as_nothing() {
        let p = Peaks::new(10, &[0.0, 0.0, 0.0, 1.0]);
        assert_eq!(p.max(0.0, 0.1), Some(0.0));
        assert_eq!(p.max(-5.0, 0.1), Some(0.0));
        assert_eq!(p.max(0.3, 200.0), Some(1.0));
        assert_eq!(p.max(-5.0, -1.0), None);
        assert_eq!(p.max(100.0, 200.0), None);
        assert_eq!(Peaks::new(10, &[]).max(0.0, 1.0), None);
    }
}
