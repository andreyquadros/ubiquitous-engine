//! What to do with each stretch of one take: which words go, which pauses go, what may be fast-forwarded.
//!
//! Everything is relative to the recording itself (percentiles of its own level, its own words): a fixed level
//! in dB falls under the noise of a loud room, and then the whole take reads as speech.

use super::{talk, AutoEditOptions, LevelTrack, TakeAnalysis};
use crate::geom::Vec2;
use crate::model::{Clip, CutReason, MediaRef, Take, Word};
use crate::telemetry::{Click, CursorSample, Telemetry};
use crate::time::{merge_ranges, TimeRange, Us, MS, SEC};
use std::cmp::Ordering;

/// Longest take that is analysed. Keeps every sum far from overflow whatever the file says.
const MAX_TAKE: Us = 100 * 3600 * SEC;
/// A shorter cut is a jump of the picture for nothing.
pub(super) const MIN_CUT: Us = 200 * MS;
/// A dropped word alone may be shorter than that.
pub(super) const MIN_WORD_CUT: Us = 80 * MS;
/// Kept, wordless, inactive media between two cuts that is shorter than this goes with them.
const MIN_ISLAND: Us = 250 * MS;
const HEAD_KEEP: Us = 300 * MS;
const TAIL_KEEP: Us = 600 * MS;
/// The viewer has to see the pointer arrive and what the click did.
const CLICK_BEFORE: Us = 400 * MS;
const CLICK_AFTER: Us = 900 * MS;
/// Around a filler less room is enough: the pause next to it is what protects the click.
const CLICK_BEFORE_WORD: Us = 100 * MS;
const CLICK_AFTER_WORD: Us = 300 * MS;
/// A click this close to the end of the recording is the one that stopped it.
pub(super) const STOP_CLICK: Us = SEC;
/// Only longer stretches are fast-forwarded; on a shorter one the change of speed is more noticeable than the wait.
pub(super) const MIN_SPEED_SPAN: Us = 3 * SEC;
/// Normal speed left on each side of a fast-forward in a demo without voice.
const IDLE_MARGIN: Us = 500 * MS;

pub(super) struct TakePlan {
    /// Sorted and disjoint.
    pub cuts: Vec<(TimeRange, CutReason)>,
    /// Silent but busy: worth seeing, not worth waiting for. Also the waits of before the microphone.
    pub busy: Vec<TimeRange>,
    /// Pauses as a whole (clicks and the computer's sound excluded), fast-forwarded when they are not cut.
    pub quiet: Vec<TimeRange>,
    /// Speech that stays.
    pub speech: Vec<TimeRange>,
    /// Ends of the sentences that stay.
    pub sentence_ends: Vec<Us>,
    /// Words that stay, disjoint; empty without a transcript.
    pub words: Vec<TimeRange>,
    /// The same words, as they were written.
    pub said: Vec<Spoken>,
    /// From the end of a sentence to the start of the next. Without a transcript, wherever the voice stops.
    pub pauses: Vec<TimeRange>,
    /// There is something to look at or to hear although nobody touches anything.
    pub to_see: Vec<TimeRange>,
    pub activity: Activity,
    pub telemetry: Telemetry,
    pub warning: Option<Warning>,
    /// Until when there was no microphone: what was said, and whether anything was, is not known.
    pub unheard: Us,
}
/// What there is to tell about the sound of the microphone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Warning {
    /// It was muted, or it was another one.
    Silent,
    OnlyNoise,
    /// There may be a voice in the noise.
    Unclear,
}

pub(super) fn plan(take: &Take, a: &TakeAnalysis, o: &AutoEditOptions) -> TakePlan {
    let duration = take.duration.clamp(0, MAX_TAKE);
    let whole = TimeRange::new(0, duration);
    let telemetry = a
        .telemetry
        .as_ref()
        .map(|t| clean(t, duration))
        .unwrap_or_default();
    let activity = Activity::of(&telemetry, duration);
    let mut plan = TakePlan {
        cuts: vec![],
        busy: vec![],
        quiet: vec![],
        speech: vec![],
        sentence_ends: vec![],
        words: vec![],
        said: vec![],
        pauses: vec![],
        to_see: vec![],
        activity,
        telemetry,
        warning: None,
        unheard: take.mic.as_ref().map_or(0, MediaRef::late).min(duration),
    };
    let words = spoken_words(take, duration);
    let lang = take.transcript.as_ref().map_or("", |t| t.lang.as_str());
    let lang = lang.split(['-', '_']).next().unwrap_or("").to_lowercase();
    // Someone transcribed the take and heard nobody: whatever the microphone picked up is not speech.
    let nobody = take.transcript.is_some() && words.is_empty();
    let offset = take
        .mic
        .as_ref()
        .map_or(0, |m| m.offset.clamp(-duration, duration));
    let mut voice = match a.levels.as_ref().filter(|_| !nobody) {
        None => vec![],
        Some(l) => match voiced(l, offset, whole) {
            Some(v) if words.is_empty() && l.voice.len() != l.db.len() => {
                only_voice(v, &plan.telemetry, duration - plan.unheard)
            }
            Some(v) => v,
            None => {
                if words.is_empty() && l.db.iter().any(|d| *d > FLOOR_DB + 1.0) {
                    plan.warning = Some(Warning::Unclear);
                }
                vec![]
            }
        },
    };
    // Turned on a moment before the end, it had no time to hear anything.
    let listened = take.mic.is_some() && duration - plan.unheard >= 2 * SEC;
    if let Some(l) = a.levels.as_ref().filter(|_| listened) {
        if is_silent(l) {
            plan.warning = Some(Warning::Silent);
        } else if words.is_empty() && is_noise(l, &voice, offset) {
            voice.clear();
            plan.warning.get_or_insert(Warning::OnlyNoise);
        }
    }
    // Somebody on the other side of a call, or the video being shown: as much a part of the take as the voice.
    let playing = match (&a.system, &take.system) {
        (Some(l), Some(m)) => sounding(l, m.offset.clamp(-duration, duration), whole),
        _ => vec![],
    };
    // The sound of a notification says nothing about the picture.
    let heard = playing.iter().filter(|r| r.len() >= 1500 * MS);
    let to_see = [talk::shown(take, &plan.telemetry), a.moving.clone()].concat();
    let to_see = to_see.iter().chain(heard).filter_map(|r| r.intersect(&whole));
    plan.to_see = merge_ranges(to_see.collect(), 0);
    if words.is_empty() && voice.is_empty() {
        plan.quiet = idle_stretches(&plan.activity, &playing, whole);
        return plan;
    }
    // Nobody to be heard yet is not a pause: until then it is a recording without microphone.
    let unheard = TimeRange::new(0, plan.unheard);
    plan.busy = idle_stretches(&plan.activity, &playing, unheard);

    // ---- words to drop, unless a click happens on them
    let mut drop = words_to_drop(&words, &lang, o);
    let mut near_word = click_windows(&plan.telemetry, duration, CLICK_BEFORE_WORD, CLICK_AFTER_WORD);
    near_word.extend(&playing);
    let near_word = merge_ranges(near_word, 0);
    let dropped = {
        let mut v: Vec<(TimeRange, CutReason)> = vec![];
        let mut i = 0;
        while i < words.len() {
            let Some(reason) = drop[i] else {
                i += 1;
                continue;
            };
            let mut j = i;
            let mut r = words[i].at;
            while j + 1 < words.len() && drop[j + 1] == Some(reason) {
                j += 1;
                r.end = r.end.max(words[j].at.end);
            }
            if overlaps_any(&near_word, r) {
                drop[i..=j].fill(None);
            } else {
                v.push((r, reason));
            }
            i = j + 1;
        }
        v
    };
    let holes = merge_ranges(dropped.iter().map(|d| d.0).collect(), 0);

    // ---- speech to keep: the words, stretched to the edge of their own sound, and voice nobody transcribed
    let mut keep: Vec<TimeRange> = vec![];
    for (w, _) in words.iter().zip(&drop).filter(|(_, d)| d.is_none()) {
        keep.push(w.at);
        for v in overlapping(&voice, w.at) {
            keep.push(TimeRange::new(
                v.start.max(w.at.start - 200 * MS),
                v.end.min(w.at.end + 200 * MS),
            ));
        }
    }
    let covered = merge_ranges(
        words
            .iter()
            .map(|w| TimeRange::new(w.at.start - 80 * MS, w.at.end + 120 * MS))
            .collect(),
        0,
    );
    for v in &voice {
        keep.extend(subtract(*v, &covered).into_iter().filter(|s| s.len() >= 180 * MS));
    }
    let keep: Vec<TimeRange> = merge_ranges(keep, 0)
        .into_iter()
        .flat_map(|r| subtract(r, &holes))
        .collect();
    let said: Vec<&Spoken> = words
        .iter()
        .zip(&drop)
        .filter_map(|(w, d)| d.is_none().then_some(w))
        .collect();
    plan.sentence_ends = said.iter().filter(|w| w.ends).map(|w| w.at.end).collect();
    plan.to_see.extend(talk::pointing(&said));
    plan.to_see = merge_ranges(plan.to_see, 0);
    let next = said.iter().skip(1).map(|w| w.at.start).chain([duration]);
    plan.words = (said.iter().zip(next))
        .map(|(w, next)| TimeRange::new(w.at.start, w.at.end.min(next)))
        .collect();
    let sentences: Vec<TimeRange> = talk::sentences(&said)
        .map(|s| TimeRange::new(s[0].at.start, s[s.len() - 1].at.end))
        .collect();
    let told = if said.is_empty() { &keep } else { &sentences };
    plan.pauses = (0..=told.len())
        .map(|i| {
            let from = i.checked_sub(1).map_or(0, |i| told[i].end);
            TimeRange::new(from, told.get(i).map_or(duration, |r| r.start))
        })
        .collect();

    // ---- the gaps between kept speech
    let mut untouched = click_windows(&plan.telemetry, duration, CLICK_BEFORE, CLICK_AFTER);
    untouched.extend(&playing);
    let untouched = merge_ranges(untouched, 0);
    let breath = 2 * o.padding.clamp(0, 2 * SEC);
    let min_silence = o.min_silence.max(MIN_CUT);
    let mut raw: Vec<(TimeRange, CutReason)> = vec![];
    for i in 0..=keep.len() {
        let gap = TimeRange::new(
            i.checked_sub(1)
                .and_then(|i| keep.get(i))
                .map_or(0, |r| r.end)
                .max(plan.unheard),
            keep.get(i).map_or(duration, |r| r.start),
        );
        if gap.is_empty() {
            continue;
        }
        let first = dropped.partition_point(|d| d.0.end <= gap.start);
        let inside: Vec<(TimeRange, CutReason)> = dropped[first..]
            .iter()
            .take_while(|d| d.0.start < gap.end)
            .copied()
            .collect();
        let (head, tail) = (i == 0 && plan.unheard == 0, i == keep.len());
        let long = gap.len()
            >= if head || tail {
                HEAD_KEEP + TAIL_KEEP
            } else {
                min_silence
            };
        if inside.is_empty() && !long {
            continue;
        }
        // Air left next to speech: a sentence end breathes more than the middle of one.
        let ended = near(&plan.sentence_ends, gap.start, 250 * MS);
        let budget = if ended { breath * 3 / 2 } else { breath };
        let (mut before, mut after) = (budget * 55 / 100, budget * 45 / 100);
        if let (Some(a), Some(b)) = (inside.first(), inside.last()) {
            // Never more than what was really there around the word that goes.
            before = before.min(a.0.start - gap.start).max(0);
            after = after.min(gap.end - b.0.end).max(0);
        }
        if head {
            (before, after) = (0, HEAD_KEEP.min(gap.len()));
        }
        if tail {
            (before, after) = (TAIL_KEEP.min(gap.len()), 0);
        }
        let span = TimeRange::new(gap.start + before, gap.end - after);
        for d in &inside {
            raw.extend(d.0.intersect(&gap).map(|r| (r, d.1)));
        }
        let words_inside: Vec<TimeRange> = inside.iter().map(|d| d.0).collect();
        for pause in subtract(span, &words_inside) {
            for idle in subtract(pause, &untouched) {
                plan.quiet.push(idle);
                let (busy, still) = plan.activity.split(idle);
                plan.busy
                    .extend(busy.into_iter().filter(|b| b.len() >= MIN_SPEED_SPAN));
                if o.cut_silences {
                    raw.extend(still.into_iter().map(|r| (r, CutReason::Silence)));
                }
            }
        }
    }
    plan.cuts = join_cuts(raw, |island| {
        overlaps_any(&keep, island) || overlaps_any(&untouched, island) || plan.activity.is_busy(island)
    });
    plan.speech = keep;
    plan.said = said.into_iter().cloned().collect();
    plan
}

/// Joins cuts separated by nothing worth seeing. A joined cut takes the name of the word in it.
fn join_cuts(
    mut raw: Vec<(TimeRange, CutReason)>,
    matters: impl Fn(TimeRange) -> bool,
) -> Vec<(TimeRange, CutReason)> {
    raw.sort_by_key(|r| (r.0.start, r.0.end));
    let mut out: Vec<(TimeRange, CutReason)> = vec![];
    for (r, reason) in raw {
        if let Some((l, lr)) = out.last_mut() {
            let island = TimeRange::new(l.end, r.start);
            if island.is_empty() || (island.len() < MIN_ISLAND && !matters(island)) {
                l.end = l.end.max(r.end);
                *lr = stronger(*lr, reason);
                continue;
            }
        }
        out.push((r, reason));
    }
    out.retain(|(r, why)| r.len() >= least(*why));
    out
}
pub(super) fn least(why: CutReason) -> Us {
    if why == CutReason::Silence {
        MIN_CUT
    } else {
        MIN_WORD_CUT
    }
}
fn stronger(a: CutReason, b: CutReason) -> CutReason {
    let rank = |r| match r {
        CutReason::Retake => 2,
        CutReason::Filler => 1,
        _ => 0,
    };
    if rank(b) > rank(a) {
        b
    } else {
        a
    }
}

// ------------------------------------------------------------------------------------------- the levels

const FLOOR_DB: f32 = -90.0;

/// Level of the MICROPHONE alone (in the mix, the computer's own sound hides every pause): RMS over 20 ms every
/// 10 ms, after a 100 Hz high-pass that removes rumble and mains hum.
pub fn levels_from_pcm(samples: &[f32], rate: u32) -> LevelTrack {
    let hop = LevelTrack::HOP;
    if rate < 1000 {
        return LevelTrack {
            hop,
            ..Default::default()
        };
    }
    let (s, c) = (2.0 * std::f32::consts::PI * 100.0 / rate as f32).sin_cos();
    let alpha = s * std::f32::consts::FRAC_1_SQRT_2;
    let a0 = 1.0 + alpha;
    let (b0, b1, b2) = ((1.0 + c) / 2.0 / a0, -(1.0 + c) / a0, (1.0 + c) / 2.0 / a0);
    let (a1, a2) = (-2.0 * c / a0, (1.0 - alpha) / a0);
    let (mut x1, mut x2, mut y1, mut y2) = (0f32, 0f32, 0f32, 0f32);
    let mut filter = |x: f32| {
        let x = if x.is_finite() { x.clamp(-8.0, 8.0) } else { 0.0 };
        let y = b0 * x + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2;
        // Digital silence decays into denormals, which cost some twenty times more per sample.
        let y = if y.abs() < 1e-12 { 0.0 } else { y };
        (x2, x1, y2, y1) = (x1, x, y1, y);
        y * y
    };
    // Block edges come from the absolute index: 10 ms is not a whole number of samples at 22 050 Hz.
    let edge = |i: usize| ((i as u64 * rate as u64 / 100) as usize).min(samples.len());
    let blocks = (samples.len() as u64 * 100).div_ceil(rate as u64) as usize;
    let mut energy = Vec::with_capacity(blocks);
    for i in 0..blocks {
        let part = &samples[edge(i)..edge(i + 1)];
        energy.push((part.iter().map(|x| filter(*x)).sum::<f32>(), part.len()));
    }
    let db = (0..energy.len())
        .map(|i| {
            let (e, n) = energy[i];
            let (e2, n2) = energy.get(i + 1).copied().unwrap_or((0.0, 0));
            let p = (e + e2) / (n + n2).max(1) as f32;
            (10.0 * p.max(1e-12).log10()).max(FLOOR_DB)
        })
        .collect();
    LevelTrack {
        hop,
        db,
        voice: vec![],
    }
}

/// Not even the noise of a quiet room, which is some 10 dB above this; a muted microphone gives zeros, or the last
/// bit of 16 at -90. The click of a device that opens is not a sound.
fn is_silent(l: &LevelTrack) -> bool {
    const NOTHING_DB: f32 = -80.0;
    let sound = l.db.iter().filter(|d| **d > NOTHING_DB).count() as Us;
    (MS..=SEC).contains(&l.hop) && sound * l.hop < 500 * MS
}

/// Whether noise is all there is. The detector hears a voice here and there in any noise, and all the time in that
/// of a fan, but never 4 dB above the quiet moments; whoever says three sentences in an hour is far above them.
fn is_noise(l: &LevelTrack, voice: &[TimeRange], offset: Us) -> bool {
    let Some((quiet, _)) = low_and_high(l) else {
        return true;
    };
    let at = |t: Us| ((t - offset) / l.hop) as usize;
    let loud = voice
        .iter()
        .filter_map(|r| l.db.get(at(r.start)..at(r.end)))
        .flatten()
        .filter(|d| **d >= quiet + 6.0)
        .count() as Us;
    loud * l.hop < 300 * MS
}

/// Levels that the sound is seldom below, and seldom above.
fn low_and_high(l: &LevelTrack) -> Option<(f32, f32)> {
    let level = |d: &f32| {
        if d.is_finite() {
            d.max(FLOOR_DB)
        } else {
            FLOOR_DB
        }
    };
    // Digital zeros (muted or gated microphone) say nothing about the room.
    let mut live: Vec<f32> = l.db.iter().map(level).filter(|d| *d > FLOOR_DB + 1.0).collect();
    let mut percentile = |p: f32| {
        let i = (live.len().max(1) - 1) as f32 * p;
        (!live.is_empty()).then(|| *live.select_nth_unstable_by(i as usize, f32::total_cmp).1)
    };
    Some((percentile(0.10)?, percentile(0.95)?))
}

/// Stretches with voice, in take time. `None` when voice and room cannot be told apart.
fn voiced(l: &LevelTrack, offset: Us, whole: TimeRange) -> Option<Vec<TimeRange>> {
    if !(MS..=SEC).contains(&l.hop) || l.db.is_empty() {
        return None;
    }
    let (values, open, close): (&[f32], f32, f32) = if l.voice.len() == l.db.len() {
        (&l.voice, 0.5, 0.35)
    } else {
        let (noise, speech) = low_and_high(l)?;
        let distance = speech - noise;
        if distance < 12.0 {
            return None;
        }
        let open = noise + (0.35 * distance).max(4.0);
        (&l.db, open, open - (0.1 * distance).clamp(1.0, 4.0))
    };
    let at = |i: usize| offset + i as Us * l.hop;
    let (mut from, mut v) = (None, vec![]);
    for (i, d) in values.iter().enumerate() {
        match from {
            None if *d >= open => from = Some(i),
            // Written so that a NaN also closes.
            Some(a) if d.partial_cmp(&close).is_none_or(Ordering::is_lt) => {
                v.push(TimeRange::new(at(a), at(i)));
                from = None;
            }
            _ => {}
        }
    }
    if let Some(a) = from {
        v.push(TimeRange::new(at(a), at(values.len())));
    }
    // A stop consonant is up to 120 ms of silence inside a word; a blip under 60 ms is a tap on the desk.
    let mut v = merge_ranges(v, 150 * MS);
    v.retain(|r| r.len() >= 60 * MS);
    Some(v.iter().filter_map(|r| r.intersect(&whole)).collect())
}

/// When the computer was playing something. Its sound is recorded digitally, so silence is silence and a fixed
/// level is right here. The short silences inside what plays belong to it.
fn sounding(l: &LevelTrack, offset: Us, whole: TimeRange) -> Vec<TimeRange> {
    const AUDIBLE_DB: f32 = -60.0;
    const AROUND: Us = 200 * MS;
    const INSIDE: Us = SEC;
    if !(MS..=SEC).contains(&l.hop) {
        return vec![];
    }
    let mut v: Vec<TimeRange> = vec![];
    for (i, _) in l.db.iter().enumerate().filter(|(_, d)| **d >= AUDIBLE_DB) {
        let at = offset + i as Us * l.hop;
        match v.last_mut() {
            Some(r) if at - r.end <= INSIDE => r.end = at + l.hop,
            _ => v.push(TimeRange::new(at, at + l.hop)),
        }
    }
    v.iter()
        .filter_map(|r| TimeRange::new(r.start - AROUND, r.end + AROUND).intersect(&whole))
        .collect()
}

/// With no words to confirm it, energy is speech only if there is enough of it away from the keyboard and the
/// mouse button. Otherwise a silent demo would be cut to the rhythm of its typing.
fn only_voice(v: Vec<TimeRange>, t: &Telemetry, duration: Us) -> Vec<TimeRange> {
    let mut taps: Vec<TimeRange> = t
        .typing
        .iter()
        .chain(t.keys.iter().map(|k| &k.t))
        .map(|t| TimeRange::new(t - 80 * MS, t + 160 * MS))
        .collect();
    taps.extend(
        t.clicks
            .iter()
            .flat_map(|c| [c.t, c.up].map(|t| TimeRange::new(t - 40 * MS, t + 120 * MS))),
    );
    let taps = merge_ranges(taps, 0);
    let clear: Us = v
        .iter()
        .flat_map(|r| subtract(*r, &taps))
        .map(|r| r.len())
        .filter(|l| *l >= 300 * MS)
        .sum();
    if clear >= (duration / 10).clamp(300 * MS, 2 * SEC) {
        v
    } else {
        vec![]
    }
}

// -------------------------------------------------------------------------------------------- the words

#[derive(Debug, Clone)]
pub(super) struct Spoken {
    pub at: TimeRange,
    pub text: String,
    /// Lower case, letters and digits only.
    pub key: String,
    pub ends: bool,
    /// How sure the recogniser is of it, 0..1.
    pub sure: f32,
}

fn spoken_words(take: &Take, duration: Us) -> Vec<Spoken> {
    let Some(t) = &take.transcript else { return vec![] };
    let mut v: Vec<Spoken> = vec![];
    for w in &t.words {
        let (key, text) = (key_of(&w.text), w.text.trim());
        if key.is_empty() {
            // "20 %" is one word, and so is "50 €". Nothing else without a letter is one.
            let sign = text.starts_with(['%', '€', '$', '£']);
            let number = |t: &&mut Spoken| t.text.ends_with(|c: char| c.is_ascii_digit());
            if let Some(last) = v.last_mut().filter(number).filter(|_| sign) {
                last.text += text;
                last.ends |= ends_sentence(text);
            }
            continue;
        }
        let Some(at) = plausible(w, duration) else {
            continue;
        };
        v.push(Spoken {
            at,
            key,
            ends: ends_sentence(text),
            text: text.to_string(),
            sure: w.confidence,
        });
    }
    v.sort_by_key(|w| w.at.start);
    v
}
pub(super) fn key_of(word: &str) -> String {
    word.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}
/// Recognisers stretch a word over the pause that follows it: capped by a generous speaking rate.
fn plausible(w: &Word, duration: Us) -> Option<TimeRange> {
    let letters = w.text.chars().filter(|c| c.is_alphanumeric()).take(60).count() as Us;
    let start = w.start.clamp(0, duration);
    let end = w.end.clamp(0, duration).min(start + 350 * MS + 90 * MS * letters);
    (end > start).then(|| TimeRange::new(start, end))
}
pub(crate) fn ends_sentence(s: &str) -> bool {
    s.trim_end_matches(['"', '\'', ')', '”', '’', '»'])
        .ends_with(['.', '!', '?', '…', '。', '？', '！'])
}
fn is_pausing(s: &str) -> bool {
    ends_sentence(s) || s.ends_with([',', ';', ':'])
}

fn words_to_drop(words: &[Spoken], lang: &str, o: &AutoEditOptions) -> Vec<Option<CutReason>> {
    let mut drop = vec![None; words.len()];
    if o.remove_fillers {
        for (i, w) in words.iter().enumerate() {
            let before = i.checked_sub(1).map_or(Us::MAX, |j| w.at.start - words[j].at.end);
            let after = words.get(i + 1).map_or(Us::MAX, |n| n.at.start - w.at.end);
            // "So." alone is an answer, and an opening "So" is the speaker's style.
            let isolated = [before, after].iter().all(|g| *g >= 150 * MS && *g < Us::MAX);
            // Whoever speaks slowly pauses around every word, so the pauses alone prove nothing: the transcript
            // must also have set the word apart from the sentence.
            // And after a colon it is told: "el secreto es: bueno, bonito y barato".
            let set = |j: usize| is_pausing(&words[j].text) && !words[j].text.ends_with(':');
            let apart = w.text.ends_with(',') && i.checked_sub(1).is_some_and(set);
            let soft = isolated && apart && is_soft_filler(&w.key, lang);
            let hard = is_hesitation(&w.key, lang) && !w.text.ends_with('?') && w.at.len() >= MIN_WORD_CUT;
            if soft || hard {
                drop[i] = Some(CutReason::Filler);
            }
        }
    }
    if o.remove_retakes {
        mark_retakes(words, lang, &mut drop);
    }
    drop
}

/// Sounds that are never words of that language. Portuguese and German have a word spelled "um", Spanish says
/// "hum"... so each list was checked against the dictionary of its own language.
fn is_hesitation(key: &str, lang: &str) -> bool {
    // "uhhhm" -> "uhm"
    let mut c = String::with_capacity(key.len());
    for ch in key.chars() {
        if !c.ends_with(ch) {
            c.push(ch);
        }
    }
    let own: &[&str] = match lang {
        "en" => &["um", "er", "ah"],
        "pt" => &[
            "ahn", "ahm", "hum", "ã", "ãh", "ãhn", "ãhm", "hã", "eh", "ehn", "ehm",
        ],
        "es" => &["eh", "ehm", "em"],
        "fr" => &["euh", "heu"],
        "de" => &["äh", "ähm", "öh", "öhm"],
        "it" => &["ehm", "eh"],
        _ => &[],
    };
    ["uh", "uhm", "erm", "hm"].contains(&c.as_str())
        || own.contains(&c.as_str())
        // A held "ééé" is a hesitation; "é" is a verb.
        || (lang == "pt" && c == "é" && key.chars().count() >= 2)
}
/// Real words, fillers only when pauses and commas isolate them.
fn is_soft_filler(key: &str, lang: &str) -> bool {
    let list: &[&str] = match lang {
        "en" => &["like", "so", "well", "right", "okay", "basically"],
        "pt" => &["é", "tipo", "né", "então", "bom", "assim", "aí"],
        "es" => &["bueno", "pues", "este"],
        _ => &[],
    };
    list.contains(&key)
}
/// Doubling that means something, or that grammar allows.
fn is_emphatic(key: &str) -> bool {
    const T: &[&str] = &[
        "very", "really", "no", "yes", "bye", "ha", "had", "that", "muito", "não", "sim", "bem", "tchau",
        "já", "mais", "oi", "logo", "quase", "muy", "sí", "très", "oui", "non", "sehr", "ja", "nein",
    ];
    T.contains(&key)
}
/// Words that stand twice in a row in a correct sentence: "vous vous connectez", "die, die wir brauchen",
/// "ele para para pensar". A stutter on one of them stays, which costs less than breaking a sentence.
fn is_double(key: &str, lang: &str) -> bool {
    let list: &[&str] = match lang {
        "en" => &["is", "do", "her", "in", "on"],
        "pt" => &["para", "se"],
        "es" => &["para"],
        "fr" => &["nous", "vous"],
        "de" => &["die", "der", "das", "dem", "den", "sie"],
        _ => &[],
    };
    list.contains(&key)
}
/// What says no to the words after it.
fn denies(key: &str, lang: &str) -> bool {
    let list: &[&str] = match lang {
        "en" => &[
            "not", "never", "no", "dont", "doesnt", "didnt", "isnt", "arent", "wasnt", "werent", "cant",
            "wont", "shouldnt", "wouldnt", "couldnt",
        ],
        "pt" => &["não", "nunca", "nem", "jamais", "sem"],
        "es" => &["no", "nunca", "ni", "jamás", "sin"],
        "fr" => &["pas", "jamais", "sans"],
        "de" => &["nicht", "nie", "kein", "keine", "keinen", "ohne"],
        "it" => &["non", "mai", "senza"],
        _ => &[],
    };
    list.contains(&key)
}
/// Part of a number, a code or a spelled name, where repeating is the content. The articles spelled like "one"
/// are in it: losing the cut of a stutter is nothing next to teaching a wrong number.
fn is_dictated(key: &str, lang: &str) -> bool {
    let list = match lang {
        "en" => {
            "zero oh one two three four five six seven eight nine ten eleven twelve teen twenty thirty forty \
             fifty sixty seventy eighty ninety hundred thousand point dot dash slash double"
        }
        "pt" => {
            "zero um uma dois duas três quatro cinco seis meia sete oito nove dez onze doze treze torze quinze \
             vinte trinta quarenta cinquenta sessenta setenta oitenta noventa cem cento centos mil ponto \
             vírgula traço barra dáblio"
        }
        "es" => {
            "cero un uno una dos tres cuatro cinco seis siete ocho nueve diez once doce trece catorce quince \
             veinte veinti treinta cuarenta cincuenta sesenta setenta ochenta noventa cien ciento cientos mil \
             punto coma guion guión barra"
        }
        "fr" => {
            "zéro un une deux trois quatre cinq six sept huit neuf dix onze douze treize quatorze quinze seize \
             vingt trente quarante cinquante soixante cent mille point virgule tiret slash"
        }
        "de" => {
            "null ein eins eine zwei zwo drei vier fünf sechs sieben acht neun zehn elf zwölf zwanzig dreißig \
             vierzig fünfzig sechzig siebzig achtzig neunzig hundert tausend punkt komma strich"
        }
        "it" => {
            "zero un uno una due tre quattro cinque sei sette otto nove dieci undici dodici tredici quattordici \
             quindici sedici venti trenta quaranta cinquanta sessanta settanta ottanta novanta cento mille \
             punto virgola trattino barra"
        }
        _ => "",
    };
    let mut c = key.chars();
    let letter = matches!((c.next(), c.next()), (Some(l), None) if !"aeioyéàó".contains(l));
    letter
        || key.chars().any(char::is_numeric)
        || list.split(' ').any(|n| {
            // "ventidue", "sixteen", "zweiundzwanzig"
            key == n || n.chars().count() > 3 && (key.starts_with(n) || key.ends_with(n))
        })
}

/// The same words said again: the first attempt goes.
///
/// Only what is certainly a restart: the attempt is repeated in full (at once when it is short, after a pause
/// when it is a whole sentence), or stopped in the middle of a word. Two sentences that merely begin alike
/// ("Quero aprender. Quero crescer.") are rhetoric and stay.
fn mark_retakes(words: &[Spoken], lang: &str, drop: &mut [Option<CutReason>]) {
    const LONGEST: usize = 25;
    let listed = ["en", "pt", "es", "fr", "de", "it"].contains(&lang);
    let live: Vec<usize> = (0..words.len()).filter(|i| drop[*i].is_none()).collect();
    let word = |k: usize| &words[live[k]];
    let mut k = 0;
    while k < live.len() {
        let restart = |n: usize| -> bool {
            if k + 2 * n > live.len() {
                return false;
            }
            // "Não é um plano ruim, é um plano ruim pra você" would say the opposite.
            if n >= 3 && k > 0 && denies(&word(k - 1).key, lang) {
                return false;
            }
            let (last, next) = (word(k + n - 1), word(k + n));
            let gap = next.at.start - last.at.end;
            let same = (0..n)
                .take_while(|j| word(k + j).key == word(k + n + j).key)
                .count();
            if same == n {
                let dictated = (0..n).filter(|j| is_dictated(&word(k + j).key, lang)).count();
                // A long sentence may have a number in it; something short, or mostly digits, is one. In a
                // language without lists here there is no telling what something short is.
                return (n > 3 && dictated * 2 < n || dictated == 0 && listed)
                    && match n {
                        1 => {
                            gap < 1500 * MS
                                && !is_pausing(&last.text)
                                && !is_emphatic(&last.key)
                                && !is_double(&last.key, lang)
                        }
                        2 => gap < 1500 * MS && !is_pausing(&last.text),
                        // "aqui eu digito, aqui eu digito o nome" goes on; "eu te amo, eu te amo, viu" does not.
                        3 => {
                            let goes_on = k + 6 < live.len() && !is_pausing(&word(k + 5).text);
                            let broken = is_pausing(&last.text) && !(goes_on && !ends_sentence(&last.text));
                            gap < 1500 * MS && !broken
                        }
                        _ => gap < 8 * SEC,
                    };
            }
            // "vamos exportar o ví- vamos exportar o vídeo"
            let whole = &word(k + 2 * n - 1).key;
            n >= 3
                && same == n - 1
                && gap < 8 * SEC
                && !ends_sentence(&last.text)
                && whole.len() > last.key.len()
                && whole.starts_with(&last.key)
        };
        match (1..=LONGEST).rev().find(|n| restart(*n)) {
            Some(n) => {
                for j in 0..n {
                    drop[live[k + j]] = Some(CutReason::Retake);
                }
                k += n;
            }
            None => k += 1,
        }
    }
}

// ------------------------------------------------------------------------------------------- the hand

/// A copy without what cannot be true: out of the take, out of order, not a number.
pub(super) fn clean(t: &Telemetry, duration: Us) -> Telemetry {
    let ok = |t: Us| (0..=duration).contains(&t);
    let pos = |x: f32, y: f32| x.is_finite() && y.is_finite();
    let times = |v: &[Us]| {
        let mut v: Vec<Us> = v.iter().copied().filter(|t| ok(*t)).collect();
        v.sort_unstable();
        v
    };
    let mut c = Telemetry {
        cursor: t
            .cursor
            .iter()
            .copied()
            .filter(|s| ok(s.t) && pos(s.x, s.y))
            .collect(),
        clicks: t
            .clicks
            .iter()
            .copied()
            .filter(|c| ok(c.t) && pos(c.x, c.y))
            // A release that was never recorded must not turn a click into an endless drag.
            .map(|c| Click {
                up: c.up.clamp(c.t, duration.min(c.t + 30 * SEC)),
                ..c
            })
            .collect(),
        scrolls: t.scrolls.iter().copied().filter(|s| ok(s.t)).collect(),
        keys: t.keys.iter().filter(|k| ok(k.t)).cloned().collect(),
        shapes: vec![],
        marks: times(&t.marks),
        typing: times(&t.typing),
        scale: t.scale,
        ink: t
            .ink
            .iter()
            .filter(|s| !s.points.is_empty() && s.points.iter().all(|p| ok(p.t) && pos(p.x, p.y)))
            .cloned()
            .collect(),
        boards: t.boards.clone(),
        fullscreen: t.fullscreen.clone(),
    };
    c.cursor.sort_by_key(|s| s.t);
    c.clicks.sort_by_key(|c| c.t);
    c.scrolls.sort_by_key(|s| s.t);
    c.keys.sort_by_key(|k| k.t);
    c
}

fn click_windows(t: &Telemetry, duration: Us, before: Us, after: Us) -> Vec<TimeRange> {
    merge_ranges(
        t.clicks
            .iter()
            .filter(|c| c.t < duration - STOP_CLICK)
            .map(|c| TimeRange::new(c.t - before, c.up + after))
            .collect(),
        0,
    )
}

/// When something was being done on the screen, as far as the hand tells.
pub(super) struct Activity {
    /// There is telemetry: no activity means nothing was done, and not that nobody was looking.
    pub known: bool,
    /// Typing, scrolling, shortcuts, dragging.
    work: Vec<TimeRange>,
    clicks: Vec<TimeRange>,
    /// The pointer travelling with nothing else happening.
    moves: Vec<TimeRange>,
    /// Both, and the clicks.
    pub any: Vec<TimeRange>,
    /// The same without `drifts`: the mouse that is nudged for a moment, and goes nowhere.
    pub done: Vec<TimeRange>,
    pub drifts: Vec<TimeRange>,
}
impl Activity {
    /// The hand that rests on the mouse trembles; a shorter path than this is not a movement.
    const TRAVEL: f32 = 0.03;
    const DRIFT: f32 = 0.12;
    const DRIFT_TIME: Us = 1200 * MS;

    fn of(t: &Telemetry, duration: Us) -> Self {
        let mut work: Vec<TimeRange> = vec![];
        work.extend(
            t.typing
                .iter()
                .map(|t| TimeRange::new(t - 300 * MS, t + 600 * MS)),
        );
        work.extend(
            t.keys
                .iter()
                .map(|k| TimeRange::new(k.t - 300 * MS, k.t + 900 * MS)),
        );
        work.extend(
            t.scrolls
                .iter()
                .map(|s| TimeRange::new(s.t - 200 * MS, s.t + 600 * MS)),
        );
        work.extend(
            t.clicks
                .iter()
                .filter(|c| c.up - c.t > 400 * MS)
                .map(|c| TimeRange::new(c.t, c.up)),
        );
        // A drawing being made is the content itself, and what it says takes a moment to be read.
        work.extend(
            t.ink
                .iter()
                .map(|s| TimeRange::new(s.start() - 300 * MS, s.end() + 1200 * MS)),
        );
        let travels = movements(&t.cursor);
        let moves: Vec<TimeRange> = travels.iter().map(|m| m.0).collect();
        let (mut done, mut drifts) = (work.clone(), vec![]);
        for (r, path) in travels {
            let drift = r.len() < Self::DRIFT_TIME && path < Self::DRIFT;
            if drift { &mut drifts } else { &mut done }.push(r);
        }
        let clicks = click_windows(t, duration, CLICK_BEFORE, CLICK_AFTER);
        done.extend(&clicks);
        let any = [&done[..], &drifts].concat();
        Self {
            known: t.cursor.len() > 1 || !any.is_empty(),
            work: merge_ranges(work, 700 * MS),
            clicks,
            moves,
            any: merge_ranges(any, 0),
            done: merge_ranges(done, 0),
            drifts,
        }
    }
    /// Splits a silent stretch into what must be seen and what may go. The pointer wandering for a second while
    /// the person thinks is not worth keeping; if it wanders for long, something is being shown.
    fn split(&self, idle: TimeRange) -> (Vec<TimeRange>, Vec<TimeRange>) {
        let mut busy: Vec<TimeRange> = overlapping(&self.work, idle)
            .iter()
            .filter_map(|r| r.intersect(&idle))
            .collect();
        busy.extend(
            overlapping(&self.moves, idle)
                .iter()
                .filter_map(|r| r.intersect(&idle))
                .filter(|r| r.len() >= MIN_SPEED_SPAN),
        );
        let busy = merge_ranges(busy, 0);
        let still = subtract(idle, &busy);
        (busy, still)
    }
    pub fn is_busy(&self, r: TimeRange) -> bool {
        overlaps_any(&self.work, r)
    }
    /// The pointer does something there, and does not only go somewhere.
    pub fn is_used(&self, r: TimeRange) -> bool {
        self.is_busy(r) || overlaps_any(&self.clicks, r)
    }
}

/// With the length of each path, in screens.
fn movements(cursor: &[CursorSample]) -> Vec<(TimeRange, f32)> {
    let mut v: Vec<(TimeRange, f32)> = vec![];
    for w in cursor.windows(2) {
        let d = Vec2::new(w[0].x, w[0].y).dist(Vec2::new(w[1].x, w[1].y));
        if d < 0.001 {
            continue;
        }
        // Some recorders write a sample only when the pointer moves: the wait before it is not movement.
        let r = TimeRange::new(w[0].t.max(w[1].t - 200 * MS), w[1].t + 1);
        match v.last_mut() {
            Some((l, path)) if r.start - l.end <= 700 * MS => {
                l.end = r.end;
                *path += d;
            }
            _ => v.push((r, d)),
        }
    }
    v.retain(|(_, path)| *path >= Activity::TRAVEL);
    v
}

/// A demo without voice: silence is its normal state, so nothing is cut and only the waiting goes faster.
fn idle_stretches(a: &Activity, playing: &[TimeRange], whole: TimeRange) -> Vec<TimeRange> {
    if !a.known {
        return vec![];
    }
    let mut busy = a.any.clone();
    busy.extend(playing);
    subtract(whole, &merge_ranges(busy, 0))
        .into_iter()
        .map(|r| TimeRange::new(r.start + IDLE_MARGIN, r.end - IDLE_MARGIN))
        .filter(|r| r.len() >= MIN_SPEED_SPAN)
        .collect()
}

// ------------------------------------------------------------------ sorted, disjoint lists of ranges

/// The ones that touch `r`.
pub(super) fn overlapping(v: &[TimeRange], r: TimeRange) -> &[TimeRange] {
    let a = v.partition_point(|x| x.end <= r.start);
    let b = v.partition_point(|x| x.start < r.end);
    &v[a.min(b)..b]
}
pub(super) fn overlaps_any(v: &[TimeRange], r: TimeRange) -> bool {
    !overlapping(v, r).is_empty()
}
pub(super) fn covered(v: &[TimeRange], r: TimeRange) -> Us {
    overlapping(v, r)
        .iter()
        .filter_map(|x| x.intersect(&r))
        .map(|x| x.len())
        .sum()
}
/// `time::subtract_ranges` for a list already in order: an hour of speech has thousands of ranges and sorting
/// them for each one would be quadratic.
pub(super) fn subtract(r: TimeRange, holes: &[TimeRange]) -> Vec<TimeRange> {
    let (mut at, mut out) = (r.start, vec![]);
    for h in overlapping(holes, r) {
        if h.start > at {
            out.push(TimeRange::new(at, h.start));
        }
        at = at.max(h.end);
    }
    if at < r.end {
        out.push(TimeRange::new(at, r.end));
    }
    out
}
fn near(sorted: &[Us], t: Us, within: Us) -> bool {
    let i = sorted.partition_point(|x| *x < t - within);
    sorted.get(i).is_some_and(|x| *x <= t + within)
}

pub(super) fn usable_speed(speed: f64) -> Option<f64> {
    (speed.is_finite() && speed > 1.01).then(|| speed.min(Clip::MAX_SPEED))
}
