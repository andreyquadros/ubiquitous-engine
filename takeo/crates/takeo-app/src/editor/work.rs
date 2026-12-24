//! Small jobs behind the interface: bringing files, asking the model for a text. Each shows as a chip with a way
//! to stop it, and its result is one undo step.

use super::desk::{Ask, Desk, Sel, Tab};
use super::engine::Engine;
use super::kit::percent;
use super::text::*;
use crate::icons::regular as ic;
use crate::said::said;
use crate::theme::{mono, Tokens};
use crate::widgets::icon_button;
use egui::{RichText, Ui};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use takeo_ai::AiConfig;
use takeo_core::autoedit::{auto_edit, AutoEditOptions, TakeAnalysis};
use takeo_core::geom::Rect;
use takeo_core::model::*;
use takeo_core::motion::MotionScene;
use takeo_core::ops::EditOp;
use takeo_core::time::{Us, SEC};
use takeo_engine::CameraMoments;

enum Done {
    Background(String),
    Music(String),
    /// With its shape, width over height.
    Image(String, f32),
    Replace(Id, String),
    Logo(String),
    Take(Box<Take>),
    Zooms(Vec<Zoom>),
    Faces(HashMap<Id, Vec<FaceAt>>),
    /// With how long the mouse had to be still.
    Talk(CameraMoments, Us),
    Translated(Vec<(Id, Translation)>),
    Meta(Metadata),
    Motion(MotionScene),
}
/// From 0 to 1, as the bits of an `f32`.
type Progress = Arc<AtomicU32>;
struct Job {
    label: String,
    cancel: Arc<AtomicBool>,
    rx: Receiver<Result<Done, String>>,
    /// Only one looks for the face of the person. In a long recording it takes minutes, so it says how far it is.
    face: Option<Progress>,
    /// It began without anybody asking for it.
    unasked: bool,
}
#[derive(Default)]
pub struct Work {
    jobs: Vec<Job>,
    /// Files handed over outside a pass.
    pub later: Vec<PathBuf>,
    /// Recordings in which the face was already looked for since the project was opened.
    looked: HashSet<Id>,
}
impl Drop for Work {
    fn drop(&mut self) {
        self.jobs.iter().for_each(|j| j.cancel.store(true, Relaxed));
    }
}

/// Width over height, read from the first bytes of the file.
fn shape(file: &Path) -> Option<f32> {
    let b = {
        use std::io::Read;
        let mut v = vec![];
        std::fs::File::open(file)
            .ok()?
            .take(1 << 20)
            .read_to_end(&mut v)
            .ok()?;
        v
    };
    let be = |i: usize, n: usize| -> Option<u32> {
        Some(b.get(i..i + n)?.iter().fold(0u32, |a, x| a << 8 | *x as u32))
    };
    let (w, h) = if b.starts_with(b"\x89PNG") {
        (be(16, 4)?, be(20, 4)?)
    } else if b.starts_with(b"\xff\xd8") {
        let mut i = 2;
        loop {
            if *b.get(i)? != 0xff {
                return None;
            }
            let kind = *b.get(i + 1)?;
            // Any "start of frame", which carries the size.
            if matches!(kind, 0xc0..=0xcf) && !matches!(kind, 0xc4 | 0xc8 | 0xcc) {
                break (be(i + 7, 2)?, be(i + 5, 2)?);
            }
            i += 2 + be(i + 2, 2)? as usize;
        }
    } else {
        return None;
    };
    (w > 0 && h > 0).then(|| w as f32 / h as f32)
}

impl Work {
    fn run(
        &mut self,
        ctx: &egui::Context,
        label: String,
        f: impl FnOnce(&AtomicBool) -> anyhow::Result<Done> + Send + 'static,
    ) -> &mut Job {
        let (tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let (stop, ctx) = (cancel.clone(), ctx.clone());
        std::thread::spawn(move || {
            // Nobody listens any more when it was stopped.
            let _ = tx.send(f(&stop).map_err(|e| said(&e)));
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        });
        self.jobs.push(Job {
            label,
            cancel,
            rx,
            face: None,
            unasked: false,
        });
        let last = self.jobs.len() - 1;
        &mut self.jobs[last]
    }

    /// What the person would lose by leaving. What nobody asked for is not worth a question.
    pub fn busy(&self) -> Option<&str> {
        let asked = self.jobs.iter().rfind(|j| !j.unasked);
        asked.map(|j| j.label.trim_end_matches('…'))
    }

    pub fn import(
        &mut self,
        ctx: &egui::Context,
        d: &Desk,
        engine: &Arc<dyn Engine>,
        what: Ask,
        file: PathBuf,
    ) {
        let (engine, dir) = (engine.clone(), d.doc.dir.clone());
        let name = file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.run(ctx, tf(K::Importing, &[("name", &name)]), move |_| {
            if what == Ask::PickVideo {
                return Ok(Done::Take(Box::new(engine.import_video(&dir, &file)?)));
            }
            let ratio = shape(&file).unwrap_or(1.6);
            let path = engine.import(&dir, &file)?;
            Ok(match what {
                Ask::PickBackground => Done::Background(path),
                Ask::PickMusic => Done::Music(path),
                Ask::PickLogo => Done::Logo(path),
                Ask::ReplaceImage(id) => Done::Replace(id, path),
                _ => Done::Image(path, ratio),
            })
        });
    }

    /// The zooms of the automatic edit alone, over the cuts as they are.
    pub fn zooms(&mut self, ctx: &egui::Context, d: &Desk, engine: &Arc<dyn Engine>, scale: f32) {
        let (engine, dir, p) = (engine.clone(), d.doc.dir.clone(), d.doc.p().clone());
        self.run(ctx, t(K::FindingZooms).into(), move |_| {
            let mut analyses = HashMap::new();
            for take in &p.takes {
                if let Some(path) = &take.telemetry {
                    let telemetry = Some(engine.telemetry(&dir, path)?);
                    analyses.insert(
                        take.id.clone(),
                        TakeAnalysis {
                            telemetry,
                            ..Default::default()
                        },
                    );
                }
            }
            let mut copy = (*p).clone();
            for c in &mut copy.clips {
                // As if made by hand, or they would be planned again.
                c.cuts.iter_mut().for_each(|k| k.reason = CutReason::Manual);
                c.speeds.iter_mut().for_each(|s| s.origin = Origin::Manual);
            }
            let only = AutoEditOptions {
                cut_silences: false,
                remove_fillers: false,
                remove_retakes: false,
                idle_speed: 1.0,
                zooms: true,
                zoom_scale: scale,
                captions: false,
                opening_card: false,
                closing_card: false,
                camera_layouts: false,
                full_screen: false,
                music: false,
                ..Default::default()
            };
            auto_edit(&mut copy, &analyses, &only);
            copy.zooms.retain(|z| z.origin == Origin::Auto);
            Ok(Done::Zooms(copy.zooms))
        });
    }

    pub fn looking(&self) -> bool {
        self.jobs.iter().any(|j| j.face.is_some())
    }
    /// For what finds the face on its way. If that is given up, the panel looks for it again.
    pub fn stop_looking(&mut self) {
        self.stop(|j| j.face.is_some());
    }
    /// For a face that is not going to be used. Whoever wants it after all has it looked for again.
    pub fn face_unused(&mut self) {
        self.stop(|j| j.unasked);
        self.looked.clear();
    }
    fn stop(&mut self, which: impl Fn(&Job) -> bool) {
        self.jobs.retain(|j| {
            let stop = which(j);
            if stop {
                j.cancel.store(true, Relaxed);
                self.looked.clear();
            }
            !stop
        });
    }
    /// Looks for the face in the recordings in which nobody did. By itself only once for each: when it was stopped or
    /// failed, the person asks for it `again`.
    pub fn face(&mut self, ctx: &egui::Context, d: &Desk, engine: &Arc<dyn Engine>, again: bool) {
        if self.looking() {
            return;
        }
        if again {
            self.looked.clear();
        }
        let p = d.doc.p().clone();
        let new = |t: &&Take| t.camera.is_some() && t.faces.is_none() && !self.looked.contains(&t.id);
        let takes: Vec<Take> = p.takes.iter().filter(new).cloned().collect();
        if takes.is_empty() {
            return;
        }
        self.looked.extend(takes.iter().map(|t| t.id.clone()));
        let (engine, dir) = (engine.clone(), d.doc.dir.clone());
        let done = Progress::default();
        let told = done.clone();
        let job = self.run(ctx, t(K::FindingFace).into(), move |stop| {
            let count = takes.len() as f32;
            let mut found = HashMap::new();
            for (n, t) in takes.into_iter().enumerate() {
                let tell = &mut |k: f32| told.store(((n as f32 + k) / count).to_bits(), Relaxed);
                let faces = engine.find_faces(&dir, &t, tell, stop)?;
                found.insert(t.id, faces);
            }
            Ok(Done::Faces(found))
        });
        (job.face, job.unasked) = (Some(done), !again);
    }
    /// The camera of the automatic edit alone, over the cuts as they are.
    pub fn talk(
        &mut self,
        ctx: &egui::Context,
        d: &Desk,
        engine: &Arc<dyn Engine>,
        options: &AutoEditOptions,
    ) {
        // Asking twice is asking again.
        self.stop_looking();
        self.looked.extend(d.p().takes.iter().map(|t| t.id.clone()));
        let options = AutoEditOptions {
            camera_layouts: true,
            talk_full: true,
            ..options.clone()
        };
        let (engine, dir, p) = (engine.clone(), d.doc.dir.clone(), d.doc.p().clone());
        let done = Progress::default();
        let told = done.clone();
        self.run(ctx, t(K::FindingTalk).into(), move |stop| {
            let tell = &mut |k: f32| told.store(k.to_bits(), Relaxed);
            let moments = engine.camera_moments(&dir, &p, &options, tell, stop)?;
            Ok(Done::Talk(moments, options.talk_after))
        })
        .face = Some(done);
    }

    pub fn ask(&mut self, ctx: &egui::Context, d: &Desk, engine: &Arc<dyn Engine>, cfg: AiConfig, what: Ask) {
        let (engine, p) = (engine.clone(), d.doc.p().clone());
        match what {
            Ask::Metadata => self.run(ctx, t(K::WritingTexts).into(), move |stop| {
                Ok(Done::Meta(engine.metadata(cfg, &p, stop)?))
            }),
            Ask::Motion(prompt) => self.run(ctx, t(K::DrawingMotion).into(), move |stop| {
                let (w, h) = p.output_size(1080);
                Ok(Done::Motion(engine.motion(
                    cfg,
                    &prompt,
                    w as f32 / h.max(1) as f32,
                    stop,
                )?))
            }),
            Ask::Translate(lang) => {
                let name = super::inspector::lang_name(&lang);
                self.run(ctx, tf(K::Translating, &[("lang", &name)]), move |stop| {
                    let mut out = vec![];
                    for take in p.takes.iter().filter(|t| t.transcript.is_some()) {
                        let cues = takeo_core::captions::transcript_cues(take);
                        if cues.is_empty() {
                            continue;
                        }
                        let cues = engine.translate(cfg.clone(), &cues, &lang, stop)?;
                        let lang = lang.clone();
                        out.push((take.id.clone(), Translation { lang, cues }));
                    }
                    Ok(Done::Translated(out))
                })
            }
            _ => return,
        };
    }

    pub fn poll(&mut self, d: &mut Desk) {
        let mut i = 0;
        while let Some(j) = self.jobs.get(i) {
            let r = match j.rx.try_recv() {
                Err(TryRecvError::Empty) => {
                    i += 1;
                    continue;
                }
                Ok(r) => r,
                Err(TryRecvError::Disconnected) => Err(t(K::WorkStopped).into()),
            };
            let stopped = self.jobs.remove(i).cancel.load(Relaxed);
            match r {
                _ if stopped => {}
                Ok(done) => finish(d, done),
                Err(e) => d.complain(e),
            }
        }
    }

    /// What is going on, with a way out.
    pub fn chip(&mut self, ui: &mut Ui) {
        let mut stop = None;
        if let Some(j) = self.jobs.last() {
            ui.add_space(6.0);
            if icon_button(ui, ic::X, t(K::Cancel)).clicked() {
                stop = Some(self.jobs.len() - 1);
            }
            if let Some(done) = &j.face {
                let done = percent(f32::from_bits(done.load(Relaxed)));
                ui.label(RichText::new(done).font(mono(12.0)).color(Tokens::TEXT2));
            }
            ui.scope(|ui| {
                ui.set_max_width(190.0);
                ui.add(egui::Label::new(RichText::new(&j.label).size(12.0).color(Tokens::TEXT2)).truncate());
            });
            ui.add(egui::Spinner::new().size(13.0).color(Tokens::FOCUS));
        }
        if let Some(i) = stop {
            self.jobs.remove(i).cancel.store(true, Relaxed);
        }
    }
}

/// Only where nobody had looked: the project may have changed since the job began.
fn keep_faces(p: &mut Project, mut found: HashMap<Id, Vec<FaceAt>>) {
    for t in p.takes.iter_mut().filter(|t| t.faces.is_none()) {
        t.faces = found.remove(&t.id);
    }
}

fn finish(d: &mut Desk, done: Done) {
    match done {
        Done::Background(path) => {
            let mut canvas = d.p().canvas.clone();
            canvas.set_background(canvas.background.picture(path));
            d.doc.op(EditOp::SetCanvas { canvas });
        }
        Done::Music(path) => {
            d.tab = Tab::Sound;
            super::inspector::put_music(d, path);
        }
        Done::Logo(path) => {
            let mut brand = d.p().brand.clone();
            brand.logo = Some(path);
            d.doc.op(EditOp::SetBrand { brand });
        }
        Done::Image(path, ratio) => {
            // A third of the width, in its own proportions whatever the shape of the video.
            let (w, h) = d.p().output_size(1080);
            let canvas = w as f32 / h.max(1) as f32;
            let mut width: f32 = 0.34;
            let mut height = width * canvas / ratio;
            if height > 0.6 {
                width *= 0.6 / height;
                height = 0.6;
            }
            let rect = Rect::new((1.0 - width) / 2.0, (1.0 - height) / 2.0, width, height);
            let kind = OverlayKind::Image {
                rect,
                path,
                radius: 0.0,
            };
            d.add_overlay(kind, Space::Canvas, 5 * SEC);
            d.tab = Tab::Elements;
        }
        Done::Replace(id, new) => {
            // It may have been deleted while the file was copied.
            if let Some(mut o) = d.p().overlays.iter().find(|o| o.id == id).cloned() {
                if let OverlayKind::Image { path, .. } = &mut o.kind {
                    *path = new;
                }
                d.doc.op(EditOp::PutOverlay { overlay: Box::new(o) });
            }
        }
        Done::Take(take) => {
            let mut p = d.p().clone();
            let first = p.clips.is_empty();
            let clip = Clip {
                source: ClipSource::Take {
                    take: take.id.clone(),
                },
                range: takeo_core::time::TimeRange::new(0, take.duration),
                ..Default::default()
            };
            let sel = Sel::Clip(clip.id.clone());
            p.takes.push(*take);
            p.clips.push(clip);
            d.doc.replace(p);
            d.select(sel);
            if !first {
                let last = d.p().clips.len() - 1;
                if let Some(r) = d.doc.map().clip_range(last) {
                    d.go(r.start);
                }
            }
            d.say(t(K::VideoAdded), true);
        }
        Done::Zooms(zooms) => {
            let mut ops: Vec<EditOp> = d
                .p()
                .zooms
                .iter()
                .filter(|z| z.origin == Origin::Auto)
                .map(|z| EditOp::Remove { id: z.id.clone() })
                .collect();
            let n = zooms.len();
            ops.extend(zooms.into_iter().map(|zoom| EditOp::PutZoom { zoom }));
            if n == 0 {
                d.complain(t(K::NoZoomsFound));
            } else if d.doc.edit(&ops, None) {
                d.tidy();
                let text = if n == 1 {
                    t(K::DidZoom).into()
                } else {
                    tf(K::DidZooms, &[("n", &n)])
                };
                d.say(text, true);
            }
        }
        Done::Faces(found) => {
            let seen = found.values().any(|f| !f.is_empty());
            let mut p = d.p().clone();
            keep_faces(&mut p, found);
            d.doc.replace(p);
            d.say(t(if seen { K::FaceFound } else { K::NoFace }), seen);
        }
        Done::Talk(moments, still) => {
            // In others the camera only steps aside of what is done under it.
            let full = |s: &&CameraSpan| s.layout == CameraLayout::Full;
            let n = moments.spans.iter().filter(full).count();
            let mut p = d.p().clone();
            keep_faces(&mut p, moments.faces);
            p.camera_spans.retain(|s| s.origin != Origin::Auto);
            // Where two meet the last one wins, and that is the one made by hand.
            p.camera_spans.splice(0..0, moments.spans);
            let changed = p.camera_spans != d.p().camera_spans;
            d.doc.replace(p);
            d.tidy();
            match n {
                0 => d.say(tf(K::NoTalkFound, &[("n", &(still / SEC))]), changed),
                1 => d.say(t(K::DidCamera), true),
                _ => d.say(tf(K::DidCameras, &[("n", &n)]), true),
            }
        }
        Done::Translated(list) => {
            let mut captions = d.p().captions.clone();
            captions.lang = list.first().map(|t| t.1.lang.clone());
            captions.enabled = true;
            let mut ops: Vec<EditOp> = list
                .into_iter()
                .map(|(take, translation)| EditOp::PutTranslation { take, translation })
                .collect();
            if ops.is_empty() {
                return;
            }
            ops.push(EditOp::SetCaptions { captions });
            if d.doc.edit(&ops, None) {
                d.say(t(K::TranslationDone), true);
            }
        }
        Done::Meta(meta) => {
            if d.doc.op(EditOp::SetMeta { meta }) {
                d.say(t(K::TextsDone), true);
            }
        }
        Done::Motion(scene) => {
            d.add_overlay(
                OverlayKind::Motion {
                    rect: Rect::UNIT,
                    scene,
                },
                Space::Canvas,
                5 * SEC,
            );
            d.tab = Tab::Elements;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_shape_of_an_image_comes_from_its_header() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("a.png");
        let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        b.extend([0, 0, 4, 0, 0, 0, 2, 0]);
        std::fs::write(&f, &b).unwrap();
        assert_eq!(shape(&f), Some(2.0));
        // JFIF block, then the frame header.
        let j = [
            0xff, 0xd8, 0xff, 0xe0, 0, 4, 0, 0, 0xff, 0xc0, 0, 11, 8, 0, 100, 0, 50, 1,
        ];
        std::fs::write(&f, j).unwrap();
        assert_eq!(shape(&f), Some(0.5));
        std::fs::write(&f, [0xff, 0xd8, 0xff]).unwrap();
        assert_eq!(shape(&f), None);
    }
}
