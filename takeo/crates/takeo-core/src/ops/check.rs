//! What every project must satisfy, checked and repaired by the same pass: a project is valid when there would
//! be nothing to repair.

use super::clean::{clean_line, clean_text, valid_id, Cleaner, R};
use super::*;
use crate::time::{subtract_ranges, TimeRange};
use std::collections::HashSet;

const MAX_TAKES: usize = 1_000;

/// Problems of a project, in Portuguese; empty when there are none.
pub fn validate(p: &Project) -> Vec<String> {
    fix(&mut p.clone())
}

/// Makes a damaged or older project usable: drops references to what does not exist, brings values back to
/// their ranges, puts lists in order and makes ids unique. Afterwards `validate` finds nothing.
pub fn repair(p: &mut Project) {
    fix(p);
}

pub(super) fn has_id(p: &Project, id: &str) -> bool {
    p.takes.iter().any(|x| x.id == id)
        || p.clips
            .iter()
            .any(|x| x.id == id || x.cuts.iter().any(|k| k.id == id))
        || p.zooms.iter().any(|x| x.id == id)
        || p.overlays.iter().any(|x| x.id == id)
        || p.camera_spans.iter().any(|x| x.id == id)
        || p.full_spans.iter().any(|x| x.id == id)
        || p.music.iter().any(|x| x.id == id)
        || p.chapters.iter().any(|x| x.id == id)
}

fn fix(p: &mut Project) -> Vec<String> {
    let mut c = Cleaner::lenient(p);
    let mut ids = HashSet::new();
    if p.schema < SCHEMA_VERSION {
        p.schema = SCHEMA_VERSION;
        c.note("versão antiga do documento");
    }
    if !valid_id(&p.id) {
        p.id = new_id("project");
        c.note("projeto sem identificador");
    }
    let created = clean_line(&p.created_at, 64);
    if created != p.created_at {
        p.created_at = created;
        c.note("data de criação");
    }
    if !p.auto_name.is_empty() {
        // The same pass as `name`, or the two would stop being equal.
        let _ = c.name(&mut p.auto_name);
    }

    let _ = c.limit(&mut p.takes, MAX_TAKES, "gravações");
    for i in 0..p.takes.len() {
        take_id(p, i, &mut ids, &mut c);
        c.what = format!("gravação {}", p.takes[i].id);
        take_duration(p, i, &mut c);
        // Cannot fail in a lenient pass: every value has a replacement.
        let _ = take(&mut p.takes[i], &mut c);
    }

    let notes = std::mem::take(&mut c.notes);
    let mut c = Cleaner::lenient(p);
    c.notes = notes;
    let _ = c.each(&mut p.clips, |c, x| {
        c.what = format!("clipe {}", clean_line(&x.id, 64));
        clip(x, c)
    });
    c.what.clear();
    let _ = c.limit(&mut p.clips, MAX_CLIPS, "clipes");
    for x in &mut p.clips {
        unique(&mut x.id, "clip", &mut ids, &mut c);
        for k in &mut x.cuts {
            unique(&mut k.id, "cut", &mut ids, &mut c);
        }
    }
    elements::<Zoom>(p, &mut ids, &mut c);
    elements::<Overlay>(p, &mut ids, &mut c);
    elements::<CameraSpan>(p, &mut ids, &mut c);
    elements::<FullSpan>(p, &mut ids, &mut c);
    elements::<MusicTrack>(p, &mut ids, &mut c);
    elements::<Chapter>(p, &mut ids, &mut c);

    c.what.clear();
    for r in [
        c.name(&mut p.name),
        c.meta(&mut p.meta),
        c.brand(&mut p.brand),
        c.canvas(&mut p.canvas),
        c.camera(&mut p.camera),
        c.cursor(&mut p.cursor),
        c.key_style(&mut p.keys),
        c.captions(&mut p.captions),
        c.audio(&mut p.audio),
    ] {
        debug_assert!(
            r.is_ok(),
            "a lenient pass has a replacement for every style value"
        );
    }
    c.export(&mut p.export);
    c.notes
}

fn unique(id: &mut Id, prefix: &str, ids: &mut HashSet<Id>, c: &mut Cleaner) {
    if !valid_id(id) || ids.contains(id) {
        c.note(format!(
            "identificador repetido ou inválido: {}",
            clean_line(id, 64)
        ));
        *id = new_id(prefix);
    }
    ids.insert(id.clone());
}

/// A take whose id cannot be used gets another, and what pointed to it follows. With two takes of the same id
/// the references belong to the first, as in `Project::take`.
fn take_id(p: &mut Project, i: usize, ids: &mut HashSet<Id>, c: &mut Cleaner) {
    let old = p.takes[i].id.clone();
    unique(&mut p.takes[i].id, "take", ids, c);
    let new = p.takes[i].id.clone();
    if new == old || p.takes[..i].iter().any(|t| t.id == old) {
        return;
    }
    let follow = |id: &mut Id| {
        if *id == old {
            *id = new.clone();
        }
    };
    for x in &mut p.clips {
        if let ClipSource::Take { take } = &mut x.source {
            follow(take);
        }
    }
    let spans = (p.zooms.iter_mut().map(|x| &mut x.span))
        .chain(p.overlays.iter_mut().map(|x| &mut x.span))
        .chain(p.camera_spans.iter_mut().map(|x| &mut x.span))
        .chain(p.full_spans.iter_mut().map(|x| &mut x.span))
        .chain(p.music.iter_mut().map(|x| &mut x.span))
        .chain(p.chapters.iter_mut().map(|x| &mut x.at));
    for s in spans {
        match &mut s.anchor {
            Anchor::Take { take } | Anchor::TakePoint { take } => follow(take),
            Anchor::Timeline => {}
        }
    }
}

/// Without a duration every clip of the take would be dropped, so it is worked out from what uses the take.
fn take_duration(p: &mut Project, i: usize, c: &mut Cleaner) {
    let t = &p.takes[i];
    let mut d = t.duration;
    if d <= 0 {
        let clips = p
            .clips
            .iter()
            .filter(|x| x.take_id() == Some(&t.id))
            .map(|x| x.range.end);
        let words = t.transcript.iter().flat_map(|t| &t.words).map(|w| w.end);
        d = clips.chain(words).max().unwrap_or(0);
    }
    d = d.clamp(0, MAX_TIME);
    if d != p.takes[i].duration {
        p.takes[i].duration = d;
        c.note("duração inválida");
    }
}

fn take(t: &mut Take, c: &mut Cleaner) -> R {
    let name = clean_text(&t.name, 200, 1);
    if name != t.name {
        t.name = name;
        c.note("nome");
    }
    // Zero comes from a file without the field; the renderer divides by these.
    for (v, or, max) in [
        (&mut t.width, 1920, 32_768),
        (&mut t.height, 1080, 32_768),
        (&mut t.fps, 60, 1_000),
    ] {
        if *v == 0 || *v > max {
            *v = if *v == 0 { or } else { max };
            c.note("tamanho ou quadros por segundo");
        }
    }
    let medias = [
        Some(&mut t.screen),
        t.camera.as_mut(),
        t.mic.as_mut(),
        t.system.as_mut(),
    ];
    for m in medias.into_iter().flatten() {
        if m.offset.checked_abs().is_none_or(|o| o > MAX_TIME) {
            m.offset = 0;
            c.note("atraso do arquivo");
        }
    }
    c.crop(&mut t.crop)?;
    if let Some(f) = &mut t.faces {
        c.faces(f);
    }
    if let Some(tr) = &mut t.transcript {
        c.transcript(tr, t.duration)?;
    }
    c.each(&mut t.translations, |c, x| c.translation(x, t.duration))?;
    let mut langs = HashSet::new();
    let n = t.translations.len();
    t.translations
        .retain(|x| langs.insert(x.lang.to_ascii_lowercase()));
    if t.translations.len() != n {
        c.note("tradução repetida");
    }
    c.limit(&mut t.translations, MAX_TRANSLATIONS, "traduções")
}

fn clip(x: &mut Clip, c: &mut Cleaner) -> R {
    c.volume(&mut x.volume)?;
    if let Some(t) = &mut x.transition {
        c.transition(t);
    }
    let old = x.range;
    let within = match &mut x.source {
        ClipSource::Card { card } => {
            c.card(card)?;
            if x.range.end <= x.range.start {
                return Err(OpError::Invalid("cartão sem duração".into()));
            }
            let d = x
                .range
                .end
                .saturating_sub(x.range.start)
                .clamp(MIN_CARD, MAX_CARD);
            x.range = TimeRange::new(0, d);
            // Cards are shortened, never cut or sped up.
            if !x.cuts.is_empty() || !x.speeds.is_empty() {
                x.cuts.clear();
                x.speeds.clear();
                c.note("cortes em um cartão");
            }
            x.range
        }
        ClipSource::Take { take } => {
            let d = c.take_duration(take)?;
            x.range = TimeRange::new(x.range.start.clamp(0, d), x.range.end.clamp(0, d));
            if x.range.is_empty() {
                return Err(OpError::Invalid("clipe vazio".into()));
            }
            TimeRange::new(0, d)
        }
    };
    if x.range != old {
        c.note("trecho fora da gravação");
    }
    let n = x.cuts.len();
    let mut moved = false;
    x.cuts.retain_mut(|k| match k.range.intersect(&within) {
        Some(r) => {
            moved |= r != k.range;
            k.range = r;
            true
        }
        None => false,
    });
    if moved || x.cuts.len() != n {
        c.note("cortes fora da gravação");
    }
    c.sort_by_time(&mut x.cuts, |k| (k.range.start, k.range.end), "cortes");
    c.limit(&mut x.cuts, MAX_CUTS, "cortes")?;
    speeds(x, within, c)
}

fn speeds(x: &mut Clip, within: TimeRange, c: &mut Cleaner) -> R {
    let mut v = x.speeds.clone();
    for s in &mut v {
        c.speed(&mut s.speed)?;
        s.range = s.range.intersect(&within).unwrap_or_default();
    }
    v.retain(|s| !s.range.is_empty());
    if !v.is_sorted_by(|a, b| a.range.end <= b.range.start) {
        // Where they overlap the last one wins, as in the timeline.
        c.limit(&mut v, MAX_LAYERED_SPEEDS, "velocidades sobrepostas")?;
        let mut flat: Vec<SpeedSpan> = vec![];
        for s in v {
            flat = flat
                .iter()
                .flat_map(|o| {
                    subtract_ranges(o.range, &[s.range])
                        .into_iter()
                        .map(|range| SpeedSpan { range, ..*o })
                })
                .collect();
            flat.push(s);
        }
        flat.sort_by_key(|s| s.range.start);
        v = flat;
    }
    if v != x.speeds {
        x.speeds = v;
        c.note("velocidades fora de ordem ou da gravação");
    }
    c.limit(&mut x.speeds, MAX_CUTS, "velocidades")
}
/// Flattening overlaps is quadratic; no real clip comes near this.
const MAX_LAYERED_SPEEDS: usize = 2_000;

fn elements<T: Element>(p: &mut Project, ids: &mut HashSet<Id>, c: &mut Cleaner) {
    let v = T::list_mut(p);
    let _ = c.each(v, |c, x| {
        c.what = format!("{} {}", T::NAME, clean_line(x.id(), 64));
        x.clean(c)
    });
    c.what.clear();
    let _ = c.limit(v, T::MAX, T::PLURAL);
    for x in v {
        unique(x.id_mut(), T::PREFIX, ids, c);
    }
}
