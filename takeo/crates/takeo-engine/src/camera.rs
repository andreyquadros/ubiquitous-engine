//! What the pictures of a recording tell: where the face is, whether the screen moves by itself, and with both, when
//! it is better to look at the person than at the screen.

use crate::decode::Reader;
use crate::project::label;
use crate::{face, pipeline, Error, ProjectDir, Result};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use takeo_core::autoedit::{self, AutoEditOptions, TakeAnalysis};
use takeo_core::model::{CameraSpan, CutReason, FaceAt, Id, MediaRef, Origin, Project, Take};
use takeo_core::time::{merge_ranges, TimeRange, Us, SEC};
use takeo_media::{DecodeOptions, Nv12Frame};

/// What the automatic edit does with the camera, on its own.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CameraMoments {
    /// All of `Origin::Auto`: they replace the automatic ones of the project.
    pub spans: Vec<CameraSpan>,
    /// Faces found on the way, by take. A take that already had them is not here.
    pub faces: HashMap<Id, Vec<FaceAt>>,
}

/// Looks for the face in the camera's picture along a take; `Take::faces` receives the answer. Empty when nobody is
/// seen, and for a take without camera. Blocks for as long as it takes to decode the file.
pub fn find_faces(
    dir: &ProjectDir,
    take: &Take,
    progress: &mut dyn FnMut(f32),
    cancel: &AtomicBool,
) -> Result<Vec<FaceAt>> {
    let Some(camera) = &take.camera else {
        progress(1.0);
        return Ok(vec![]);
    };
    face::follow(
        &mut film(dir, camera, face::WHOLE)?,
        take.duration,
        progress,
        cancel,
    )
}

/// The small pictures of a file, by take time.
fn film(
    dir: &ProjectDir,
    file: &MediaRef,
    size: u32,
) -> Result<impl FnMut(Us) -> Result<Option<Arc<Nv12Frame>>>> {
    let options = DecodeOptions { max_size: Some(size) };
    let (mut reader, offset) = (Reader::open(&dir.resolve(&file.path), options)?, file.offset);
    Ok(move |t| Ok(reader.at(t - offset)?.map(|s| s.frame)))
}

/// Where the automatic edit would put the camera with `options`, over the cuts, zooms and texts as they are.
pub fn camera_moments(
    dir: &ProjectDir,
    p: &Project,
    options: &AutoEditOptions,
    progress: &mut dyn FnMut(f32),
    cancel: &AtomicBool,
) -> Result<CameraMoments> {
    let mut p = p.clone();
    let mut analyses = HashMap::new();
    let telemetry: HashMap<Id, _> = dir.telemetry(&p, &mut |_| {}).into_iter().collect();
    let filmed = |t: &&Take| t.camera.is_some() && p.clips.iter().any(|c| c.take_id() == Some(&t.id));
    let takes: Vec<&Take> = p.takes.iter().filter(filmed).collect();
    for (n, t) in takes.iter().enumerate() {
        // Where there are words they say when somebody talks, and nobody waits for the voice to be measured.
        let voice = t.transcript.is_none();
        let told = &mut |k: f32| progress(0.1 * (n as f32 + k) / takes.len() as f32);
        let (mut a, _) = pipeline::listen(dir, &p, t, voice, told, &mut vec![], cancel)?;
        a.telemetry = telemetry.get(&t.id).cloned();
        analyses.insert(t.id.clone(), a);
    }
    let seen = watch(
        dir,
        &p,
        &analyses,
        options,
        &mut |k| progress(0.1 + 0.9 * k),
        cancel,
    )?;
    for (id, moving) in seen.moving {
        analyses.entry(id).or_default().moving = moving;
    }

    // As if made by hand, or they would be planned again.
    for c in &mut p.clips {
        c.cuts.iter_mut().for_each(|k| k.reason = CutReason::Manual);
        c.speeds.iter_mut().for_each(|s| s.origin = Origin::Manual);
    }
    p.zooms.iter_mut().for_each(|z| z.origin = Origin::Manual);
    p.full_spans.iter_mut().for_each(|s| s.origin = Origin::Manual);
    let only = AutoEditOptions {
        cut_silences: false,
        remove_fillers: false,
        remove_retakes: false,
        idle_speed: 1.0,
        zooms: false,
        captions: false,
        opening_card: false,
        closing_card: false,
        full_screen: false,
        music: false,
        highlights: false,
        ..options.clone()
    };
    autoedit::auto_edit(&mut p, &analyses, &only);
    p.camera_spans.retain(|s| s.origin == Origin::Auto);
    Ok(CameraMoments {
        spans: p.camera_spans,
        faces: seen.faces,
    })
}

/// What only the pictures tell, by take.
#[derive(Default)]
pub(crate) struct Seen {
    /// `TakeAnalysis::moving`.
    pub moving: HashMap<Id, Vec<TimeRange>>,
    /// Of the takes that had none yet.
    pub faces: HashMap<Id, Vec<FaceAt>>,
    /// Ready to show.
    pub warnings: Vec<String>,
}

/// Looks at the takes with a camera among those analysed. Only being cancelled is an error.
pub(crate) fn watch(
    dir: &ProjectDir,
    p: &Project,
    analyses: &HashMap<Id, TakeAnalysis>,
    options: &AutoEditOptions,
    progress: &mut dyn FnMut(f32),
    cancel: &AtomicBool,
) -> Result<Seen, Error> {
    let takes = p.takes.iter().filter(|t| p.camera.enabled && t.camera.is_some());
    let takes: Vec<(&Take, &TakeAnalysis)> = takes.filter_map(|t| Some((t, analyses.get(&t.id)?))).collect();
    let still = takes
        .iter()
        .map(|(t, a)| autoedit::still_stretches(t, a, options));
    let still: Vec<Vec<TimeRange>> = still.collect();
    // With the seconds to look at: every other one where the screen stands still, of it and of the camera, and for the
    // face the camera all along.
    let mut looks: Vec<(usize, Eyes, Us)> = vec![];
    for (i, (t, _)) in takes.iter().enumerate() {
        let alone = still[i].iter().map(|r| r.len()).sum::<Us>() / 2;
        if alone > 0 {
            looks.push((i, Eyes::On(&t.screen, moving), alone));
            looks.extend(t.camera.iter().map(|c| (i, Eyes::On(c, lifeless), alone)));
        }
        if p.camera.center_face && t.faces.is_none() {
            looks.push((i, Eyes::Face, t.duration));
        }
    }
    let look = |n: usize, told: &mut dyn FnMut(f32)| {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled.into());
        }
        let i = looks[n].0;
        Ok(match &looks[n].1 {
            Eyes::On(file, look) => {
                Found::Moving(look(&mut film(dir, file, SMALL)?, &still[i], told, cancel)?)
            }
            Eyes::Face => Found::Faces(find_faces(dir, takes[i].0, told, cancel)?),
        })
    };
    let share: Vec<f32> = looks.iter().map(|l| l.2 as f32).collect();

    let mut seen = Seen::default();
    // One for each film of a take, in the half of the processor that the transcription leaves to the others: its
    // threads never sleep, and when one of them loses its core all of them wait.
    let hands = (num_cpus::get_physical() / 2).clamp(1, 3);
    for (n, found) in at_once(hands, &share, look, progress).into_iter().enumerate() {
        let t = takes[looks[n].0].0;
        match (found, &looks[n].1) {
            (Ok(Found::Moving(m)), _) => seen.moving.entry(t.id.clone()).or_default().extend(m),
            (Ok(Found::Faces(f)), _) => {
                seen.faces.insert(t.id.clone(), f);
            }
            (Err(_), _) if cancel.load(Ordering::Relaxed) => return Err(Error::Cancelled),
            // Then nobody knows, as before anybody looked.
            (Err(e), Eyes::On(file, _)) => {
                tracing::warn!(take = %t.id, file = file.path, "no pictures: {e:#}")
            }
            (Err(e), Eyes::Face) => seen.warnings.push(format!(
                "A câmera de “{}” não pôde ser centralizada no rosto: {e:#}.",
                label(t)
            )),
        }
    }
    progress(1.0);
    Ok(seen)
}

/// What is looked for in the films of a take.
enum Eyes<'a> {
    On(&'a MediaRef, Look),
    Face,
}
enum Found {
    Moving(Vec<TimeRange>),
    Faces(Vec<FaceAt>),
}
/// Does what takes these shares of the time, `hands` at once, because each one spends most of it reading a file of its
/// own. The answers come in order.
fn at_once<T: Send>(
    hands: usize,
    share: &[f32],
    work: impl Fn(usize, &mut dyn FnMut(f32)) -> Result<T> + Sync,
    progress: &mut dyn FnMut(f32),
) -> Vec<Result<T>> {
    let told: Vec<AtomicU32> = share.iter().map(|_| AtomicU32::new(0)).collect();
    let (next, done) = (AtomicUsize::new(0), Mutex::new(vec![]));
    let hand = || loop {
        let n = next.fetch_add(1, Ordering::Relaxed);
        let Some(told) = told.get(n) else { break };
        let r = work(n, &mut |k| told.store(k.to_bits(), Ordering::Relaxed));
        told.store(1f32.to_bits(), Ordering::Relaxed);
        done.lock().push((n, r));
    };
    let all = share.iter().sum::<f32>().max(1.0);
    std::thread::scope(|s| {
        let hands: Vec<_> = (0..hands.min(share.len())).map(|_| s.spawn(hand)).collect();
        while !hands.iter().all(|h| h.is_finished()) {
            let done = share.iter().zip(&told);
            let done = done.map(|(s, k)| s * f32::from_bits(k.load(Ordering::Relaxed)));
            progress(done.sum::<f32>() / all);
            std::thread::sleep(Duration::from_millis(20));
        }
    });
    let mut done = done.into_inner();
    done.sort_by_key(|(n, _)| *n);
    done.into_iter().map(|(_, r)| r).collect()
}

/// Longest side of a picture that is only compared with the next one.
const SMALL: u32 = 160;
/// What there is in the `still` stretches of what `film` shows.
type Look = fn(
    film: &mut dyn FnMut(Us) -> Result<Option<Arc<Nv12Frame>>>,
    still: &[TimeRange],
    progress: &mut dyn FnMut(f32),
    cancel: &AtomicBool,
) -> Result<Vec<TimeRange>>;

/// The stretches to look at, in order, and how often: a thousand pictures of a take, whatever its length.
fn spread(still: &[TimeRange]) -> (Vec<TimeRange>, Us) {
    const EVERY: Us = 2 * SEC;
    const MOST: usize = 1000;
    // Each stretch needs a few. When there are too many it is the longest that matter.
    let mut still = still.to_vec();
    still.sort_by_key(|r| -r.len());
    still.truncate(MOST / 5);
    still.sort_by_key(|r| r.start);
    let all: Us = still.iter().map(|r| r.len()).sum();
    (still, EVERY.max(all / (MOST * 2 / 5) as Us))
}

/// What there is to see in the `still` stretches of what `film` shows, although nobody touches anything: a page that
/// has just come, a video that plays, a program at work, a text that is being written.
fn moving(
    film: &mut dyn FnMut(Us) -> Result<Option<Arc<Nv12Frame>>>,
    still: &[TimeRange],
    progress: &mut dyn FnMut(f32),
    cancel: &AtomicBool,
) -> Result<Vec<TimeRange>> {
    /// The page that a click opens was not there this long before the hand stopped.
    const JUST: Us = 3 * SEC;
    /// What is new stays for this long, to be read.
    const READ: Us = 6 * SEC;
    /// With something new in as many pictures in a row a text is being written, however little that is.
    const WRITTEN: usize = 3;
    let (still, every) = spread(still);
    let all: Us = still.iter().map(|r| r.len()).sum();
    let (mut found, mut done, mut last) = (vec![], 0, 0);
    for r in still {
        let steps = (r.len() / every).max(1);
        let Some(f) = film((r.start - JUST).max(last))? else {
            return Ok(found);
        };
        let mut before = small(&f);
        // Where something changed already: a caret, a clock and an animation do it there again and again, while a
        // letter that is written is beside the one before.
        let mut known = vec![false; before.len()];
        let (mut news, mut since) = (0, r.start);
        for n in 0..=steps {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled.into());
            }
            progress((done as f32 + (r.len() * n / steps) as f32) / all as f32);
            let t = r.start + r.len() * n / steps;
            let Some(f) = film(t)? else { return Ok(found) };
            let now = small(&f);
            let changed: Vec<usize> = (0..now.len().min(before.len()))
                .filter(|i| now[*i].abs_diff(before[*i]) > 8)
                .collect();
            // More than a fortieth of the picture: a notice in the corner and what the codec does to a still picture
            // are less.
            if changed.len() * 40 > now.len() {
                found.push(TimeRange::new(last.max(r.start), (t + READ).min(r.end)));
                known.fill(false);
                (news, since) = (0, t);
            } else if n > 0 {
                let new = |i: &&usize| !std::mem::replace(&mut known[**i], true);
                if changed.iter().filter(new).count() * 5000 > now.len() {
                    news += 1;
                } else {
                    (news, since) = (0, t);
                }
                if news >= WRITTEN {
                    found.push(TimeRange::new(since, (t + READ).min(r.end)));
                }
            }
            (last, before) = (t, now);
        }
        done += r.len();
    }
    Ok(merge_ranges(found, 0))
}
/// Where a camera has nobody to show: it is covered, or it stopped and what is left is its last picture.
fn lifeless(
    film: &mut dyn FnMut(Us) -> Result<Option<Arc<Nv12Frame>>>,
    still: &[TimeRange],
    progress: &mut dyn FnMut(f32),
    cancel: &AtomicBool,
) -> Result<Vec<TimeRange>> {
    /// As many pictures in a row: a head may be twice in the same place.
    const SAME: Us = 4;
    let (still, every) = spread(still);
    let all: Us = still.iter().map(|r| r.len()).sum();
    let (mut found, mut done) = (vec![], 0);
    for r in still {
        let steps = (r.len() / every).max(SAME - 1);
        // The first of those that are the same, how many they are, and the one before them.
        let (mut first, mut same, mut since, mut last) = (vec![], 0, r.start, r.start);
        for n in 0..=steps {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled.into());
            }
            progress((done as f32 + (r.len() * n / steps) as f32) / all as f32);
            let t = r.start + r.len() * n / steps;
            let Some(f) = film(t)? else { return Ok(found) };
            let now = small(&f);
            if nobody(&first, &now) {
                same += 1;
            } else {
                (first, same, since) = (now, 1, last);
            }
            if same >= SAME {
                // Until the next one, which may find the person back.
                found.push(TimeRange::new(since, (t + r.len() / steps).min(r.end)));
            }
            last = t;
        }
        done += r.len();
    }
    Ok(merge_ranges(found, 0))
}
/// Whether two pictures of a camera, seconds apart, are both only the dark, or the same one: whoever talks is never that
/// still.
fn nobody(a: &[u8], b: &[u8]) -> bool {
    /// Up to here it is what the codec does to a picture that stays.
    const CODEC: u8 = 4;
    /// Even in a dark room a person is further than this from the rest of the picture.
    const FLAT: u8 = 16;
    let few = |n: usize| n * 1000 <= a.len();
    let flat = |v: &[u8]| {
        let mean = v.iter().map(|x| *x as usize).sum::<usize>() / v.len().max(1);
        few(v.iter().filter(|x| x.abs_diff(mean as u8) > FLAT).count())
    };
    let same = || few(a.iter().zip(b).filter(|(a, b)| a.abs_diff(**b) > CODEC).count());
    a.len() == b.len() && (flat(a) && flat(b) || same())
}
/// A picture to be compared with another: so few pixels that a blinking caret is not seen in them.
fn small(f: &Nv12Frame) -> Vec<u8> {
    let k = (SMALL as f32 / f.width.max(f.height) as f32).min(1.0);
    let to = |v: u32| ((v as f32 * k) as u32).max(1);
    face::shrink(f, [0, 0, f.width, f.height], (to(f.width), to(f.height)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use takeo_core::time::MS;

    const W: u32 = 640;
    const H: u32 = 360;

    /// Fills a part of the picture, in pixels.
    fn fill(y: &mut [u8], [l, t, w, h]: [u32; 4], v: impl Fn(u32, u32) -> u8) {
        for (r, line) in y.chunks_exact_mut(W as usize).enumerate() {
            for (c, p) in line.iter_mut().enumerate() {
                let (c, r) = (c as u32, r as u32);
                if (l..l + w).contains(&c) && (t..t + h).contains(&r) {
                    *p = v(c - l, r - t);
                }
            }
        }
    }
    /// The same at the same place and moment, different elsewhere.
    fn random(x: u32, y: u32, z: u32) -> u8 {
        let v = (x.wrapping_mul(73_856_093) ^ y.wrapping_mul(19_349_663) ^ z.wrapping_mul(83_492_791)) | 1;
        (v.wrapping_mul(2_654_435_761) >> 24) as u8
    }
    /// A window with text, and what `draw` adds.
    fn screen(t: Us, draw: impl Fn(Us, &mut [u8])) -> Result<Option<Arc<Nv12Frame>>> {
        let mut y = vec![90; (W * H) as usize];
        fill(&mut y, [60, 40, 480, 280], |_, _| 245);
        fill(&mut y, [80, 60, 380, 230], |x, y| {
            match y % 12 < 7 && random(x / 2, y, 0) > 150 {
                true => 40,
                false => 245,
            }
        });
        draw(t, &mut y);
        Ok(Some(Arc::new(Nv12Frame {
            width: W,
            height: H,
            pts: t,
            y,
            y_stride: W,
            uv: vec![],
            uv_stride: W,
            color: Default::default(),
        })))
    }
    fn look(still: &[TimeRange], draw: impl Fn(Us, &mut [u8])) -> Vec<TimeRange> {
        let film = &mut |t| screen(t, &draw);
        moving(film, still, &mut |_| {}, &AtomicBool::new(false)).unwrap()
    }
    fn secs(a: Us, b: Us) -> TimeRange {
        TimeRange::new(a * SEC, b * SEC)
    }

    #[test]
    fn what_is_done_at_once_is_told_as_one_thing() {
        // The first ones end last.
        let (busy, most) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let work = |n: usize, told: &mut dyn FnMut(f32)| {
            most.fetch_max(busy.fetch_add(1, Ordering::Relaxed) + 1, Ordering::Relaxed);
            for k in 1..=4 {
                std::thread::sleep(Duration::from_millis(30 / (n as u64 + 1)));
                told(k as f32 / 4.0);
            }
            busy.fetch_sub(1, Ordering::Relaxed);
            match n {
                2 => anyhow::bail!("two"),
                n => Ok(n),
            }
        };
        let mut told = vec![];
        let r = at_once(3, &[4.0, 1.0, 1.0, 2.0, 2.0], work, &mut |k| told.push(k));
        let r: Vec<_> = r.into_iter().map(|r| r.map_err(|e| e.to_string())).collect();
        assert_eq!(r, [Ok(0), Ok(1), Err("two".into()), Ok(3), Ok(4)]);
        assert_eq!(most.into_inner(), 3);
        assert!(
            told.is_sorted() && told.iter().all(|k| (0.0..=1.0).contains(k)),
            "{told:?}"
        );
        assert!(at_once(3, &[], |n, _| Ok(n), &mut |_| {}).is_empty());
    }

    #[test]
    fn a_screen_that_nobody_touches_is_still() {
        let v = look(&[secs(3, 63)], |t, y| {
            let s = (t / SEC) as u32;
            // The caret of the editor, the clock of the system and a notice that comes and goes.
            fill(y, [200, 100, 2, 12], |_, _| if s % 4 < 2 { 0 } else { 245 });
            fill(y, [570, 4, 60, 12], |x, y| random(x / 3, y / 3, s));
            if (20..30).contains(&s) {
                fill(y, [470, 24, 150, 30], |_, _| 230);
            }
            // The codec never gives the same picture back.
            for (i, p) in y.iter_mut().enumerate() {
                *p = p.saturating_add(random(i as u32 / 8, i as u32 / W / 8, s) >> 5);
            }
        });
        assert_eq!(v, []);
    }

    #[test]
    fn what_moves_by_itself_is_found() {
        // A video that plays in a window between 21 and 41 s.
        let video = |t: Us, y: &mut [u8]| {
            if (21 * SEC..41 * SEC).contains(&t) {
                fill(y, [100, 80, 320, 180], |x, y| {
                    random(x / 40, y / 40, (t / SEC) as u32)
                });
            }
        };
        // What it leaves behind stays for a while too.
        assert_eq!(look(&[secs(0, 60)], video), [secs(20, 48)]);
        // Only where it was asked, and one stretch says nothing about the next.
        assert_eq!(
            look(&[secs(0, 20), secs(30, 38), secs(44, 60)], video),
            [secs(30, 38)]
        );
        // The lines of a program at work go up.
        let work = |t: Us, y: &mut [u8]| {
            let line = (t / SEC) as u32 * 3;
            fill(y, [60, 40, 480, 280], |x, y| {
                let words = random(0, y / 12 + line, 1) as u32 * 2;
                match y % 12 < 7 && x < words && random(x / 2, y, line) > 110 {
                    true => 220,
                    false => 20,
                }
            });
        };
        assert_eq!(look(&[secs(10, 30)], work), [secs(10, 30)]);
    }

    #[test]
    fn a_page_that_has_just_come_can_be_read() {
        // At 10 s a click opens another page.
        let page = |t: Us, y: &mut [u8]| {
            if t >= 10 * SEC {
                fill(y, [80, 60, 380, 230], |x, y| {
                    match y % 18 < 9 && random(x / 3, y, 7) > 120 {
                        true => 90,
                        false => 235,
                    }
                });
            }
        };
        assert_eq!(look(&[secs(0, 9), secs(11, 40)], page), [secs(11, 17)]);
        // It was there while the pointer still moved, or it only came after a while.
        assert_eq!(look(&[secs(14, 40)], page), []);
        assert_eq!(look(&[secs(2, 40)], page), [secs(8, 16)]);
    }

    #[test]
    fn what_is_written_little_by_little_is_found() {
        // Five letters per second in the last lines of the window: a program that answers, or somebody who types on a
        // Mac that does not let the keyboard be seen.
        let text = |until: Us| {
            move |t: Us, y: &mut [u8]| {
                for n in 0..((t - 20 * SEC).clamp(0, until - 20 * SEC) * 5 / SEC) as u32 {
                    fill(y, [84 + n % 70 * 5, 293 + n / 70 * 11, 3, 7], |_, _| 40);
                }
                // The clock, and an animation in a corner.
                let s = (t / SEC) as u32;
                fill(y, [570, 4, 60, 12], |x, y| random(x / 3, y / 3, s));
                fill(y, [560, 300, 60, 40], |x, y| random(x / 6, y / 6, s));
            }
        };
        assert_eq!(look(&[secs(0, 60)], text(36 * SEC)), [secs(20, 42)]);
        // Of a word or two there is nothing to follow.
        assert_eq!(look(&[secs(0, 60)], text(23 * SEC)), []);
    }

    #[test]
    fn a_camera_with_nobody_in_it_is_found() {
        let noise = |t: Us, strong: u32, y: &mut [u8]| {
            for (i, p) in y.iter_mut().enumerate() {
                *p += random(i as u32 / W, i as u32 % W, (t / MS) as u32) >> strong;
            }
        };
        // Somebody small in front of a wall, in a room with little light, `x` pixels from their place.
        let person = |x: u32, t: Us, y: &mut [u8]| {
            y.fill(30);
            fill(y, [300 + x, 150, 40, 54], |_, _| 80);
            noise(t, 5, y);
        };
        // The less light, the more noise.
        let dark = |t: Us, y: &mut [u8]| {
            y.fill(16);
            noise(t, 3, y);
        };
        let found = |still: &[TimeRange], draw: &dyn Fn(Us, &mut [u8])| {
            let film = &mut |t| screen(t, draw);
            lifeless(film, still, &mut |_| {}, &AtomicBool::new(false)).unwrap()
        };
        // The head moves by a pixel or two, and is now and then where it was before.
        let sway = |t: Us| [0, 2, 2, 1, 0, 0, 0, 3][(t / SEC / 2) as usize % 8];
        let alive = |t: Us, y: &mut [u8]| person(sway(t), t, y);
        assert_eq!(found(&[secs(0, 60), secs(70, 73)], &alive), []);
        assert_eq!(
            found(&[secs(0, 60), secs(70, 73)], &dark),
            [secs(0, 60), secs(70, 73)]
        );
        // It stops at 23 s and the last picture stays, or it is covered for a while.
        let stopped = |t: Us, y: &mut [u8]| alive(t.min(23 * SEC), y);
        assert_eq!(found(&[secs(0, 60)], &stopped), [secs(20, 60)]);
        let covered = |t: Us, y: &mut [u8]| match (21 * SEC..41 * SEC).contains(&t) {
            true => dark(t, y),
            false => alive(t, y),
        };
        assert_eq!(found(&[secs(0, 60)], &covered), [secs(20, 42)]);
    }

    #[test]
    fn a_long_take_costs_no_more_than_a_short_one() {
        let count = |still: Vec<TimeRange>| {
            let (mut n, mut last, mut told) = (0, 0, 0.0);
            let film = &mut |t| {
                n += 1;
                assert!(t >= last, "the file is read forwards");
                last = t;
                screen(0, |_, _| {})
            };
            let progress = &mut |k: f32| {
                assert!((told..=1.0).contains(&k), "{told} {k}");
                told = k;
            };
            moving(film, &still, progress, &AtomicBool::new(false)).unwrap();
            assert!(told > 0.9);
            n
        };
        assert_eq!(count(vec![secs(5, 25)]), 12);
        assert!((400..=800).contains(&count(vec![secs(0, 8 * 3600)])));
        let many = (0..2000).map(|i| secs(i * 12, i * 12 + 9)).collect();
        assert!((400..=800).contains(&count(many)));
    }

    #[test]
    fn it_can_be_stopped_and_a_file_that_ends_is_not_an_error() {
        let film = &mut |t| screen(t, |_, _| {});
        let e = moving(film, &[secs(0, 60)], &mut |_| {}, &AtomicBool::new(true)).unwrap_err();
        assert_eq!(e.downcast_ref::<Error>(), Some(&Error::Cancelled));
        let nothing = &mut |_| Ok(None);
        let v = moving(nothing, &[secs(0, 60)], &mut |_| {}, &AtomicBool::new(false));
        assert_eq!(v.unwrap(), []);
    }
}
