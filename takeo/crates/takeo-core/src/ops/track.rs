//! Edits of the main track. Each one builds the new list of clips from the old one, so a refused edit has
//! changed nothing.

use super::clean::{MAX_CARD, MAX_CLIPS, MAX_CUTS, MIN_CARD};
use super::OpError;
use crate::model::*;
use crate::time::{merge_ranges, subtract_ranges, TimeRange, Us, MS};
use crate::timeline::{TimelineMap, SLIVER};

type Clips = Result<Vec<Clip>, OpError>;

/// A pause up to this long around a removed word goes away with it: it is the breath of that word. In a longer
/// one something may be happening on screen.
const BREATH: Us = 700 * MS;
/// Taken from a long pause on each side of a removed word: the air drawn before it and its tail.
const BREATH_BEFORE: Us = 250 * MS;
const BREATH_AFTER: Us = 150 * MS;
/// Left next to the words that stay, so that their first and last sounds are not clipped.
const AIR: Us = 70 * MS;

fn invalid<T>(what: &str) -> Result<T, OpError> {
    Err(OpError::Invalid(what.into()))
}
pub(super) fn index_of(p: &Project, id: &str) -> Result<usize, OpError> {
    p.clips
        .iter()
        .position(|c| c.id == id)
        .ok_or_else(|| OpError::NotFound(format!("clipe {}", super::clean_line(id, 64))))
}
fn check_size(clips: Vec<Clip>) -> Clips {
    if clips.len() > MAX_CLIPS {
        return invalid(&format!("clipes demais (o limite é {MAX_CLIPS})"));
    }
    if clips
        .iter()
        .any(|c| c.cuts.len() > MAX_CUTS || c.speeds.len() > MAX_CUTS)
    {
        return invalid(&format!("cortes demais em um clipe (o limite é {MAX_CUTS})"));
    }
    Ok(clips)
}
/// Cutting everything is always a mistake; emptying the track on purpose is done by deleting clips.
fn check_visible(clips: Vec<Clip>) -> Clips {
    if TimelineMap::from_clips(&clips).duration == 0 {
        return invalid("o corte apagaria o vídeo inteiro");
    }
    check_size(clips)
}

/// What a timeline range covers of one clip.
struct Covered {
    clip: usize,
    /// From the first to the last source instant, with whatever is already cut in between.
    src: TimeRange,
}
fn covered(map: &TimelineMap, start: Us, end: Us) -> Result<Vec<Covered>, OpError> {
    if end <= start {
        return invalid("intervalo vazio");
    }
    let r = TimeRange::new(start.max(0), end.min(map.duration));
    if r.is_empty() {
        return invalid("intervalo fora do vídeo");
    }
    let mut v: Vec<Covered> = vec![];
    for s in &map.segments {
        let Some(o) = s.out.intersect(&r) else { continue };
        // The ends of a segment are taken as they are: going through the speed could miss them by a microsecond.
        let src = |t: Us| s.src.start + ((t - s.out.start) as f64 * s.speed).round() as Us;
        let a = if o.start == s.out.start {
            s.src.start
        } else {
            src(o.start)
        };
        let b = if o.end == s.out.end { s.src.end } else { src(o.end) };
        match v.last_mut() {
            Some(l) if l.clip == s.clip => l.src.end = b,
            _ => v.push(Covered {
                clip: s.clip,
                src: TimeRange::new(a, b),
            }),
        }
    }
    Ok(v)
}

/// Adds cuts, joining them with the ones of the same reason they touch.
fn add_cuts(c: &mut Clip, new: impl IntoIterator<Item = TimeRange>, reason: CutReason) {
    let (mut same, mut rest): (Vec<Cut>, Vec<Cut>) = std::mem::take(&mut c.cuts)
        .into_iter()
        .partition(|k| k.reason == reason && !k.dismissed);
    same.extend(
        new.into_iter()
            .filter_map(|r| r.intersect(&c.range))
            .map(|r| Cut::new(r.start, r.end, reason)),
    );
    same.sort_by_key(|k| (k.range.start, k.range.end));
    for k in same {
        match rest.last_mut() {
            Some(l) if l.reason == reason && !l.dismissed && k.range.start <= l.range.end => {
                l.range.end = l.range.end.max(k.range.end)
            }
            _ => rest.push(k),
        }
    }
    rest.sort_by_key(|k| (k.range.start, k.range.end));
    c.cuts = rest;
}

/// Gives `r` the speed, overwriting the ones inside. Normal speed is only written down where it overrules the
/// automatic edit, which would otherwise speed the stretch up again next time.
fn put_speed(c: &mut Clip, r: TimeRange, speed: f64, by: Origin) {
    if r.is_empty() {
        return;
    }
    let overrules = c
        .speeds
        .iter()
        .any(|s| s.origin != Origin::Manual && s.range.overlaps(&r));
    let mut v: Vec<SpeedSpan> = c
        .speeds
        .iter()
        .flat_map(|s| {
            subtract_ranges(s.range, &[r])
                .into_iter()
                .map(|range| SpeedSpan { range, ..*s })
        })
        .collect();
    if speed != 1.0 || overrules {
        v.push(SpeedSpan {
            range: r,
            speed,
            origin: by,
        });
    }
    v.sort_by_key(|s| s.range.start);
    v.dedup_by(|b, a| {
        let joins = a.range.end == b.range.start && a.speed == b.speed && a.origin == b.origin;
        if joins {
            a.range.end = b.range.end;
        }
        joins
    });
    c.speeds = v;
}

/// Changes the range of a take clip. What comes in by the edge follows the speed that reached the old edge, so
/// pulling the handle of a sped-up clip gives more of the same.
fn set_range(c: &mut Clip, r: TimeRange) {
    let old = std::mem::replace(&mut c.range, r);
    if r.end > old.end {
        let next = c.speeds.iter().map(|s| s.range.start).filter(|s| *s >= old.end);
        let end = next.min().unwrap_or(r.end).min(r.end);
        if let Some(s) = c.speeds.iter_mut().find(|s| s.range.end == old.end) {
            s.range.end = end;
        }
    }
    if r.start < old.start {
        let prev = c.speeds.iter().map(|s| s.range.end).filter(|e| *e <= old.start);
        let start = prev.max().unwrap_or(r.start).max(r.start);
        if let Some(s) = c.speeds.iter_mut().find(|s| s.range.start == old.start) {
            s.range.start = start;
        }
    }
}

pub(super) fn split(p: &Project, at: Us) -> Clips {
    let map = TimelineMap::new(p);
    if at <= 0 || at >= map.duration {
        return invalid("não há o que dividir fora do vídeo");
    }
    let Some(seg) = map.at(at) else {
        return invalid("não há o que dividir aqui");
    };
    let i = seg.clip;
    let clip = &p.clips[i];
    if clip.take_id().is_none() {
        return invalid("um cartão não pode ser dividido");
    }
    let pieces = merge_ranges(
        map.segments
            .iter()
            .filter(|s| s.clip == i)
            .map(|s| s.src)
            .collect(),
        0,
    );
    let mut s = seg.to_source(at);
    // A remainder too short to be shown would be lost, moving everything after it: split at the cut instead.
    if let Some(piece) = pieces.iter().find(|r| r.contains(s)) {
        if s - piece.start < SLIVER {
            s = piece.start;
        } else if piece.end - s < SLIVER {
            s = piece.end;
        }
    }
    if pieces.first().is_none_or(|r| s <= r.start) || pieces.last().is_none_or(|r| s >= r.end) {
        return invalid("já existe uma divisão aqui");
    }
    let (mut left, mut right) = (clip.clone(), clip.clone());
    right.id = new_id("clip");
    right.transition = None;
    left.range.end = s;
    right.range.start = s;
    left.cuts.retain_mut(|k| {
        k.range.end = k.range.end.min(s);
        !k.range.is_empty()
    });
    right.cuts.retain_mut(|k| {
        if k.range.start < s {
            k.range.start = s;
            k.id = new_id("cut");
        }
        !k.range.is_empty()
    });
    right.cuts.sort_by_key(|k| (k.range.start, k.range.end));
    left.speeds.retain_mut(|v| {
        v.range.end = v.range.end.min(s);
        !v.range.is_empty()
    });
    right.speeds.retain_mut(|v| {
        v.range.start = v.range.start.max(s);
        !v.range.is_empty()
    });
    let mut clips = p.clips.clone();
    clips.splice(i..=i, [left, right]);
    check_size(clips)
}

pub(super) fn cut_range(p: &Project, start: Us, end: Us, reason: CutReason) -> Clips {
    let mut clips = p.clips.clone();
    let mut gone = vec![false; clips.len()];
    for v in covered(&TimelineMap::new(p), start, end)? {
        let c = &mut clips[v.clip];
        if c.take_id().is_some() {
            add_cuts(c, [v.src], reason);
        } else {
            // A card has no recorded content to hide: what was cut makes it shorter.
            c.range.end -= v.src.len();
            gone[v.clip] = c.range.len() < MIN_CARD;
        }
    }
    let mut gone = gone.into_iter();
    clips.retain(|_| !gone.next().unwrap_or(false));
    check_visible(clips)
}

/// Sorted stretches of the take that are on the timeline.
fn shown(p: &Project, take: &str) -> Vec<TimeRange> {
    let map = TimelineMap::new(p);
    let src = map
        .segments
        .iter()
        .filter(|s| s.take.as_deref() == Some(take))
        .map(|s| s.src);
    merge_ranges(src.collect(), 0)
}

/// `words` are positions in the transcript, already checked to exist.
pub(super) fn cut_words(p: &Project, take: &Take, words: &[usize], reason: CutReason) -> Clips {
    let Some(tr) = &take.transcript else {
        return Err(OpError::NotFound("transcrição da gravação".into()));
    };
    let mut picked = words.to_vec();
    picked.sort_unstable();
    picked.dedup();
    let shown = shown(p, &take.id);
    let is_shown = |w: &Word| {
        let mid = w.start + (w.end - w.start) / 2;
        let i = shown.partition_point(|r| r.end <= mid);
        shown.get(i).is_some_and(|r| r.contains(mid))
    };
    let mut ranges = vec![];
    for run in picked.chunk_by(|a, b| a + 1 == *b) {
        let (Some(&i), Some(&j)) = (run.first(), run.last()) else {
            continue;
        };
        let (Some(first), Some(last)) = (tr.words.get(i), tr.words.get(j)) else {
            return Err(OpError::NotFound("palavra da transcrição".into()));
        };
        let (prev, next) = (
            i.checked_sub(1).and_then(|i| tr.words.get(i)),
            tr.words.get(j + 1),
        );
        // Next to a word that is not shown the cut goes all the way, or the air between both cuts would flash.
        let air = |w: Option<&Word>| if w.is_some_and(is_shown) { AIR } else { 0 };
        let edge = prev.map_or(0, |w| w.end);
        let gap = first.start - edge;
        let start = match gap {
            // Words that overlap: half of the shared time to each.
            ..0 => first.start + (edge - first.start).min(first.end - first.start) / 2,
            0..=BREATH => first.start.min(edge + air(prev)),
            _ => first.start - BREATH_BEFORE,
        };
        let edge = next.map_or(take.duration, |w| w.start);
        let gap = edge - last.end;
        let end = match gap {
            ..0 => last.end - (last.end - edge).min(last.end - last.start) / 2,
            0..=BREATH => last.end.max(edge - air(next)),
            _ => last.end + BREATH_AFTER,
        };
        ranges.push(if end > start {
            TimeRange::new(start, end)
        } else {
            TimeRange::new(first.start, last.end)
        });
    }
    let mut clips = p.clips.clone();
    let mut found = false;
    for c in clips.iter_mut().filter(|c| c.take_id() == Some(&take.id)) {
        found |= ranges.iter().any(|r| r.overlaps(&c.range));
        add_cuts(c, ranges.iter().copied(), reason);
    }
    if !found {
        return invalid("essas palavras não estão no vídeo");
    }
    check_visible(clips)
}

pub(super) fn restore_range(p: &Project, take: &Take, start: Us, end: Us) -> Clips {
    let r = TimeRange::new(start.max(0), end.min(take.duration));
    if end <= start || r.is_empty() {
        return invalid("intervalo vazio");
    }
    let mut clips = p.clips.clone();
    let here: Vec<TimeRange> = clips
        .iter()
        .filter(|c| c.take_id() == Some(&take.id))
        .map(|c| c.range)
        .collect();
    for missing in subtract_ranges(r, &here) {
        bring_back(&mut clips, &take.id, missing);
    }
    for c in clips.iter_mut().filter(|c| c.take_id() == Some(&take.id)) {
        uncut(c, r);
    }
    check_size(clips)
}
/// A stretch that no clip holds (trimmed or deleted): the clip next to it grows, or it becomes a clip after the
/// content that came before it in the recording.
fn bring_back(clips: &mut Vec<Clip>, take: &str, r: TimeRange) {
    let of_take = |c: &Clip| c.take_id() == Some(take);
    if let Some(c) = clips.iter_mut().find(|c| of_take(c) && c.range.end == r.start) {
        return set_range(c, TimeRange::new(c.range.start, r.end));
    }
    if let Some(c) = clips.iter_mut().find(|c| of_take(c) && c.range.start == r.end) {
        return set_range(c, TimeRange::new(r.start, c.range.end));
    }
    if r.len() < SLIVER {
        return;
    }
    let same = || clips.iter().enumerate().filter(|(_, c)| of_take(c));
    let before = same()
        .filter(|(_, c)| c.range.end <= r.start)
        .max_by_key(|(_, c)| c.range.end);
    let after = same()
        .filter(|(_, c)| c.range.start >= r.end)
        .min_by_key(|(_, c)| c.range.start);
    let at = match (before, after) {
        (Some((i, _)), _) => i + 1,
        (None, Some((i, _))) => i,
        // Nothing left of this take: at the end, but still before a closing card.
        (None, None) => match clips.last() {
            Some(c) if clips.len() > 1 && c.take_id().is_none() => clips.len() - 1,
            _ => clips.len(),
        },
    };
    clips.insert(at, Clip::take(take, r.start, r.end));
}
/// Undoes the cuts inside `r`; what a cut has outside it stays cut. The person's own cuts disappear, the others
/// stay on record as dismissed so that the next automatic edit does not make them again.
fn uncut(c: &mut Clip, r: TimeRange) {
    let mut out = Vec::with_capacity(c.cuts.len());
    for k in std::mem::take(&mut c.cuts) {
        let Some(mut hit) = k.range.intersect(&r).filter(|_| !k.dismissed) else {
            out.push(k);
            continue;
        };
        // A leftover shorter than a frame or two would only make the picture jump.
        if hit.start - k.range.start < SLIVER {
            hit.start = k.range.start;
        }
        if k.range.end - hit.end < SLIVER {
            hit.end = k.range.end;
        }
        let mut parts: Vec<Cut> = subtract_ranges(k.range, &[hit])
            .into_iter()
            .map(|range| Cut { range, ..k.clone() })
            .collect();
        if k.reason != CutReason::Manual {
            parts.push(Cut {
                range: hit,
                dismissed: true,
                ..k
            });
        }
        for extra in parts.iter_mut().skip(1) {
            extra.id = new_id("cut");
        }
        out.append(&mut parts);
    }
    out.sort_by_key(|k| (k.range.start, k.range.end));
    c.cuts = out;
}

pub(super) fn move_clip(p: &Project, id: &str, to: usize) -> Clips {
    let i = index_of(p, id)?;
    let mut clips = p.clips.clone();
    let c = clips.remove(i);
    clips.insert(to.min(clips.len()), c);
    Ok(clips)
}

pub(super) fn trim(p: &Project, id: &str, start: Us, end: Us) -> Clips {
    let i = index_of(p, id)?;
    if end <= start {
        return invalid("intervalo vazio");
    }
    let mut clips = p.clips.clone();
    let c = &mut clips[i];
    match &c.source {
        // A card has no content to skip: moving either edge changes how long it lasts.
        ClipSource::Card { .. } => {
            c.range = TimeRange::new(0, end.saturating_sub(start).clamp(MIN_CARD, MAX_CARD));
        }
        ClipSource::Take { take } => {
            let duration = p
                .take(take)
                .map(|t| t.duration)
                .ok_or_else(|| OpError::NotFound("gravação do clipe".into()))?;
            let r = TimeRange::new(start.max(0), end.min(duration));
            if r.len() < SLIVER {
                return invalid("o clipe ficaria curto demais");
            }
            set_range(c, r);
        }
    }
    Ok(clips)
}

pub(super) fn set_speed(p: &Project, id: &str, speed: f64, by: Origin) -> Clips {
    let i = index_of(p, id)?;
    let mut clips = p.clips.clone();
    let c = &mut clips[i];
    if c.take_id().is_none() {
        return invalid("um cartão não tem velocidade; mude a duração dele");
    }
    put_speed(c, c.range, speed, by);
    Ok(clips)
}

pub(super) fn speed_range(p: &Project, start: Us, end: Us, speed: f64, by: Origin) -> Clips {
    let mut clips = p.clips.clone();
    let mut any = false;
    for v in covered(&TimelineMap::new(p), start, end)? {
        let c = &mut clips[v.clip];
        if c.take_id().is_some() {
            put_speed(c, v.src, speed, by);
            any = true;
        }
    }
    if !any {
        return invalid("um cartão não tem velocidade; mude a duração dele");
    }
    check_size(clips)
}

pub(super) fn insert_card(p: &Project, index: usize, card: Card, duration: Us) -> Clips {
    if duration <= 0 {
        return invalid("cartão sem duração");
    }
    let mut clips = p.clips.clone();
    let c = Clip::card(card, duration.clamp(MIN_CARD, MAX_CARD));
    clips.insert(index.min(clips.len()), c);
    check_size(clips)
}
