//! The video as text: choosing words chooses video. What was cut stays in place, struck through, and comes back
//! with a click.

use super::desk::{Desk, Sel};
use super::doc::length;
use super::kit;
use super::text::*;
use crate::icons::regular as ic;
use crate::theme::Tokens;
use egui::text::{LayoutJob, TextFormat};
use egui::{
    pos2, vec2, CornerRadius, CursorIcon, FontId, Galley, Id as UiId, Key, Modifiers, Rect, Role, Sense,
    Stroke, Ui, UiBuilder, WidgetInfo,
};
use std::ops::Range;
use std::sync::Arc;
use takeo_core::model::*;
use takeo_core::ops::EditOp;
use takeo_core::time::{TimeRange, Us, MS};

/// A pause that was cut is worth showing from this length on.
const SHOW_PAUSE: Us = 500 * MS;
const SIZE: f32 = 14.5;

#[derive(Debug, Clone, PartialEq)]
enum What {
    Word(usize),
    Pause(TimeRange),
}
#[derive(Debug, Clone, PartialEq)]
struct Bit {
    what: What,
    /// Bytes of the paragraph's text.
    at: Range<usize>,
}
/// What is known of a word.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Fate {
    Kept,
    Cut(CutReason),
    /// Outside every clip.
    Gone,
}
#[derive(Debug, Clone)]
struct Paragraph {
    start: Us,
    bits: Vec<Bit>,
    text: String,
    /// Styled pieces, one per bit plus the spaces between them.
    fates: Vec<Fate>,
}
struct Laid {
    p: Paragraph,
    galley: Arc<Galley>,
    y: f32,
}

#[derive(Default)]
pub struct TranscriptPanel {
    key: (u64, u32, String),
    laid: Vec<Laid>,
    height: f32,
    /// Word where the selection began and where it ends now, both included.
    pick: Option<(usize, usize)>,
    dragging: bool,
    /// Word being corrected and its new text.
    fix: Option<(usize, String, bool)>,
    /// Which recording is shown, when there are several.
    take: Id,
    /// Where the needle was, to follow it when it is taken somewhere else.
    at: Us,
}

/// Paragraphs of a transcript: they end where the voice rests or a sentence closes a long stretch.
fn paragraphs(p: &Project, t: &Take) -> Vec<Paragraph> {
    let Some(tr) = &t.transcript else { return vec![] };
    let clips: Vec<&Clip> = p.clips.iter().filter(|c| c.take_id() == Some(&t.id)).collect();
    // In order: a lesson has thousands of words and hundreds of cuts, and this runs at every cut.
    let cuts: Vec<Vec<&Cut>> = clips
        .iter()
        .map(|c| {
            let mut v: Vec<_> = c.cuts.iter().filter(|k| !k.dismissed).collect();
            v.sort_by_key(|k| k.range.start);
            v
        })
        .collect();
    let longest = |v: &[&Cut]| v.iter().map(|k| k.range.len()).max().unwrap_or(0);
    let longest: Vec<Us> = cuts.iter().map(|v| longest(v)).collect();
    // The cuts of a clip that may touch a range.
    let near = |i: usize, r: TimeRange| {
        let from = cuts[i].partition_point(|k| k.range.start < r.start - longest[i]);
        cuts[i][from..].iter().take_while(move |k| k.range.start < r.end)
    };
    let fate = |a: Us, b: Us| {
        let mid = (a + b) / 2;
        let Some(i) = clips.iter().position(|c| c.range.contains(mid)) else {
            return Fate::Gone;
        };
        match near(i, TimeRange::new(mid, mid + 1)).find(|k| k.range.contains(mid)) {
            Some(k) => Fate::Cut(k.reason),
            None => Fate::Kept,
        }
    };
    let mut out: Vec<Paragraph> = vec![];
    let mut end_before = 0;
    let mut fresh = true;
    let mut words = 0;
    for (i, w) in tr.words.iter().enumerate() {
        let pause = w.start - end_before;
        if !fresh && ((pause > 1500 * MS && words > 8) || words > 90) {
            fresh = true;
        }
        if fresh {
            out.push(Paragraph {
                start: w.start,
                bits: vec![],
                text: String::new(),
                fates: vec![],
            });
            fresh = false;
            words = 0;
        }
        let Some(q) = out.last_mut() else { continue };
        if pause >= SHOW_PAUSE {
            let f = fate(end_before, w.start);
            if let Fate::Cut(_) = f {
                let r = TimeRange::new(end_before, w.start);
                // Only what was really taken out: the breath that stays on each side does not count.
                let hidden: Us = (0..clips.len())
                    .flat_map(|i| near(i, r))
                    .filter_map(|k| k.range.intersect(&r))
                    .map(|r| r.len())
                    .sum();
                let from = q.text.len();
                // No-break spaces keep the chip in one piece.
                q.text += &format!("\u{a0}{}\u{a0}", length(hidden).replace(' ', "\u{a0}"));
                q.bits.push(Bit {
                    what: What::Pause(r),
                    at: from..q.text.len(),
                });
                q.fates.push(f);
                q.text.push(' ');
            }
        }
        let from = q.text.len();
        q.text += w.text.trim();
        q.bits.push(Bit {
            what: What::Word(i),
            at: from..q.text.len(),
        });
        q.fates.push(fate(w.start, w.end));
        q.text.push(' ');
        words += 1;
        end_before = w.end;
        if words > 28 && w.ends_segment {
            fresh = true;
        }
    }
    out
}

fn job(p: &Paragraph, width: f32) -> LayoutJob {
    let mut job = LayoutJob {
        text: p.text.clone(),
        ..Default::default()
    };
    job.wrap.max_width = width;
    let font = FontId::proportional(SIZE);
    let plain = TextFormat {
        font_id: font.clone(),
        color: Tokens::TEXT,
        line_height: Some(SIZE * 1.62),
        ..Default::default()
    };
    let mut at = 0;
    for (b, f) in p.bits.iter().zip(&p.fates) {
        if b.at.start > at {
            job.sections.push(section(at..b.at.start, plain.clone()));
        }
        let mut s = plain.clone();
        match (&b.what, f) {
            (What::Pause(_), _) => {
                s.font_id = FontId::proportional(11.0);
                s.color = Tokens::TEXT3;
                s.background = Tokens::BG3;
                s.expand_bg = 2.0;
                s.valign = egui::Align::Center;
            }
            (_, Fate::Cut(CutReason::Filler | CutReason::Retake)) => {
                s.color = Tokens::WARN.gamma_multiply(0.75);
                s.strikethrough = Stroke::new(1.0, Tokens::WARN.gamma_multiply(0.75));
            }
            (_, Fate::Cut(_) | Fate::Gone) => {
                s.color = Tokens::TEXT3.gamma_multiply(0.8);
                s.strikethrough = Stroke::new(1.0, Tokens::TEXT3.gamma_multiply(0.8));
            }
            _ => {}
        }
        job.sections.push(section(b.at.clone(), s));
        at = b.at.end;
    }
    if at < p.text.len() {
        job.sections.push(section(at..p.text.len(), plain));
    }
    job
}
fn section(r: Range<usize>, format: TextFormat) -> egui::text::LayoutSection {
    egui::text::LayoutSection {
        leading_space: 0.0,
        wrap_indent: 0.0,
        byte_range: r.start.into()..r.end.into(),
        format,
    }
}

impl TranscriptPanel {
    pub fn has_choice(&self) -> bool {
        self.pick.is_some()
    }
    pub fn ui(&mut self, ui: &mut Ui, d: &mut Desk) {
        let spoken: Vec<(Id, String)> = d
            .p()
            .takes
            .iter()
            .filter(|t| t.transcript.as_ref().is_some_and(|t| !t.words.is_empty()))
            .map(|t| {
                (
                    t.id.clone(),
                    if t.name.is_empty() {
                        t.id.clone()
                    } else {
                        t.name.clone()
                    },
                )
            })
            .collect();
        if spoken.is_empty() {
            kit::empty(ui, ic::ARTICLE, t(K::NoTranscript), t(K::NoTranscriptHint));
            ui.vertical_centered(|ui| {
                if kit::strong(ui, t(K::AutoEdit)).clicked() {
                    d.ask = Some(super::desk::Ask::AutoEdit);
                }
            });
            return;
        }
        // Follows the needle from one recording to the next.
        let here = d.doc.map().at(d.playhead).and_then(|s| s.take.clone());
        if let Some(id) = here.filter(|h| *h != self.take && spoken.iter().any(|s| s.0 == *h)) {
            self.take = id;
            self.pick = None;
        }
        if !spoken.iter().any(|s| s.0 == self.take) {
            self.take = spoken[0].0.clone();
            self.pick = None;
        }
        self.bar(ui, d);
        ui.add_space(4.0);
        self.words(ui, d);
        self.keys(ui, d);
    }

    fn chosen(&self) -> Option<Range<usize>> {
        self.pick.map(|(a, b)| a.min(b)..a.max(b) + 1)
    }

    fn bar(&mut self, ui: &mut Ui, d: &mut Desk) {
        let p = d.p().clone();
        let Some(take) = p.take(&self.take) else { return };
        let Some(tr) = &take.transcript else { return };
        ui.horizontal(|ui| {
            ui.set_min_height(kit::ROW);
            let Some(r) = self.chosen().filter(|r| r.end <= tr.words.len()) else {
                kit::note(ui, t(K::TranscriptHint));
                return;
            };
            ui.spacing_mut().item_spacing.x = 6.0;
            if ui
                .button(format!("{}  {}", ic::SCISSORS, t(K::CutWord)))
                .clicked()
            {
                self.cut(d, r.clone());
                return;
            }
            if ui.button(t(K::Restore)).clicked() {
                let span = TimeRange::new(tr.words[r.start].start, tr.words[r.end - 1].end);
                d.restore(&take.id, span);
                self.pick = None;
                return;
            }
            if r.len() == 1
                && ui
                    .button(format!("{}  {}", ic::PENCIL_SIMPLE, t(K::Correct)))
                    .clicked()
            {
                self.fix = Some((r.start, tr.words[r.start].text.clone(), true));
            }
        });
    }

    fn cut(&mut self, d: &mut Desk, r: Range<usize>) {
        let at = d.playhead;
        let n = r.len();
        if d.doc.op(EditOp::CutWords {
            take: self.take.clone(),
            words: r.collect(),
        }) {
            d.go(at.min(d.doc.duration()));
            // The end of the video may have pushed the needle, and the eyes are on the words.
            self.at = d.playhead;
            d.say(
                if n == 1 {
                    t(K::OneWordCut).into()
                } else {
                    tf(K::WordsCut, &[("n", &n)])
                },
                true,
            );
            self.pick = None;
        }
    }

    fn lay_out(&mut self, ui: &Ui, d: &Desk, width: f32) {
        let key = (d.doc.track_rev(), width.round() as u32, self.take.clone());
        if self.key == key {
            return;
        }
        let Some(take) = d.p().take(&self.take) else {
            return;
        };
        let same_width = self.key.1 == key.1 && self.key.2 == key.2;
        self.key = key;
        let mut old: Vec<Laid> = std::mem::take(&mut self.laid);
        let mut y = 0.0;
        for (i, p) in paragraphs(d.p(), take).into_iter().enumerate() {
            // Most edits change one paragraph or none.
            let kept = old
                .get_mut(i)
                .filter(|o| same_width && o.p.text == p.text && o.p.fates == p.fates)
                .map(|o| o.galley.clone());
            let galley = kept.unwrap_or_else(|| ui.painter().layout_job(job(&p, width)));
            let h = galley.size().y;
            self.laid.push(Laid { p, galley, y });
            y += h + 14.0;
        }
        self.height = y;
    }

    fn words(&mut self, ui: &mut Ui, d: &mut Desk) {
        let reveal = d.reveal.take();
        let moved = self.at != d.playhead;
        egui::ScrollArea::vertical()
            .id_salt("transcript")
            .auto_shrink(false)
            .show(ui, |ui| {
                let width = ui.available_width() - 10.0;
                self.lay_out(ui, d, width);
                let (rect, resp) = ui.allocate_exact_size(
                    vec2(width, self.height.max(ui.available_height())),
                    Sense::click_and_drag(),
                );
                let Some(words) = d
                    .p()
                    .take(&self.take)
                    .and_then(|t| t.transcript.as_ref())
                    .map(|t| t.words.len())
                else {
                    return;
                };
                let now = self.word_at(d, d.playhead);
                let seen = ui.clip_rect();
                let hover = ui
                    .ctx()
                    .pointer_hover_pos()
                    .filter(|_| resp.hovered())
                    .and_then(|p| self.find(p - rect.min.to_vec2()));
                if hover.is_some() {
                    ui.ctx().set_cursor_icon(CursorIcon::Text);
                }
                let chosen = self.chosen();
                for l in &self.laid {
                    let r = Rect::from_min_size(rect.min + vec2(0.0, l.y), l.galley.size());
                    if !r.intersects(seen) {
                        continue;
                    }
                    let text = l.p.text.trim().to_owned();
                    let row = ui.interact(r, UiId::unique(("paragraph", l.p.start)), Sense::hover());
                    row.widget_info(|| WidgetInfo::labeled(Role::Label, true, text.clone()));
                    for b in &l.p.bits {
                        let (on, talk, over) = match &b.what {
                            What::Word(i) => (
                                chosen.as_ref().is_some_and(|c| c.contains(i)),
                                now == Some((*i, true)),
                                hover.as_ref() == Some(&b.what),
                            ),
                            What::Pause(_) => (false, false, hover.as_ref() == Some(&b.what)),
                        };
                        let c = if on {
                            Tokens::FOCUS.gamma_multiply(0.38)
                        } else if talk {
                            Tokens::BG4
                        } else if over {
                            Tokens::BG3
                        } else {
                            continue;
                        };
                        for q in spots(&l.galley, &b.at, &l.p.text) {
                            // Joined to the next one, so a sentence looks chosen as a whole.
                            let q = q.translate(r.min.to_vec2()).expand2(vec2(2.2, 0.0));
                            ui.painter().rect_filled(q, CornerRadius::same(4), c);
                        }
                    }
                    ui.painter().galley(r.min, l.galley.clone(), Tokens::TEXT);
                }
                self.point(ui, d, &resp, rect);
                self.correct(ui, d, rect, words);
                let show = reveal.and_then(|t| self.word_at(d, t));
                let show = show.or(now.filter(|_| moved));
                // A click in here takes it to a word that is in sight.
                self.at = d.playhead;
                if let Some(q) = show.and_then(|(i, _)| self.place(i)) {
                    let q = q.translate(rect.min.to_vec2());
                    if reveal.is_some() || !seen.shrink2(vec2(0.0, 30.0)).contains(q.center()) {
                        ui.scroll_to_rect(q.expand(60.0), None);
                    }
                }
            });
    }

    /// The last word that had begun at a moment of the finished video, and whether it is still being said.
    fn word_at(&self, d: &Desk, t: Us) -> Option<(usize, bool)> {
        let seg = d.doc.map().at(t)?;
        if seg.take.as_deref() != Some(&self.take) {
            return None;
        }
        let src = seg.to_source(t);
        let w = &d.p().take(&self.take)?.transcript.as_ref()?.words;
        let i = w.partition_point(|w| w.start <= src).checked_sub(1)?;
        Some((i, src < w[i].end + 400 * MS))
    }
    fn place(&self, word: usize) -> Option<Rect> {
        let l = self.laid.iter().rev().find(|l| {
            l.p.bits
                .iter()
                .any(|b| matches!(b.what, What::Word(i) if i <= word))
        })?;
        let b = l.p.bits.iter().find(|b| b.what == What::Word(word))?;
        let r = spots(&l.galley, &b.at, &l.p.text).into_iter().next()?;
        Some(r.translate(vec2(0.0, l.y)))
    }
    fn find(&self, p: egui::Pos2) -> Option<What> {
        let i = self.laid.partition_point(|l| l.y <= p.y).checked_sub(1)?;
        let l = &self.laid[i];
        let q = pos2(p.x, p.y - l.y);
        l.p.bits
            .iter()
            .find(|b| {
                spots(&l.galley, &b.at, &l.p.text)
                    .iter()
                    .any(|r| r.expand2(vec2(2.2, 2.0)).contains(q))
            })
            .map(|b| b.what.clone())
    }

    fn point(&mut self, ui: &Ui, d: &mut Desk, resp: &egui::Response, rect: Rect) {
        // Computed before anything moves.
        let find = |p: Option<egui::Pos2>| p.and_then(|p| self.find(p - rect.min.to_vec2()));
        let pressed = find(ui.input(|i| i.pointer.press_origin()));
        let under = find(resp.interact_pointer_pos());
        if resp.drag_started() {
            if let Some(What::Word(i)) = pressed {
                self.pick = Some((i, i));
                self.dragging = true;
                self.fix = None;
            }
        }
        if self.dragging {
            if let Some(What::Word(i)) = under.clone() {
                if let Some(p) = &mut self.pick {
                    p.1 = i;
                }
            }
            if !ui.input(|i| i.pointer.primary_down()) {
                self.dragging = false;
            }
        }
        if resp.clicked() {
            match under.clone() {
                Some(What::Word(i)) => {
                    let shift = ui.input(|i| i.modifiers.shift);
                    self.pick = match self.pick {
                        Some((a, _)) if shift => Some((a, i)),
                        _ => Some((i, i)),
                    };
                    d.sel = Sel::None;
                    let start = d
                        .p()
                        .take(&self.take)
                        .and_then(|t| t.transcript.as_ref())
                        .and_then(|t| t.words.get(i))
                        .map(|w| w.start);
                    let at = start.and_then(|s| d.doc.map().source_to_timeline_or_next(&self.take, s + 1));
                    if let (Some(at), false) = (at, shift) {
                        d.go(at);
                    }
                }
                Some(What::Pause(r)) => d.restore(&self.take.clone(), r),
                None => {
                    self.pick = None;
                    self.fix = None;
                }
            }
        }
        if resp.double_clicked() {
            if let Some(What::Word(i)) = under.clone() {
                let text = d
                    .p()
                    .take(&self.take)
                    .and_then(|t| t.transcript.as_ref())
                    .and_then(|t| t.words.get(i))
                    .map(|w| w.text.clone());
                if let Some(text) = text {
                    self.fix = Some((i, text, true));
                }
            }
        }
    }

    /// The little field over a word.
    fn correct(&mut self, ui: &mut Ui, d: &mut Desk, rect: Rect, words: usize) {
        let Some((i, mut text, first)) = self.fix.take() else {
            return;
        };
        let Some(at) = self.place(i).filter(|_| i < words) else {
            return;
        };
        let at = at.translate(rect.min.to_vec2());
        let w = (at.width() + 60.0).clamp(130.0, 230.0);
        let left = at.left().min(rect.right() - w).max(rect.left());
        let r = Rect::from_min_size(pos2(left - 4.0, at.top() - 5.0), vec2(w, at.height() + 10.0));
        let mut c = ui.new_child(UiBuilder::new().max_rect(r));
        c.painter().rect(
            r,
            7,
            Tokens::BG2,
            Stroke::new(1.5, Tokens::FOCUS),
            egui::StrokeKind::Outside,
        );
        let resp = c.add(
            egui::TextEdit::singleline(&mut text)
                .id(UiId::unique("fix-word"))
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::symmetric(8, 6))
                .desired_width(w - 16.0),
        );
        resp.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, t(K::CorrectWord)));
        if first {
            resp.request_focus();
        }
        let (enter, escape) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
        if escape {
            return;
        }
        if enter || (!first && resp.lost_focus()) {
            let new = text.trim();
            let old = d
                .p()
                .take(&self.take)
                .and_then(|t| t.transcript.as_ref())
                .and_then(|t| t.words.get(i))
                .map(|w| w.text.clone());
            if !new.is_empty() && old.as_deref() != Some(new) {
                d.doc.op(EditOp::SetWord {
                    take: self.take.clone(),
                    index: i,
                    text: new.into(),
                });
            }
            return;
        }
        self.fix = Some((i, text, false));
    }

    fn keys(&mut self, ui: &Ui, d: &mut Desk) {
        if self.fix.is_some() || !kit::keys_free(ui) {
            return;
        }
        let Some(r) = self.chosen() else { return };
        let words = d
            .p()
            .take(&self.take)
            .and_then(|t| t.transcript.as_ref())
            .map_or(0, |t| t.words.len());
        if r.end > words {
            self.pick = None;
            return;
        }
        if d.sel != Sel::None || d.range.is_some() {
            // The keys belong to what was chosen last, and that is on the timeline.
            self.pick = None;
            return;
        }
        if kit::pressed(ui, Modifiers::NONE, Key::Delete) || kit::pressed(ui, Modifiers::NONE, Key::Backspace)
        {
            self.cut(d, r);
            return;
        }
        if kit::pressed(ui, Modifiers::NONE, Key::Enter) && r.len() == 1 {
            let text = d
                .p()
                .take(&self.take)
                .and_then(|t| t.transcript.as_ref())
                .map(|t| t.words[r.start].text.clone());
            self.fix = text.map(|t| (r.start, t, true));
            return;
        }
        if kit::pressed(ui, Modifiers::NONE, Key::Escape) {
            self.pick = None;
        }
        if let Some((_, b)) = &mut self.pick {
            if kit::pressed(ui, Modifiers::SHIFT, Key::ArrowRight) {
                *b = (*b + 1).min(words - 1);
            }
            if kit::pressed(ui, Modifiers::SHIFT, Key::ArrowLeft) {
                *b = b.saturating_sub(1);
            }
        }
    }
}

/// Where a piece of the text landed: one rectangle per line it touches.
fn spots(g: &Galley, at: &Range<usize>, text: &str) -> Vec<Rect> {
    let count = |b: usize| text.get(..b).map_or(0, |s| s.chars().count());
    let (from, to) = (count(at.start), count(at.end));
    let mut out = vec![];
    let mut n = 0;
    for row in &g.rows {
        let len = row.row.glyphs.len();
        let (a, b) = (from.max(n), to.min(n + len));
        if a < b {
            let x0 = row.pos.x + row.row.glyphs[a - n].pos.x;
            let last = &row.row.glyphs[b - n - 1];
            let x1 = row.pos.x + last.pos.x + last.advance_width;
            out.push(Rect::from_min_max(
                pos2(x0, row.pos.y + 1.0),
                pos2(x1, row.pos.y + row.row.size.y - 1.0),
            ));
        }
        n += len + usize::from(row.ends_with_newline);
        if n >= to {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use takeo_core::time::SEC;

    fn project() -> Project {
        let w = |s: &str, a: Us, b: Us| Word::new(s, a * 100 * MS, b * 100 * MS);
        let take = Take {
            id: "a".into(),
            duration: 20 * SEC,
            transcript: Some(Transcript {
                lang: "pt".into(),
                words: vec![
                    w("Então,", 0, 5),
                    w("é", 6, 9),
                    w("vamos", 40, 45),
                    w("lá.", 46, 50),
                ],
            }),
            ..Default::default()
        };
        let mut p = Project::from_take("x", take);
        p.clips[0].cuts = vec![
            Cut::new(550 * MS, 900 * MS, CutReason::Filler),
            Cut::new(1100 * MS, 3800 * MS, CutReason::Silence),
        ];
        p
    }

    #[test]
    fn cut_words_and_pauses_stay_visible_in_place() {
        let _turn = crate::fake::speak(crate::i18n::Lang::PtBr);
        let p = project();
        let q = paragraphs(&p, &p.takes[0]);
        assert_eq!(q.len(), 1);
        let kinds: Vec<_> = q[0].bits.iter().zip(&q[0].fates).collect();
        assert_eq!(kinds.len(), 5);
        assert_eq!(*kinds[0].1, Fate::Kept);
        assert_eq!(*kinds[1].1, Fate::Cut(CutReason::Filler));
        assert!(matches!(kinds[2].0.what, What::Pause(_)));
        assert_eq!(&q[0].text[q[0].bits[3].at.clone()], "vamos");
        assert!(
            q[0].text.contains("2,7"),
            "the length of what was taken out, not of the pause: {}",
            q[0].text
        );
    }
    #[test]
    fn a_restored_word_is_no_longer_struck() {
        let mut p = project();
        p.clips[0].cuts[0].dismissed = true;
        let q = paragraphs(&p, &p.takes[0]);
        assert_eq!(q[0].fates[1], Fate::Kept);
    }

    #[test]
    fn many_cuts_say_the_same_as_looking_at_each_one() {
        // Overlapping, contained, out of order and brought back, over words of every size.
        let mut p = project();
        let t = p.takes[0].transcript.as_mut().unwrap();
        t.words = (0..900)
            .map(|i| Word::new("oi", i * 300 * MS, i * 300 * MS + (40 + i * 37 % 240) * MS))
            .collect();
        p.clips = [(0, 120), (120, 200)]
            .map(|(a, b)| Clip::take("a", a * SEC, b * SEC))
            .to_vec();
        for (i, c) in p.clips.iter_mut().enumerate() {
            c.cuts = (0..150)
                .map(|k| {
                    let at = c.range.start + (k * 7919 % 790) * 100 * MS;
                    let mut cut = Cut::new(at, at + (1 + k * 31 % 40) * 90 * MS, CutReason::Manual);
                    cut.dismissed = k % 5 == i as i64;
                    cut
                })
                .collect();
        }
        let words = &p.takes[0].transcript.as_ref().unwrap().words;
        let mut seen = 0;
        for q in paragraphs(&p, &p.takes[0]) {
            for (b, fate) in q.bits.iter().zip(&q.fates) {
                let What::Word(i) = b.what else { continue };
                let mid = (words[i].start + words[i].end) / 2;
                let clip = p.clips.iter().find(|c| c.range.contains(mid));
                let gone = |c: &Clip| c.cuts.iter().any(|k| !k.dismissed && k.range.contains(mid));
                let expected = match clip {
                    None => Fate::Gone,
                    Some(c) if gone(c) => Fate::Cut(CutReason::Manual),
                    Some(_) => Fate::Kept,
                };
                assert_eq!(*fate, expected, "word {i}");
                seen += 1;
            }
        }
        assert_eq!(seen, words.len());
    }
}
