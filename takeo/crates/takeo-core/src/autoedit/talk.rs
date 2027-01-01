//! The moments at which the person only talks: nobody touches anything, nothing happens on the screen by
//! itself and nobody points at it with words. There is nothing to see then but who talks, so the camera takes
//! the picture.
//!
//! They are measured on the TIMELINE, where a pause that was cut does not exist, and written in take time.

use super::speech::{self, overlapping, overlaps_any, subtract, Spoken, TakePlan};
use super::{is_talk, on_the_screen, presentations, AutoEditOptions, TakeAnalysis, ASIDE_GAP, MIN_FULL};
use crate::model::{new_id, CameraLayout, CameraSpan, Project, Take};
use crate::ops::EditOp;
use crate::runs::Run;
use crate::scene::LAYOUT_CHANGE;
use crate::telemetry::Telemetry;
use crate::time::{merge_ranges, subtract_ranges, TimeRange, Us, MS, SEC};
use crate::timeline::TimelineMap;

/// What was done last is seen for this long before the camera comes.
const AFTER: Us = 700 * MS;
/// The whole screen is back this long before the next thing: time to find the pointer, and for a zoom to arrive.
const BEFORE: Us = 500 * MS;
/// How far the edge of a sentence may be for the picture to change there.
const CLOSE: Us = 3 * SEC;
/// The pointer that is nudged for a moment does not end a moment; a hand that does not rest for this long does.
const RESTLESS: Us = 4 * SEC;
/// Someone who says nothing for this long is not talking, when the pause was left in the video.
const SILENT: Us = 5 * SEC;

/// The moments of a run, in take time and in order. `placed` is what the person put on the screen and `before`
/// since when the screen is back from the last moment, both on the timeline. A run that opens or closes the
/// video deserves the camera for a short hello or goodbye too.
pub(super) fn moments(
    r: &Run,
    (take, t): (&Take, &TakePlan),
    placed: &[TimeRange],
    before: Option<Us>,
    (opening, closing): (bool, bool),
    o: &AutoEditOptions,
) -> Vec<TimeRange> {
    let told = overlapping(&t.speech, r.src);
    let (Some(first), Some(last)) = (told.first(), told.last()) else {
        return vec![];
    };
    // What the cuts left of something may be too little to be noticed.
    let seen = |v: &[TimeRange]| -> Vec<TimeRange> {
        let left = overlapping(v, r.src)
            .iter()
            .filter_map(|b| Some((b, r.place(*b)?)));
        left.filter(|(b, p)| p.kept >= (b.len() / 4).min(250 * MS))
            .map(|(_, p)| p.out)
            .collect()
    };
    let mut done = t.activity.done.clone();
    if closing || r.src.end >= take.duration {
        // The hand that reaches for the stop button after the last word does not count, unless it still does
        // something.
        done.retain(|a| a.start < last.end || t.activity.is_used(*a));
    }
    // Before the microphone nobody knows whether they were talking.
    let mut silent = vec![TimeRange::new(0, t.unheard)];
    silent.extend(subtract(TimeRange::new(first.start, last.end), &t.speech));
    silent.retain(|s| r.place(*s).is_some_and(|p| p.kept >= SILENT));
    let busy = [seen(&done), seen(&t.to_see), seen(&silent), placed.to_vec()];
    let drifts = seen(&t.activity.drifts);

    let long_enough = |s: &TimeRange| {
        let at_an_end = opening && s.start == r.out.start || closing && s.end == r.out.end;
        let least = if at_an_end { MIN_FULL } else { o.talk_after };
        s.len() >= least.max(MIN_FULL)
    };
    // Between one and the next the screen is there for a while, or not at all.
    let mut free = before.map_or(r.out.start, |b| b + ASIDE_GAP);
    let mut found = vec![];
    for gap in subtract(r.out, &merge_ranges(busy.concat(), 0)) {
        let mut still = subtract(gap, &drifts);
        still.retain(long_enough);
        let mut restless = subtract(gap, &still);
        restless.retain(|r| r.len() > RESTLESS || still.is_empty());
        for s in subtract(gap, &restless) {
            let opens = s.start == r.out.start && (free <= s.start || before == Some(s.start));
            let closes = s.end == r.out.end;
            let until = if closes {
                s.end
            } else {
                s.end - BEFORE - LAYOUT_CHANGE
            };
            let close = (s.len() / 5).min(CLOSE);
            let start = if opens {
                s.start
            } else {
                let from = if s.len() < o.talk_after {
                    // A goodbye is short: the pause that was cut before it was time to look too.
                    let looked = r.to_source(s.start - 1) + AFTER;
                    let next = r.place(TimeRange::new(looked, r.src.end));
                    next.map_or(until, |p| p.out.start.max(s.start))
                } else {
                    s.start + AFTER
                }
                .max(free);
                next_sentence(r, t, from, close.min(until - from - MIN_FULL))
            };
            let end = if closes {
                until
            } else {
                last_sentence(r, t, until, close.min(until - start - MIN_FULL))
            };
            if end - start < MIN_FULL {
                continue;
            }
            // To the very ends of the run, whatever was cut there and may be brought back.
            let src = TimeRange::new(
                if opens { r.src.start } else { r.to_source(start) },
                if closes {
                    r.src.end
                } else {
                    r.to_source(end - 1) + 1
                },
            );
            if is_talk(r, t, src) {
                found.push(src);
                free = end + ASIDE_GAP;
            }
        }
    }
    found
}

/// Where a sentence starts, from `at` on, when one does soon. Otherwise at once, but not in the middle of a word.
fn next_sentence(r: &Run, t: &TakePlan, at: Us, close: Us) -> Us {
    let src = r.to_source(at);
    let next = t.pauses.partition_point(|p| p.end < src);
    let starts = t.pauses[next..].iter().find_map(|p| r.to_timeline(p.end));
    let word = said_at(t, src).and_then(|w| r.place(w)).map(|p| p.out.end);
    starts.filter(|s| *s - at <= close).or(word).unwrap_or(at)
}
/// The same for the end of a sentence, up to `at`.
fn last_sentence(r: &Run, t: &TakePlan, at: Us, close: Us) -> Us {
    let src = r.to_source(at);
    let next = t.pauses.partition_point(|p| p.start <= src);
    // The last word itself was kept, but a cut may start right after it.
    let ends = t.pauses[..next]
        .iter()
        .rev()
        .find_map(|p| r.to_timeline(p.start - 1));
    let word = said_at(t, src).and_then(|w| r.to_timeline(w.start));
    ends.map(|e| e + 1)
        .filter(|e| at - *e <= close)
        .or(word)
        .unwrap_or(at)
}
/// The word that is half said at `src`.
fn said_at(t: &TakePlan, src: Us) -> Option<TimeRange> {
    let word = overlapping(&t.words, TimeRange::new(src, src + 1)).first();
    word.filter(|w| w.start < src).copied()
}

/// What the telemetry says that is there to be seen although nobody touches anything: slides, the whiteboard, a
/// drawing until it goes, and where a zoom was asked for.
pub(super) fn shown(take: &Take, t: &Telemetry) -> Vec<TimeRange> {
    [presentations(take, t), drawn(take, t)].concat()
}
/// The same without the slides.
pub(super) fn drawn(take: &Take, t: &Telemetry) -> Vec<TimeRange> {
    let drawn = crate::ink::overlays(&take.id, take.duration, t);
    let mut v: Vec<_> = drawn.iter().map(|o| o.span.range()).collect();
    v.extend(t.marks.iter().map(|m| TimeRange::new(m - 400 * MS, m + 2 * SEC)));
    v
}

/// Where a moment may be, in take time, as far as can be told without the transcript and without looking at the
/// screen. Whoever fills `TakeAnalysis::moving` only has to look there.
pub fn still_stretches(take: &Take, a: &TakeAnalysis, o: &AutoEditOptions) -> Vec<TimeRange> {
    let t = speech::plan(take, a, o);
    if !o.camera_layouts || !o.talk_full || !t.activity.known {
        return vec![];
    }
    let busy = [t.activity.done, t.to_see, shown(take, &t.telemetry)].concat();
    let mut v = subtract(TimeRange::new(0, take.duration), &merge_ranges(busy, 0));
    v.retain(|r| {
        let at_an_end = r.start == 0 || r.end == take.duration;
        r.len()
            >= if at_an_end {
                MIN_FULL
            } else {
                o.talk_after.max(MIN_FULL)
            }
    });
    v
}

/// What goes before `new` for what it puts on the screen to be seen: where the camera has the whole picture,
/// it gives it back for as long as that lasts. What is left of a moment of the camera stays, as automatic as
/// it was.
pub fn uncover(p: &Project, map: &TimelineMap, new: &EditOp) -> Vec<EditOp> {
    let new = match new {
        EditOp::PutZoom { zoom } => &zoom.span,
        EditOp::PutFullSpan { span } => &span.span,
        EditOp::PutOverlay { overlay } if on_the_screen(overlay) => &overlay.span,
        _ => return vec![],
    };
    let new = map.resolve(new);
    let seen = new
        .iter()
        .map(|r| TimeRange::new(r.start - BEFORE - LAYOUT_CHANGE, r.end + AFTER));
    let mut ops = vec![];
    for (i, s) in p.camera_spans.iter().enumerate() {
        let there = map.resolve(&s.span);
        if s.layout != CameraLayout::Full || !there.iter().any(|r| overlaps_any(&new, *r)) {
            continue;
        }
        ops.push(EditOp::Remove { id: s.id.clone() });
        // The last of the list wins, and that is where they go: not over what was put after this one.
        let later = p.camera_spans[i + 1..].iter().flat_map(|s| map.resolve(&s.span));
        let holes: Vec<TimeRange> = seen.clone().chain(later).collect();
        let left = there.iter().flat_map(|r| subtract_ranges(*r, &holes));
        ops.extend(
            left.filter(|r| r.len() >= MIN_FULL)
                .map(|r| EditOp::PutCameraSpan {
                    span: CameraSpan {
                        id: new_id("camera"),
                        span: map.anchor(r),
                        ..s.clone()
                    },
                }),
        );
    }
    ops
}

// --------------------------------------------------------------------------------------------- the words

/// What is said without a stop.
pub(super) fn sentences<'a>(words: &'a [&'a Spoken]) -> impl Iterator<Item = &'a [&'a Spoken]> {
    // Not every recogniser writes full stops.
    const PAUSE: Us = 700 * MS;
    words.chunk_by(|a, b| !a.ends && b.at.start - a.at.end < PAUSE)
}

/// What people say when there is something to look at, by language: expressions between "/", in which `a|b` is
/// one word or the other. Only whole expressions: "aqui" and "here" are said all the time without pointing at
/// anything, "olha só" is how a sentence begins, "neste vídeo" how a lesson does and "aqui embaixo" how it
/// ends.
const POINTING: [&str; 3] = [
    // Portuguese
    "vocês|você|gente|como|já podem|pode|conseguem|consegue ver|observar|notar|enxergar / \
     estão|está|tão|tá vendo aqui / \
     dá pra|para ver / \
     dá|dê|deem|dar uma olhada / \
     na|nessa|nesta|essa|esta|minha tela / \
     no|nos gráfico|gráficos|slide|slides|mapa|diagrama / \
     repare|reparem|observem|notem|percebam|olhem|vejam / \
     observe|note|perceba|veja que|como|aqui|esse|essa|este|esta|isso / \
     olha|olhe aqui|isso|isto|esse|essa|este|esta|como / \
     aqui temos|vemos|está|estão|aparece|aparecem|mostra|diz / \
     aqui a gente tem|vê / \
     aqui nós temos|vemos / \
     aqui em cima / \
     aqui do lado / \
     isso|isto|esse|essa|este|esta aqui é|são|está|mostra|representa / \
     aparece|aparecem|escrito|mostrar|mostrando aqui / \
     canto superior|inferior|esquerdo|direito / \
     no|do lado esquerdo|direito / \
     nesse|neste|esse|este|desse|deste gráfico|slide|botão|menu|mapa|diagrama|desenho|esquema|código|texto|ícone|\
     trecho|parágrafo|arquivo|site / \
     nessa|nesta|essa|esta|dessa|desta tabela|imagem|figura|planilha|página|janela|foto|aba|fórmula|linha|coluna|\
     equação|lista / \
     nesses|nestes|esses|estes gráficos|slides|botões|mapas|desenhos|textos|ícones / \
     nessas|nestas|essas|estas tabelas|imagens|figuras|fotos|linhas|colunas|equações",
    // English
    "you can|could see|notice / as you see / as we can see / is|are right here / look at|here|how / take|\
     have a look / notice that|how|the|this / the|my|this|your|on screen / here you|we have|see / this|that|\
     these chart|charts|graph|table|slide|picture|image|figure|diagram|button|page|window|map|menu|code|\
     line|row|column|list|equation|file / top|bottom|upper|lower left|right",
    // Spanish
    "pueden|puedes|podemos|podéis ver|observar|notar / como ven|ves|vemos|veis / la|mi|esta|tu pantalla / \
     miren|mirad|mira|mire|fíjense|fíjate|fijaos|observen este|esta|esto|aquí|cómo|la|el|en / aquí tenemos|\
     vemos|está|están / este|ese gráfico|botón|menú|mapa|diagrama|dibujo|esquema|código|texto|icono / esta|\
     esa tabla|gráfica|imagen|figura|diapositiva|hoja|página|ventana|foto|fórmula|línea|columna|lista|\
     ecuación",
];

/// When the person points at the screen with words: that sentence, and a while to look.
pub(super) fn pointing(words: &[&Spoken]) -> Vec<TimeRange> {
    const LOOK: Us = 2 * SEC;
    /// Who points again before this is still explaining what is on the screen.
    const AGAIN: Us = 20 * SEC;
    // Without full stops a sentence may last for minutes.
    const SINCE: Us = 4 * SEC;
    const UNTIL: Us = 8 * SEC;
    let phrases: Vec<Vec<Vec<&str>>> = POINTING
        .iter()
        .flat_map(|list| list.split(" / "))
        .map(|p| p.split(' ').map(|w| w.split('|').collect()).collect())
        .collect();
    let mut v = vec![];
    for s in sentences(words) {
        let (start, end) = (s[0].at.start, s[s.len() - 1].at.end);
        for (i, first) in s.iter().enumerate() {
            let said = |p: &Vec<Vec<&str>>| {
                p.len() <= s.len() - i
                    && p.iter()
                        .zip(&s[i..])
                        .all(|(any, w)| any.contains(&w.key.as_str()))
            };
            if phrases.iter().any(said) {
                let at = first.at.start;
                v.push(TimeRange::new(start.max(at - SINCE), end.min(at + UNTIL) + LOOK));
            }
        }
    }
    merge_ranges(v, AGAIN)
}
