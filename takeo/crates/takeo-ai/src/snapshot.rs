//! What a model sees of a project: sentences, clicks and automatic cuts with short ids that live as long as the
//! request. Never the document, file names, internal ids or keys.

use crate::json::{clean, token};
use crate::json::{r1, tokens};
use serde_json::{json, Value};
use std::collections::HashMap;
use takeo_core::model::{
    Anchor, CameraLayout, CameraSpan, Clip, ClipSource, Cut, CutReason, Origin, Project, Word,
};
use takeo_core::telemetry::{Click, Telemetry};
use takeo_core::time::{TimeRange, Us, MS, SEC};
use takeo_core::timeline::TimelineMap;

#[derive(Debug, Clone)]
pub(crate) struct Sentence {
    pub id: String,
    pub clip: String,
    pub take: String,
    /// Take time.
    pub at: TimeRange,
    /// Indexes in the take's transcript.
    pub words: Vec<usize>,
}
pub(crate) struct Snapshot<'a> {
    pub project: &'a Project,
    pub map: TimelineMap,
    pub sentences: Vec<Sentence>,
    /// (id, clip, take, click)
    pub clicks: Vec<(String, String, String, Click)>,
    /// (id, clip, cut)
    pub cuts: Vec<(String, String, Cut)>,
    /// (id, moment at which the camera fills the picture). Where the face is stays on this computer.
    pub cameras: Vec<(String, CameraSpan)>,
}

pub(crate) fn words_of<'a>(p: &'a Project, take: &str) -> &'a [Word] {
    p.take(take)
        .and_then(|t| t.transcript.as_ref())
        .map_or(&[], |t| &t.words)
}
fn mid(w: &Word) -> Us {
    w.start + (w.end - w.start) / 2
}

/// Groups the words of a clip that are still in the video into sentences.
fn sentences_of(p: &Project, clip: &Clip) -> Vec<(TimeRange, Vec<usize>)> {
    const PAUSE: Us = 900 * MS;
    const MAX_WORDS: usize = 40;
    let Some(take) = clip.take_id() else { return vec![] };
    let words = words_of(p, take);
    let kept: Vec<usize> = words
        .iter()
        .enumerate()
        .filter(|(_, w)| {
            let m = mid(w);
            !w.text.trim().is_empty()
                && clip.range.contains(m)
                && !clip.cuts.iter().any(|c| !c.dismissed && c.range.contains(m))
        })
        .map(|(i, _)| i)
        .collect();
    let mut out = vec![];
    let mut current: Vec<usize> = vec![];
    for (k, i) in kept.iter().enumerate() {
        current.push(*i);
        let w = &words[*i];
        let next = kept.get(k + 1).map(|n| words[*n].start);
        let ends = w.ends_segment
            || w.text.trim_end().ends_with(['.', '!', '?', '…'])
            || next.is_none_or(|n| n - w.end > PAUSE)
            || current.len() >= MAX_WORDS;
        if ends {
            let start = words[current[0]].start;
            out.push((
                TimeRange::new(start, w.end.max(start + 1)),
                std::mem::take(&mut current),
            ));
        }
    }
    out
}

impl<'a> Snapshot<'a> {
    pub fn new(project: &'a Project, telemetry: &HashMap<String, Telemetry>) -> Self {
        let (mut sentences, mut clicks, mut cuts) = (vec![], vec![], vec![]);
        for clip in &project.clips {
            let Some(take) = clip.take_id() else { continue };
            for (at, words) in sentences_of(project, clip) {
                sentences.push(Sentence {
                    id: format!("s{}", sentences.len() + 1),
                    clip: clip.id.clone(),
                    take: take.into(),
                    at,
                    words,
                });
            }
            for c in telemetry.get(take).map_or(&[][..], |t| &t.clicks) {
                let gone = clip.cuts.iter().any(|k| !k.dismissed && k.range.contains(c.t));
                if clip.range.contains(c.t) && !gone && c.x.is_finite() && c.y.is_finite() {
                    clicks.push((
                        format!("c{}", clicks.len() + 1),
                        clip.id.clone(),
                        take.to_string(),
                        *c,
                    ));
                }
            }
            // Pauses and hesitations are not worth a second opinion; a sentence taken for a repetition is.
            for c in clip.cuts.iter().filter(|c| {
                !c.dismissed
                    && c.range.overlaps(&clip.range)
                    && match c.reason {
                        CutReason::Retake | CutReason::Ai => true,
                        CutReason::Filler => c.range.len() > SEC,
                        CutReason::Silence | CutReason::Manual => false,
                    }
            }) {
                cuts.push((format!("k{}", cuts.len() + 1), clip.id.clone(), c.clone()));
            }
        }
        let full =
            |s: &&CameraSpan| s.layout == CameraLayout::Full && matches!(s.span.anchor, Anchor::Take { .. });
        let cameras = project.camera_spans.iter().filter(full);
        Self {
            project,
            map: TimelineMap::new(project),
            sentences,
            clicks,
            cuts,
            cameras: cameras
                .enumerate()
                .map(|(i, s)| (format!("f{}", i + 1), s.clone()))
                .collect(),
        }
    }

    pub fn text(&self, s: &Sentence) -> String {
        let words = words_of(self.project, &s.take);
        s.words
            .iter()
            .filter_map(|i| words.get(*i))
            .map(|w| w.text.trim())
            .collect::<Vec<_>>()
            .join(" ")
    }
    /// Language of the first transcript that says it.
    pub fn lang(&self) -> &str {
        self.project
            .takes
            .iter()
            .filter_map(|t| t.transcript.as_ref())
            .map(|t| t.lang.as_str())
            .find(|l| !l.is_empty())
            .unwrap_or("")
    }
    /// `t1`, `t2`... instead of the internal id.
    pub fn take_name(&self, id: &str) -> String {
        let i = self.project.takes.iter().position(|t| t.id == id).unwrap_or(0);
        format!("t{}", i + 1)
    }
    pub fn take_id(&self, name: &str) -> Option<&str> {
        let n: usize = name.trim().strip_prefix(['t', 'T'])?.parse().ok()?;
        self.project.takes.get(n.checked_sub(1)?).map(|t| t.id.as_str())
    }
    pub fn sentence(&self, id: &str) -> Result<(usize, &Sentence), String> {
        let id = id.trim().to_lowercase();
        self.sentences
            .iter()
            .enumerate()
            .find(|(_, s)| s.id == id)
            .ok_or_else(|| {
                format!(
                    "unknown sentence {id:?}; valid ids are s1 to s{}",
                    self.sentences.len()
                )
            })
    }

    /// The project as JSON, in take seconds. JSON, so that what was said cannot pose as structure.
    pub fn for_director(&self, zooms: bool, cuts: bool) -> Value {
        let p = self.project;
        let mut v = json!({
            "language": self.lang(),
            "finished_video_s": r1(self.map.duration),
            "opening_card": match p.clips.first().map(|c| &c.source) {
                Some(ClipSource::Card { card }) => json!({"title": clean(&card.title, 100), "subtitle": clean(&card.subtitle, 100)}),
                _ => Value::Null,
            },
            "transcript": self.sentences.iter().map(|s| json!({
                "id": s.id, "take": self.take_name(&s.take), "start": r1(s.at.start), "end": r1(s.at.end), "text": self.text(s),
            })).collect::<Vec<_>>(),
        });
        let r2 = |x: f32| (x as f64 * 100.0).round() / 100.0;
        if !self.clicks.is_empty() {
            v["clicks"] = self
                .clicks
                .iter()
                .map(|(id, _, take, c)| {
                    json!({"id": id, "take": self.take_name(take), "t": r1(c.t), "x": r2(c.x), "y": r2(c.y)})
                })
                .collect();
        }
        if zooms {
            v["existing_zooms"] = p
                .zooms
                .iter()
                .filter(|z| z.origin != Origin::Ai)
                .filter_map(|z| match &z.span.anchor {
                    Anchor::Take { take } | Anchor::TakePoint { take } => Some(json!({
                        "take": self.take_name(take), "start": r1(z.span.start), "end": r1(z.span.end),
                    })),
                    Anchor::Timeline => None,
                })
                .collect();
        }
        if !self.cameras.is_empty() {
            v["full_camera"] = self
                .cameras
                .iter()
                .filter_map(|(id, s)| match &s.span.anchor {
                    Anchor::Take { take } => Some(json!({
                        "id": id, "take": self.take_name(take), "start": r1(s.span.start), "end": r1(s.span.end),
                        "by_author": s.origin == Origin::Manual,
                    })),
                    _ => None,
                })
                .collect();
        }
        if cuts {
            v["existing_cuts"] = self
                .cuts
                .iter()
                .map(|(id, clip, c)| {
                    let take = p
                        .clips
                        .iter()
                        .find(|k| k.id == *clip)
                        .and_then(Clip::take_id)
                        .unwrap_or("");
                    let said: Vec<&str> = words_of(p, take)
                        .iter()
                        .filter(|w| c.range.contains(mid(w)))
                        .map(|w| w.text.trim())
                        .collect();
                    json!({
                        "id": id, "take": self.take_name(take), "start": r1(c.range.start), "end": r1(c.range.end),
                        "why": match c.reason {
                            CutReason::Retake => "looked like a repeated sentence",
                            CutReason::Filler => "hesitation",
                            _ => "cut by a previous review",
                        },
                        "text": clean(&said.join(" "), 400),
                    })
                })
                .collect();
        }
        v
    }

    /// Finds exact words between two sentences, as (clip, take, take time), one entry per occurrence. The search
    /// runs over the whole stretch of a clip, so a quote may cross the end of a sentence.
    pub fn find_quote(&self, from: usize, to: usize, quote: &str) -> Vec<(String, String, TimeRange)> {
        let want = tokens(quote);
        let mut hits = vec![];
        let Some(list) = self
            .sentences
            .get(from..=to.min(self.sentences.len().saturating_sub(1)))
        else {
            return hits;
        };
        if want.is_empty() {
            return hits;
        }
        for group in list.chunk_by(|a, b| a.clip == b.clip) {
            let words = words_of(self.project, &group[0].take);
            let said: Vec<(String, &Word)> = group
                .iter()
                .flat_map(|s| &s.words)
                .filter_map(|i| words.get(*i))
                .map(|w| (token(&w.text), w))
                .filter(|w| !w.0.is_empty())
                .collect();
            for w in said.windows(want.len()) {
                if w.iter().map(|x| &x.0).eq(want.iter()) {
                    hits.push((
                        group[0].clip.clone(),
                        group[0].take.clone(),
                        TimeRange::new(w[0].1.start, w[w.len() - 1].1.end),
                    ));
                }
            }
        }
        hits
    }
}

/// Extends a cut of speech into the pauses around it, leaving a little air (at most half the pause) next to each
/// neighbour, so that the joint does not clip a consonant.
pub(crate) fn breathe(r: TimeRange, words: &[Word]) -> TimeRange {
    const AIR: Us = 70 * MS;
    let prev = words.iter().filter(|w| w.end <= r.start).map(|w| w.end).max();
    let next = words.iter().filter(|w| w.start >= r.end).map(|w| w.start).min();
    TimeRange::new(
        prev.map_or(r.start, |p| p + AIR.min((r.start - p) / 2)),
        next.map_or(r.end, |n| n - AIR.min((n - r.end) / 2)),
    )
}

/// Replaces `at` (indexes) by the words of `right`. The same number of words keeps every time; otherwise the
/// stretch is divided by length. A word that is changed is not doubted any more; with the same number of words,
/// one that stays as it was keeps its doubt.
pub(crate) fn replace_words(words: &mut Vec<Word>, at: std::ops::Range<usize>, right: &str) {
    let Some(old) = words.get(at.clone()).filter(|o| !o.is_empty()) else {
        return;
    };
    let punctuation = |c: char| ",.!?;:…".contains(c);
    let last = old[old.len() - 1].text.trim_end();
    let tail = last[last.trim_end_matches(punctuation).len()..].to_string();
    let mut new: Vec<String> = right
        .trim()
        .trim_end_matches(punctuation)
        .split_whitespace()
        .map(str::to_string)
        .collect();
    let Some(l) = new.last_mut() else { return };
    l.push_str(&tail);
    let out: Vec<Word> = if new.len() == old.len() {
        old.iter()
            .zip(&new)
            .map(|(w, t)| Word {
                text: t.clone(),
                confidence: if *t == w.text { w.confidence } else { 1.0 },
                ..w.clone()
            })
            .collect()
    } else {
        let (start, end) = (old[0].start, old[old.len() - 1].end);
        let total: usize = new.iter().map(|w| w.chars().count()).sum::<usize>().max(1);
        let mut done = 0;
        new.iter()
            .enumerate()
            .map(|(i, t)| {
                let a = start + (end - start) * done as Us / total as Us;
                done += t.chars().count();
                let b = start + (end - start) * done as Us / total as Us;
                Word {
                    text: t.clone(),
                    start: a,
                    end: b,
                    confidence: 1.0,
                    ends_segment: i + 1 == new.len() && old[old.len() - 1].ends_segment,
                }
            })
            .collect()
    };
    words.splice(at, out);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_that_was_corrected_is_not_doubted() {
        let words = |all: &[(&str, f32)]| -> Vec<Word> {
            let word = |(i, (text, confidence)): (usize, &(&str, f32))| Word {
                confidence: *confidence,
                ..Word::new(text, i as Us * SEC, (i as Us + 1) * SEC)
            };
            all.iter().enumerate().map(word).collect()
        };
        let told =
            |w: &[Word]| -> Vec<(String, f32)> { w.iter().map(|w| (w.text.clone(), w.confidence)).collect() };
        let all =
            |v: &[(&str, f32)]| -> Vec<(String, f32)> { v.iter().map(|x| (x.0.to_string(), x.1)).collect() };
        let mut v = words(&[("medir", 0.9), ("a", 0.4), ("pessa,", 0.1), ("e", 0.8)]);
        replace_words(&mut v, 1..3, "a peça");
        assert_eq!(
            told(&v),
            all(&[("medir", 0.9), ("a", 0.4), ("peça,", 1.0), ("e", 0.8)])
        );
        let mut v = words(&[("abrir", 0.9), ("acacha,", 0.1)]);
        replace_words(&mut v, 1..2, "a caixa");
        assert_eq!(told(&v), all(&[("abrir", 0.9), ("a", 1.0), ("caixa,", 1.0)]));
    }
}
