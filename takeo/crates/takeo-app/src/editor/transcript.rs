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
use takeo_core::timeline::Segment;

/// A pause that was cut is worth showing from this length on.
const SHOW_PAUSE: Us = 500 * MS;
const SIZE: f32 = 14.5;
/// From this width on the buttons for a word have their names on them.
const ROOMY: f32 = 264.0;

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
    /// How far down the text is, and the word it is on its way to.
    y: f32,
    to: Option<usize>,
    /// While the width changes: the word that was the first one in sight, and how far it was from the top.
    held: Option<(usize, f32)>,
    playing: bool,
    /// The person took the text somewhere else while the video played, and it stays there.
    away: bool,
    /// What plays does not move it before this time: the second click of a double one has to find the same word.
    still: f64,
    /// What is left of a flick on the touch pad no longer counts.
    spent: bool,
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
    /// A word is being typed over. Escape takes the focus from the field before anyone hears of the key.
    pub fn typing(&self, ui: &Ui) -> bool {
        self.fix.is_some() && ui.memory(|m| m.had_focus_last_frame(field()))
    }
    /// What was typed over a word is kept, whatever comes next.
    pub fn keep(&mut self, d: &mut Desk) {
        if let Some((i, text, _)) = self.fix.take() {
            self.set(d, i, &text);
        }
    }
    /// The text is not on the screen. Whoever comes back to it looks for what has played meanwhile.
    pub fn unseen(&mut self, d: &mut Desk) {
        self.keep(d);
        d.taken |= d.playing;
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
        // Follows the needle from one recording to the next, once whoever types over a word is done with it.
        let known = |id: &Id| spoken.iter().any(|s| s.0 == *id);
        let here = d.doc.map().at(d.playhead).and_then(|s| s.take.clone());
        let take = here
            .filter(|id| known(id) && self.fix.is_none())
            .or_else(|| Some(self.take.clone()).filter(known))
            .unwrap_or_else(|| spoken[0].0.clone());
        if take != self.take {
            // Another text, from its beginning to where the needle is.
            *self = Self {
                take,
                playing: self.playing,
                ..Default::default()
            };
            d.taken = true;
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
        // The same place for whatever is in it: what grew with the choice of a word would move the text.
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), kit::ROW), Sense::hover());
        let ui = &mut ui.new_child(
            UiBuilder::new()
                .max_rect(row)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        let Some(r) = self.chosen().filter(|r| r.end <= tr.words.len()) else {
            kit::note(ui, t(K::TranscriptHint));
            return;
        };
        ui.spacing_mut().item_spacing.x = 6.0;
        let button = |ui: &mut Ui, icon: &str, name: &str| {
            if row.width() >= ROOMY {
                return ui.button(format!("{icon}  {name}"));
            }
            let b = ui.button(icon);
            b.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
            b.on_hover_text(name)
        };
        if button(ui, ic::SCISSORS, t(K::CutWord)).clicked() {
            self.cut(d, r);
            return;
        }
        if ui.button(t(K::Restore)).clicked() {
            let span = TimeRange::new(tr.words[r.start].start, tr.words[r.end - 1].end);
            d.restore(&take.id, span);
            self.pick = None;
            return;
        }
        // With the word already open it is one more way of being done with it.
        let open = self.fix.is_some();
        if r.len() == 1 && button(ui, ic::PENCIL_SIMPLE, t(K::Correct)).clicked() && !open {
            self.fix = Some((r.start, tr.words[r.start].text.clone(), true));
        }
    }

    fn cut(&mut self, d: &mut Desk, r: Range<usize>) {
        let n = r.len();
        if d.doc.op(EditOp::CutWords {
            take: self.take.clone(),
            words: r.collect(),
        }) {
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

    fn lay_out(&mut self, ui: &Ui, d: &Desk, width: f32, h: f32) {
        let key = (d.doc.track_rev(), width.round() as u32, self.take.clone());
        if self.key == key {
            return;
        }
        let Some(take) = d.p().take(&self.take) else {
            return;
        };
        let same_width = self.key.1 == key.1 && self.key.2 == key.2;
        self.held = self.held.or_else(|| self.first());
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
        // Longer or shorter lines, or something else further up: what is being read stays where it is.
        if let Some((word, below)) = self.held {
            let top = self.place(word).map_or(self.y, |q| q.top() - below);
            self.y = top.clamp(0.0, (y - h).max(0.0));
        }
    }
    /// The first word in sight, and how far it is from the top.
    fn first(&self) -> Option<(usize, f32)> {
        let from = self.laid.partition_point(|l| l.y <= self.y).saturating_sub(1);
        let words = self.laid[from..].iter().flat_map(|l| &l.p.bits);
        words
            .filter_map(|b| match b.what {
                What::Word(i) => Some((i, self.place(i)?)),
                What::Pause(_) => None,
            })
            .find(|(_, q)| q.bottom() > self.y)
            .map(|(i, q)| (i, q.top() - self.y))
    }
    /// How far down the text has to be for a word to be in sight: the least that does it, with some of what is around.
    fn aim(&self, word: usize, h: f32) -> f32 {
        let end = (self.height - h).max(0.0);
        let to = |q: Rect| {
            self.y
                .max(q.bottom() + 60.0 - h)
                .min(q.top() - 60.0)
                .clamp(0.0, end)
        };
        self.place(word).map_or(self.y, to)
    }
    /// Takes the text to the needle when the person took it somewhere, and along with what plays.
    fn follow(&mut self, ui: &Ui, d: &mut Desk, now: Option<usize>, area: Rect) {
        let begins = d.playing && !self.playing;
        self.playing = d.playing;
        if begins || d.taken {
            self.away = false;
            self.spent = true;
        }
        let h = area.height();
        // A chosen word may have left the screen before its field opens, as it does while the video plays.
        if let Some((word, _, true)) = self.fix {
            self.to = Some(word);
        }
        // It waits for whoever is typing over a word.
        if self.fix.is_none() && (d.taken || ui.input(|i| i.time) >= self.still) {
            let taken = std::mem::take(&mut d.taken);
            if let Some(word) = now.filter(|_| taken || d.playing) {
                let rest = self.to.map_or(self.y, |w| self.aim(w, h));
                let at = self.place(word).map_or(rest, |q| q.center().y) - rest;
                if (30.0..=h - 30.0).contains(&at) {
                    self.away = false;
                } else if !self.away {
                    self.to = Some(word);
                }
            }
        }
        // Not with `scroll_to_rect`: asked again on the way, as a needle being dragged does, it stops somewhere else.
        if let Some(to) = self.to.map(|w| self.aim(w, h)) {
            self.held = None;
            let left = (to - self.y) * (-20.0 * ui.input(|i| i.stable_dt)).exp();
            if left.abs() > 0.5 {
                self.y = to - left;
                ui.ctx().request_repaint();
            } else {
                self.y = to;
                self.to = None;
            }
        }
        // On a Mac a flick goes on for a second or two after the fingers left.
        self.spent &= ui.input(|i| i.scroll_source()) == Some(egui::MouseWheelSource::Momentum);
        if self.spent && ui.rect_contains_pointer(area) {
            ui.input_mut(|i| i.smooth_scroll_delta = egui::Vec2::ZERO);
        }
    }

    fn words(&mut self, ui: &mut Ui, d: &mut Desk) {
        let place = ui.available_rect_before_wrap();
        let width = place.width() - 10.0;
        self.lay_out(ui, d, width, place.height());
        let now = self.word_at(d, d.playhead);
        self.follow(ui, d, now.map(|n| n.0), place);

        // It would spring back by itself from an edge that is somewhere else by now, and the text goes where `y` says.
        ui.spacing_mut().scroll.kinetic.rubber_band = false;
        let area = egui::ScrollArea::vertical()
            .id_salt("transcript")
            .auto_shrink(false)
            .vertical_scroll_offset(self.y);
        let out = area.show(ui, |ui| {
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
                return false;
            };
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
            resp.is_pointer_button_down_on()
        });
        let y = out.state.unclamped_offset().y;
        if out.inner || (y - self.y).abs() > 0.1 {
            self.held = None;
            // The wheel, the bar or a finger; or a field that makes room for itself at the edge.
            let hand = ui.input(|i| i.scroll_source().is_some() || i.pointer.any_down());
            if hand || self.fix.is_none() {
                self.to = None;
                self.away = d.playing;
            }
        }
        self.y = y;
    }

    /// The word to look at for a moment of the finished video: the last one that had begun, or the first one to come.
    /// And whether it is being said.
    fn word_at(&self, d: &Desk, t: Us) -> Option<(usize, bool)> {
        let mine = |s: &&Segment| s.take.as_deref() == Some(&self.take);
        let map = d.doc.map();
        let here = map.at(t).filter(mine);
        // A card says nothing: what comes after it, or else what came before.
        let near = || {
            let next = map.segments.iter().find(|s| mine(s) && s.out.start >= t);
            let last = || Some(map.segments.iter().rfind(mine)?.src.end - 1);
            next.map(|s| s.src.start).or_else(last)
        };
        let src = here.map(|s| s.to_source(t)).or_else(near)?;
        let words = &d.p().take(&self.take)?.transcript.as_ref()?.words;
        let i = words.partition_point(|w| w.start <= src).saturating_sub(1);
        let w = words.get(i)?;
        Some((i, here.is_some() && (w.start..w.end + 400 * MS).contains(&src)))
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
                d.select(Sel::None);
                self.pick = Some((i, i));
                self.dragging = true;
                self.keep(d);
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
        // An open field has just lost the focus with it, and keeps what is in it.
        if resp.clicked() {
            match under.clone() {
                Some(What::Word(i)) => {
                    let shift = ui.input(|i| i.modifiers.shift);
                    self.pick = match self.pick {
                        Some((a, _)) if shift => Some((a, i)),
                        _ => Some((i, i)),
                    };
                    d.select(Sel::None);
                    let start = d
                        .p()
                        .take(&self.take)
                        .and_then(|t| t.transcript.as_ref())
                        .and_then(|t| t.words.get(i))
                        .map(|w| w.start);
                    let at = start.and_then(|s| d.doc.map().source_to_timeline_or_next(&self.take, s + 1));
                    if let (Some(at), false) = (at, shift) {
                        d.show(at);
                        // The word is in sight. What is said after it is followed again, and not at once.
                        self.away = false;
                        self.still = ui.input(|i| i.time) + 0.4;
                    }
                }
                Some(What::Pause(r)) => d.restore(&self.take.clone(), r),
                None => self.pick = None,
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
                .id(field())
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::symmetric(8, 6))
                .desired_width(w - 16.0),
        );
        resp.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, t(K::CorrectWord)));
        if first {
            resp.request_focus();
        }
        // Used up: they also mean something for the word that is chosen, and Enter would open this again.
        let [enter, escape] = [Key::Enter, Key::Escape].map(|k| kit::pressed(ui, Modifiers::NONE, k));
        if escape {
            return;
        }
        self.fix = Some((i, text, false));
        if enter || (!first && !resp.has_focus()) {
            self.keep(d);
        }
    }
    /// What was typed over a word of the recording shown.
    fn set(&self, d: &mut Desk, i: usize, text: &str) {
        let new = text.trim();
        let old = d
            .p()
            .take(&self.take)
            .and_then(|t| t.transcript.as_ref())
            .and_then(|t| t.words.get(i))
            .map(|w| w.text.clone());
        if !new.is_empty() && old.is_some_and(|w| w != new) {
            d.doc.op(EditOp::SetWord {
                take: self.take.clone(),
                index: i,
                text: new.into(),
            });
        }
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

/// Where a word is typed over.
fn field() -> UiId {
    UiId::unique("fix-word")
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

    // ------------------------------------------------------------------------- the text and the needle

    /// The panel alone.
    struct Page {
        panel: TranscriptPanel,
        desk: Desk,
    }
    type Book = egui_kittest::Harness<'static, Page>;
    const LONG: Us = 1800 * SEC;
    const CARD: Us = 3 * SEC;

    /// Two recordings of half an hour between two cards. Each one begins with two seconds of silence, and has twenty
    /// more in every minute.
    fn book() -> Book {
        let take = |id: &str| {
            let word = |i: Us| {
                Word::new(
                    &format!("{id}{i}"),
                    (4 + i) * 500 * MS,
                    (4 + i) * 500 * MS + 400 * MS,
                )
            };
            Take {
                id: id.into(),
                duration: LONG,
                transcript: Some(Transcript {
                    lang: "pt".into(),
                    words: (0..3590).filter(|i| i % 120 < 80).map(word).collect(),
                }),
                ..Default::default()
            }
        };
        let card = || Clip::card(Card::default(), CARD);
        let p = Project {
            takes: vec![take("a"), take("b")],
            clips: vec![card(), Clip::take("a", 0, LONG), Clip::take("b", 0, LONG), card()],
            ..Default::default()
        };
        on(p)
    }
    fn on(p: Project) -> Book {
        let dir = takeo_engine::ProjectDir { dir: "/none".into() };
        let doc = super::super::doc::Doc::new(Arc::new(super::super::engine::Native), dir, p);
        let page = Page {
            panel: TranscriptPanel::default(),
            desk: Desk::new(doc),
        };
        egui_kittest::Harness::builder()
            .with_size(vec2(340.0, 430.0))
            .with_step_dt(1.0 / 60.0)
            .with_context_setup(crate::theme::install)
            .build_ui_state(|ui, s: &mut Page| s.panel.ui(ui, &mut s.desk), page)
    }
    /// Where the first line of the text is, seen or not.
    fn top(h: &Book) -> f32 {
        use egui_kittest::kittest::Queryable;
        let all = h.state().panel.laid.iter();
        let mut seen = all.filter_map(|l| Some(h.query_by_label(l.p.text.trim())?.rect().top() - l.y));
        seen.next().expect("no text")
    }
    /// Where a word is, seen or not.
    fn spot(h: &Book, word: usize) -> egui::Pos2 {
        h.state().panel.place(word).unwrap().center() + vec2(8.0, top(h))
    }
    /// Whether a word can be read once nothing moves.
    fn read(h: &mut Book, word: usize) -> bool {
        h.run_steps(60);
        let y = top(h);
        h.run_steps(3);
        assert_eq!(top(h), y, "the text still moves");
        (60.0..420.0).contains(&spot(h, word).y)
    }
    /// The last word that had begun when a recording was at this moment.
    fn last(at: Us) -> usize {
        let i = (at / (500 * MS) - 4).max(0) as usize;
        i / 120 * 80 + (i % 120).min(79)
    }
    fn wheel(h: &mut Book, y: f32) {
        h.hover_at(pos2(170.0, 250.0));
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            source: egui::MouseWheelSource::Wheel,
            delta: vec2(0.0, y),
            phase: egui::TouchPhase::Move,
            modifiers: Modifiers::NONE,
        });
        h.run_steps(30);
    }
    /// What is left of a flick on the touch pad of a Mac: `n` passes of it, slower and slower.
    fn flick(h: &mut Book, from: f32, n: usize) {
        for i in 0..n {
            h.event(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                source: egui::MouseWheelSource::Momentum,
                delta: vec2(0.0, from * 0.97f32.powi(i as i32)),
                phase: egui::TouchPhase::Move,
                modifiers: Modifiers::NONE,
            });
            h.step();
        }
    }
    fn click(h: &mut Book, at: egui::Pos2) {
        h.drag_at(at);
        h.drop_at(at);
        h.run_steps(5);
    }
    fn play(h: &mut Book, for_: Us) {
        for _ in 0..for_ * 60 / SEC {
            h.state_mut().desk.playhead += SEC / 60;
            h.step();
        }
    }

    /// A press on the ruler comes with a slip of the hand more often than not.
    #[test]
    fn a_needle_that_does_not_stand_still_is_followed_all_the_same() {
        let mut h = book();
        for far in [300, 1500, 90, 1600, 1100, 400] {
            for wait in [1, 3, 6, 9, 14] {
                let at = far * SEC + wait as Us * 7 * SEC;
                h.state_mut().desk.go(CARD + at);
                h.run_steps(wait);
                h.state_mut().desk.go(CARD + at + 3 * SEC);
                assert!(read(&mut h, last(at + 3 * SEC)), "{far} {wait}");
                // There and back, the way that takes the word out of sight and the one that has not yet.
                for by in [700, 90] {
                    h.state_mut().desk.go(CARD + (at + by * SEC) % LONG);
                    h.run_steps(wait);
                    h.state_mut().desk.go(CARD + at);
                    assert!(read(&mut h, last(at)), "{far} {wait} and back from {by}");
                }
            }
        }
    }

    #[test]
    fn the_text_begins_and_ends_with_the_video() {
        let mut h = book();
        let words = |h: &Book, take: usize| {
            h.state().desk.p().takes[take]
                .transcript
                .clone()
                .unwrap()
                .words
                .len()
        };
        let begins = top(&h);
        h.state_mut().desk.go(CARD + 900 * SEC);
        assert!(read(&mut h, last(900 * SEC)));
        // On the card that opens it, and in the silence before the first word.
        for at in [0, CARD + SEC] {
            h.state_mut().desk.go(CARD + 900 * SEC);
            h.run_steps(60);
            h.state_mut().desk.go(at);
            assert!(read(&mut h, 0));
            assert_eq!(top(&h), begins);
        }
        // The same silence in another recording, coming from the end of this one.
        h.state_mut().desk.go(CARD + LONG - SEC);
        let end = words(&h, 0) - 1;
        assert!(read(&mut h, end));
        h.state_mut().desk.go(CARD + LONG + SEC);
        assert!(read(&mut h, 0));
        assert_eq!(h.state().panel.take, "b");
        assert_eq!(top(&h), begins);
        // The card that closes it.
        h.state_mut().desk.go(2 * CARD + 2 * LONG);
        let end = words(&h, 1) - 1;
        assert!(read(&mut h, end));
    }

    /// The needle rests past the last picture when the video has played to its end, and any change takes it back.
    #[test]
    fn what_changes_with_the_needle_at_the_end_does_not_move_the_text() {
        let mut p = book().state().desk.p().clone();
        p.clips.retain(|c| c.take_id() == Some("a"));
        let mut h = on(p);
        let begins = top(&h);
        h.state_mut().desk.go(LONG);
        assert!(read(&mut h, last(LONG)));
        h.state_mut().desk.playhead = LONG;
        wheel(&mut h, 50_000.0);
        assert_eq!(top(&h), begins);
        assert!(h.state_mut().desk.doc.op(EditOp::SetWord {
            take: "a".into(),
            index: 3,
            text: "outra".into(),
        }));
        h.state_mut().desk.tidy();
        assert_eq!(h.state().desk.playhead, LONG - 1);
        h.run_steps(60);
        assert_eq!(top(&h), begins);
        // Not even one that brings the end to it.
        let words = (3000 / 120 * 80..).take(20).collect();
        let take = "a".into();
        assert!(h.state_mut().desk.doc.op(EditOp::CutWords { take, words }));
        h.state_mut().desk.tidy();
        assert!(h.state().desk.playhead < LONG - SEC);
        h.run_steps(60);
        assert_eq!(top(&h), begins);
    }

    #[test]
    fn the_text_follows_what_plays_until_a_hand_takes_it_somewhere_else() {
        let mut h = book();
        h.state_mut().desk.go(CARD + 600 * SEC);
        h.state_mut().desk.playing = true;
        assert!(read(&mut h, last(600 * SEC)));
        // Words, twenty seconds of silence and words again: always in sight, and little by little.
        let mut before = top(&h);
        for s in 601..=680 {
            play(&mut h, SEC);
            let (y, at) = (top(&h), spot(&h, last(s * SEC)).y);
            assert!((60.0..420.0).contains(&at), "second {s}: {at}");
            assert!(before - y < 80.0 && before >= y, "second {s}: {before} {y}");
            before = y;
        }
        // Both while someone speaks and in the silence, whoever goes to read something else stays there.
        for from in [680, 706] {
            h.state_mut().desk.go(CARD + from * SEC);
            assert!(read(&mut h, last(from * SEC)));
            wheel(&mut h, 900.0);
            let away = top(&h);
            assert!(away > before + 700.0);
            play(&mut h, 5 * SEC);
            assert_eq!(top(&h), away, "from {from}");
        }
        // Until the words that are said are in sight again,
        wheel(&mut h, -900.0);
        play(&mut h, 60 * SEC);
        let now = |h: &Book| last(h.state().desk.playhead - CARD);
        assert!((60.0..420.0).contains(&spot(&h, now(&h)).y));
        // or the needle is taken somewhere,
        wheel(&mut h, 900.0);
        let to = h.state().desk.playhead - 5 * SEC;
        h.state_mut().desk.go(to);
        let word = now(&h);
        assert!(read(&mut h, word));
        // or it begins to play again.
        wheel(&mut h, 900.0);
        play(&mut h, SEC);
        assert!(!(60.0..420.0).contains(&spot(&h, now(&h)).y));
        h.state_mut().desk.playing = false;
        h.run_steps(5);
        assert!(!(60.0..420.0).contains(&spot(&h, now(&h)).y));
        h.state_mut().desk.playing = true;
        play(&mut h, SEC);
        assert!((60.0..420.0).contains(&spot(&h, now(&h)).y));
    }

    /// An animation that the AI took a while to make puts the needle where it can be seen.
    #[test]
    fn what_shows_something_new_does_not_move_the_text() {
        let mut h = book();
        h.state_mut().desk.go(CARD + 300 * SEC);
        assert!(read(&mut h, last(300 * SEC)));
        wheel(&mut h, -3000.0);
        let away = top(&h);
        let before = h.state().desk.playhead;
        let callout = OverlayKind::Redact {
            rect: takeo_core::geom::Rect::UNIT,
            mode: Default::default(),
        };
        h.state_mut().desk.add_overlay(callout, Space::Canvas, 5 * SEC);
        assert!(h.state().desk.playhead > before);
        h.run_steps(60);
        assert_eq!(top(&h), away);
        // A card, which goes to where the recording begins, and what is cut on the timeline.
        super::super::add::add_card_here(&mut h.state_mut().desk);
        h.run_steps(60);
        let there = h.state().desk.playhead;
        assert!(there < before);
        assert_eq!(top(&h), away);
        h.state_mut().desk.range = Some(TimeRange::new(1500 * SEC, 1503 * SEC));
        h.state_mut().desk.delete();
        h.run_steps(60);
        assert!(h.state().desk.playhead > there);
        assert_eq!(top(&h), away);
        // It is not forgotten that the needle was taken somewhere before.
        h.state_mut().desk.go(CARD + 1200 * SEC);
        let callout = h.state().desk.p().overlays[0].kind.clone();
        h.state_mut().desk.add_overlay(callout, Space::Canvas, 5 * SEC);
        assert!(read(&mut h, last(1200 * SEC)));
        // Another recording has another text, and nobody was reading that one: it opens where the needle is.
        h.state_mut().desk.show(CARD + LONG + 600 * SEC);
        assert!(read(&mut h, last(600 * SEC)));
        assert_eq!(h.state().panel.take, "b");
    }

    fn word(h: &Book, take: usize, i: usize) -> String {
        let all = &h.state().desk.p().takes[take].transcript.as_ref().unwrap().words;
        all[i].text.clone()
    }
    fn type_over(h: &mut Book, word: usize, text: &str) {
        let at = spot(h, word);
        for _ in 0..2 {
            h.drag_at(at);
            h.drop_at(at);
            h.run_steps(1);
        }
        h.run_steps(3);
        assert_eq!(h.state().panel.fix.as_ref().map(|f| f.0), Some(word));
        h.key_press_modifiers(Modifiers::COMMAND, Key::A);
        h.event(egui::Event::Text(text.into()));
        h.run_steps(3);
    }

    #[test]
    fn the_text_waits_for_whoever_types_over_a_word() {
        let mut h = book();
        h.state_mut().desk.playing = true;
        h.run_steps(3);
        type_over(&mut h, 5, "certo");
        let still = top(&h);
        play(&mut h, 100 * SEC);
        assert_eq!(top(&h), still);
        h.key_press(Key::Enter);
        play(&mut h, SEC);
        assert_eq!(h.state().panel.fix, None);
        assert_eq!(word(&h, 0, 5), "certo");
        let now = last(h.state().desk.playhead - CARD);
        assert!((60.0..420.0).contains(&spot(&h, now).y));
        // The same for a needle taken somewhere else with the word still open: it goes when the word is done.
        h.state_mut().desk.playing = false;
        h.state_mut().desk.go(CARD);
        assert!(read(&mut h, 0));
        type_over(&mut h, 7, "outro");
        h.state_mut().desk.go(CARD + 900 * SEC);
        h.run_steps(30);
        assert_eq!(top(&h), still);
        h.key_press(Key::Enter);
        assert!(read(&mut h, last(900 * SEC)));
        assert_eq!(word(&h, 0, 7), "outro");
        // Enter opens the field of the chosen word, which by now is out of sight. The text goes there, also when the
        // letters come before it arrives, and with the word done it goes on with what plays.
        h.state_mut().desk.playing = true;
        let chosen = last(900 * SEC);
        let said = word(&h, 0, chosen);
        let at = spot(&h, chosen);
        h.drag_at(at);
        h.drop_at(at);
        play(&mut h, 200 * SEC);
        assert!(spot(&h, chosen).y < 0.0);
        h.key_press(Key::Enter);
        h.step();
        h.event(egui::Event::Text("fim".into()));
        assert!(read(&mut h, chosen));
        h.key_press(Key::Enter);
        play(&mut h, SEC);
        assert_eq!(word(&h, 0, chosen), said + "fim");
        let now = last(h.state().desk.playhead - CARD);
        assert!(read(&mut h, now));
        // Whoever goes to read something else with a word open stays there when it is done.
        let bar = |h: &mut Book| {
            let x = 340.0 - 8.0 - 3.0;
            h.hover_at(pos2(x, 200.0));
            h.run_steps(3);
            h.drag_at(pos2(x, 200.0));
            h.run_steps(2);
            h.hover_at(pos2(x, 330.0));
            h.run_steps(2);
            h.drop_at(pos2(x, 330.0));
        };
        for by_the_bar in [false, true] {
            let to = h.state().desk.playhead;
            h.state_mut().desk.go(to);
            let now = last(to - CARD);
            assert!(read(&mut h, now));
            type_over(&mut h, now, "certo");
            let before = top(&h);
            if by_the_bar {
                bar(&mut h);
            } else {
                wheel(&mut h, 900.0);
            }
            let there = top(&h);
            assert!((there - before).abs() > 500.0);
            h.key_press(Key::Enter);
            play(&mut h, 3 * SEC);
            assert_eq!(word(&h, 0, now), "certo");
            assert_eq!(top(&h), there, "by the bar: {by_the_bar}");
        }
    }

    /// The text makes room for a field at the edge of what is in sight. No hand took it anywhere: with the word done it
    /// goes on with what plays.
    #[test]
    fn a_field_at_the_edge_is_not_a_hand_that_takes_the_text_away() {
        let mut h = book();
        h.state_mut().desk.go(CARD + 600 * SEC);
        h.state_mut().desk.playing = true;
        assert!(read(&mut h, last(600 * SEC)));
        let edge = (0..2400).find(|i| spot(&h, *i).y > 48.0).unwrap();
        let before = top(&h);
        type_over(&mut h, edge, "certo");
        assert_ne!(top(&h), before);
        play(&mut h, 100 * SEC);
        h.key_press(Key::Enter);
        play(&mut h, SEC);
        assert_eq!(word(&h, 0, edge), "certo");
        let now = last(h.state().desk.playhead - CARD);
        assert!(read(&mut h, now));
    }

    #[test]
    fn a_click_anywhere_keeps_what_was_typed() {
        use egui_kittest::kittest::Queryable;
        let _turn = crate::fake::speak(crate::i18n::Lang::PtBr);
        type Way = (&'static str, fn(&mut Book));
        let ways: [Way; 5] = [
            ("another word", |h| {
                let at = spot(h, 25);
                click(h, at);
            }),
            ("words chosen by dragging", |h| {
                let (a, b) = (spot(h, 25), spot(h, 27));
                h.drag_at(a);
                h.run_steps(2);
                h.hover_at(b);
                h.run_steps(2);
                h.drop_at(b);
                h.run_steps(5);
                assert!(h.state().panel.chosen().unwrap().len() > 1);
            }),
            ("between two paragraphs", |h| {
                let y = h.state().panel.laid[1].y - 7.0 + top(h);
                click(h, pos2(200.0, y));
            }),
            ("beyond the end of a line", |h| {
                let row = h.state().panel.laid[0].galley.rows[3].clone();
                let end = row.pos + vec2(row.row.size.x + 6.0, 12.0);
                click(h, pos2(8.0 + end.x, top(h) + end.y));
            }),
            ("the button that opens it", |h| {
                let name = format!("{}  {}", ic::PENCIL_SIMPLE, t(K::Correct));
                let at = h.get_by_label(&name).rect().center();
                click(h, at);
            }),
        ];
        for (name, way) in ways {
            let mut h = book();
            type_over(&mut h, 5, "certo");
            way(&mut h);
            assert_eq!(h.state().panel.fix, None, "{name}");
            assert_eq!(word(&h, 0, 5), "certo", "{name}");
        }
    }

    /// A lesson with two minutes of another recording in the middle. Their text is short, and the place to go to in the
    /// next one is further down than it ever was.
    #[test]
    fn another_recording_opens_where_the_needle_is() {
        let (half, short) = (900 * SEC, 120 * SEC);
        let mut p = book().state().desk.p().clone();
        p.takes[1].duration = short;
        let words = &mut p.takes[1].transcript.as_mut().unwrap().words;
        words.retain(|w| w.end <= short);
        p.clips = vec![
            Clip::take("a", 0, half),
            Clip::take("b", 0, short),
            Clip::take("a", half, LONG),
        ];
        for plays in [false, true] {
            let mut h = on(p.clone());
            h.state_mut().desk.go(half + short - 5 * SEC);
            h.run_steps(60);
            assert_eq!(h.state().panel.take, "b");
            if plays {
                h.state_mut().desk.playing = true;
                play(&mut h, 25 * SEC);
            } else {
                h.state_mut().desk.go(half + short + 20 * SEC);
            }
            assert!(read(&mut h, last(half + 20 * SEC)), "plays: {plays}");
            assert_eq!(h.state().panel.take, "a");
        }
    }

    /// Asking for one more picture for ever keeps the processor and the fan busy.
    #[test]
    fn a_text_that_does_not_move_asks_for_nothing() {
        let idle = |h: &mut Book, what: &str| {
            h.run_steps(90);
            let all = h.output().viewport_output.values();
            let soon = all.map(|v| v.repaint_delay).min().unwrap();
            assert!(soon >= std::time::Duration::from_secs(1), "{what}: {soon:?}");
        };
        let mut h = book();
        let end = 2 * CARD + 2 * LONG;
        for at in [0, CARD + 900 * SEC, CARD + LONG - 1, CARD + LONG, end] {
            h.state_mut().desk.go(at);
            idle(&mut h, &format!("the needle at {at}"));
        }
        for by in [900.0, 50_000.0, -90_000.0] {
            wheel(&mut h, by);
            idle(&mut h, &format!("the wheel by {by}"));
        }
        for size in [(300.0, 430.0), (300.0, 700.0), (230.0, 200.0), (420.0, 430.0)] {
            h.set_size(size.into());
            idle(&mut h, &format!("{size:?}"));
        }
    }

    /// The needle goes to another recording while a word is being typed over: the text waits, and so do the letters.
    #[test]
    fn a_word_is_corrected_in_its_own_recording() {
        let mut h = book();
        h.state_mut().desk.playing = true;
        type_over(&mut h, 5, "cer");
        h.state_mut().desk.playhead = CARD + LONG + 5 * SEC;
        h.run_steps(3);
        h.event(egui::Event::Text("to".into()));
        h.run_steps(3);
        assert_eq!(h.state().panel.take, "a");
        // Closed with a click somewhere else.
        h.drag_at(pos2(2.0, 2.0));
        h.drop_at(pos2(2.0, 2.0));
        h.run_steps(10);
        assert_eq!(h.state().panel.take, "b");
        assert_eq!(h.state().panel.fix, None);
        assert_eq!(word(&h, 1, 5), "b5");
        assert_eq!(word(&h, 0, 5), "certo");
        // The recording goes away with a word open.
        h.run_steps(60);
        type_over(&mut h, 5, "nada");
        let mut p = h.state().desk.p().clone();
        p.clips.retain(|c| c.take_id() != Some("b"));
        p.takes.pop();
        h.state_mut().desk.doc.replace(p);
        h.run_steps(10);
        assert_eq!(h.state().panel.take, "a");
        assert_eq!(h.state().panel.fix, None);
        assert_eq!(word(&h, 0, 5), "certo");
    }

    /// The exact time of the pause, or the last picture, comes a little later than the news that it stopped.
    #[test]
    fn a_pause_does_not_move_the_text() {
        for late in 0..3 {
            let mut h = book();
            h.state_mut().desk.go(CARD + 600 * SEC);
            h.state_mut().desk.playing = true;
            h.run_steps(60);
            play(&mut h, SEC);
            wheel(&mut h, 900.0);
            let away = top(&h);
            h.state_mut().desk.playing = false;
            h.run_steps(late);
            h.state_mut().desk.playhead += 14 * MS;
            h.run_steps(60);
            assert_eq!(top(&h), away, "{late}");
        }
    }

    /// What is chosen in another part of the text does not take what plays there, nor the text away from it.
    #[test]
    fn a_cut_does_not_move_the_text() {
        for playing in [true, false] {
            let mut h = book();
            h.state_mut().desk.go(CARD + 600 * SEC);
            h.state_mut().desk.playing = playing;
            h.run_steps(60);
            wheel(&mut h, 900.0);
            let away = top(&h);
            let seen = |h: &Book, y: f32| {
                let p = &h.state().panel;
                (0..2400)
                    .find(|i| p.place(*i).unwrap().top() + top(h) > y)
                    .unwrap()
            };
            let first = seen(&h, 200.0);
            let (a, b) = (spot(&h, first), spot(&h, first + 2));
            h.drag_at(a);
            h.run_steps(2);
            h.hover_at(b);
            h.run_steps(2);
            h.drop_at(b);
            h.run_steps(2);
            h.state_mut().desk.seek = None;
            let at = h.state().desk.playhead;
            h.key_press(Key::Delete);
            h.run_steps(2);
            assert_eq!(h.state().desk.p().clips[1].cuts.len(), 1);
            assert_eq!((h.state().desk.seek, h.state().desk.playhead), (None, at));
            if playing {
                play(&mut h, SEC);
            }
            h.run_steps(60);
            assert_eq!(top(&h), away, "playing: {playing}");
        }
    }

    /// Whole lines at both ends of what is in sight, where a word is not yet comfortable to read.
    #[test]
    fn a_click_on_a_word_goes_on_from_there() {
        for (ahead, low) in [(-900.0, true), (-900.0, false), (900.0, true), (0.0, true)] {
            let mut h = book();
            h.state_mut().desk.go(CARD + 600 * SEC);
            h.state_mut().desk.playing = true;
            assert!(read(&mut h, last(600 * SEC)));
            if ahead != 0.0 {
                wheel(&mut h, ahead);
            }
            let still = top(&h);
            let all: Vec<_> = (0..2400)
                .filter(|i| i % 80 < 70)
                .map(|i| (i, spot(&h, i).y))
                .collect();
            let inside = || all.iter().filter(|(_, y)| (55.0..418.0).contains(y));
            let edge = if low {
                inside().next_back()
            } else {
                inside().next()
            }
            .unwrap()
            .0;
            // Twice, to correct it: it does not run from the pointer, and only makes room for the field.
            type_over(&mut h, edge, "certo");
            assert!((top(&h) - still).abs() < 12.0);
            h.key_press(Key::Enter);
            play(&mut h, SEC);
            assert_eq!(word(&h, 0, edge), "certo");
            h.run_steps(60);
            // Once, to go on from there.
            let at = spot(&h, edge);
            h.drag_at(at);
            h.run_steps(5);
            h.drop_at(at);
            h.run_steps(1);
            let now = |h: &Book| last(h.state().desk.playhead - CARD);
            assert_eq!(now(&h), edge);
            for s in 0..25 {
                play(&mut h, SEC);
                let y = spot(&h, now(&h)).y;
                assert!((60.0..420.0).contains(&y), "{ahead} {low}, second {s}: {y}");
            }
        }
        // With the video stopped it stays as it is.
        let mut h = book();
        wheel(&mut h, -900.0);
        let still = top(&h);
        let all: Vec<_> = (0..2400).map(|i| (i, spot(&h, i).y)).collect();
        let edge = all.iter().rfind(|(_, y)| *y < 418.0).unwrap().0;
        let at = spot(&h, edge);
        h.drag_at(at);
        h.drop_at(at);
        h.run_steps(60);
        assert_ne!(h.state().desk.playhead, 0);
        assert_eq!(top(&h), still);
        // The needle taken somewhere else right after it: nobody clicks here twice, and there goes the text.
        h.drag_at(at);
        h.drop_at(at);
        h.run_steps(1);
        h.state_mut().desk.go(CARD + 900 * SEC);
        h.run_steps(4);
        assert_ne!(top(&h), still);
        assert!(read(&mut h, last(900 * SEC)));
    }

    /// The edge of the panel is dragged, or the window changes size.
    #[test]
    fn another_width_keeps_the_place() {
        let first = |h: &Book| {
            let p = &h.state().panel;
            (0..2400).find(|i| p.place(*i).unwrap().bottom() > p.y).unwrap()
        };
        let mut h = book();
        h.state_mut().desk.go(CARD + 900 * SEC);
        assert!(read(&mut h, last(900 * SEC)));
        for turn in [0.0, -700.0] {
            wheel(&mut h, turn);
            let first = first(&h);
            let before = spot(&h, first).y;
            for width in [300.0, 262.0, 420.0, 340.0] {
                h.set_size(vec2(width, 430.0));
                h.run_steps(10);
                let now = spot(&h, first).y;
                assert!((now - before).abs() < 1.5, "{turn} {width}: {before} {now}");
            }
        }
        // At the end of the text too, while the hand still has the edge of the panel.
        wheel(&mut h, -400_000.0);
        let end = first(&h);
        let before = spot(&h, end).y;
        for width in (262..340).rev().step_by(3) {
            h.set_size(vec2(width as f32, 430.0));
            h.step();
            let now = spot(&h, end).y;
            assert!((now - before).abs() < 1.5, "{width}: {before} {now}");
        }
        h.set_size(vec2(340.0, 430.0));
        wheel(&mut h, 3000.0);
        // Read further on with a word open: that is the place to keep.
        let there = first(&h) + 40;
        type_over(&mut h, there, "certo");
        wheel(&mut h, -500.0);
        let there = first(&h);
        let before = spot(&h, there).y;
        h.key_press(Key::Enter);
        h.run_steps(30);
        assert!((spot(&h, there).y - before).abs() < 1.5);
        // On the way to the needle: it still gets there.
        h.state_mut().desk.go(CARD + 100 * SEC);
        h.run_steps(4);
        h.set_size(vec2(270.0, 430.0));
        assert!(read(&mut h, last(100 * SEC)));
        // And that is the place from then on.
        let there = first(&h);
        let before = spot(&h, there).y;
        h.set_size(vec2(400.0, 430.0));
        h.run_steps(10);
        assert!((spot(&h, there).y - before).abs() < 1.5);
    }

    /// A row of buttons wider than the panel would widen it, and the text would run from the pointer.
    #[test]
    fn what_can_be_done_with_a_word_fits_in_the_narrowest_panel() {
        use egui_kittest::kittest::Queryable;
        for lang in [crate::i18n::Lang::PtBr, crate::i18n::Lang::En] {
            let _turn = crate::fake::speak(lang);
            for row in [208.0, ROOMY - 1.0, ROOMY, 300.0] {
                let mut h = book();
                h.set_size(vec2(row + 16.0, 430.0));
                h.run_steps(5);
                let text = h.state().panel.key.1;
                let at = spot(&h, 3);
                h.drag_at(at);
                h.drop_at(at);
                h.run_steps(5);
                assert_eq!(h.state().panel.key.1, text, "{row}");
                assert_eq!(spot(&h, 3), at);
                let name = |icon: &str, k| match row >= ROOMY {
                    true => format!("{icon}  {}", t(k)),
                    false => t(k).to_owned(),
                };
                h.get_by_label(&name(ic::SCISSORS, K::CutWord));
                let last = h.get_by_label(&name(ic::PENCIL_SIMPLE, K::Correct)).rect();
                assert!(last.right() <= row + 8.0, "{lang:?} {row}: {last}");
            }
        }
    }

    /// On a Mac the text goes on by itself for a second or two after the fingers leave the touch pad.
    #[test]
    fn what_is_left_of_a_flick_does_not_keep_the_text_from_the_needle() {
        for playing in [false, true] {
            let mut h = book();
            h.hover_at(pos2(170.0, 250.0));
            flick(&mut h, -60.0, 20);
            assert!(top(&h) < -400.0);
            if playing {
                h.state_mut().desk.playing = true;
            } else {
                h.state_mut().desk.go(0);
            }
            flick(&mut h, -30.0, 90);
            assert!(read(&mut h, 0), "playing: {playing}");
            // The next one is the hand again.
            h.run_steps(30);
            flick(&mut h, -60.0, 40);
            h.run_steps(30);
            assert!(top(&h) < -400.0, "playing: {playing}");
            // One that has already got to the beginning, and would bounce there.
            let mut h = book();
            h.state_mut().desk.go(CARD + 300 * SEC);
            assert!(read(&mut h, last(300 * SEC)));
            h.hover_at(pos2(170.0, 250.0));
            flick(&mut h, 60.0, 60);
            assert_eq!(h.state().panel.y, 0.0);
            if playing {
                h.state_mut().desk.playing = true;
            } else {
                h.state_mut().desk.go(CARD + 300 * SEC);
            }
            flick(&mut h, 10.0, 60);
            assert!(read(&mut h, last(300 * SEC)), "playing: {playing}");
        }
    }
}
