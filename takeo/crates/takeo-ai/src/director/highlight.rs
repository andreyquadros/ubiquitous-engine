//! Motion graphics at the main points of a video. The model says what is written and at which words; the code checks
//! that it can be read at a glance, that its numbers were said, that it is nobody's secret, and that it hides nothing.

use super::*;
use std::collections::HashSet;
use takeo_core::autoedit::{numbers_were_said, tell_secrets, tells_a_secret, NoRoom};
use takeo_core::icons;

/// What the document keeps of the text of one.
pub(crate) const LONGEST_TEXT: usize = 300;
/// The words of a phrase come with the voice while that does not take longer than this.
const SPREAD: Us = 7 * SEC;

/// A line, and the words with which it comes in.
#[derive(Debug, Clone, Deserialize)]
struct Line {
    text: String,
    said: Option<String>,
}
#[derive(Debug, Clone, Deserialize)]
pub(super) struct Proposal {
    sentence: String,
    to_sentence: Option<String>,
    look: HighlightLook,
    kicker: Option<String>,
    lines: Vec<Line>,
    detail: Option<String>,
    icon: Option<String>,
}

pub(super) const PROMPT: &str =
    "- highlight: motion graphics at the main points, to hold the attention of whoever watches: a few words animated \
     with the voice, a number that counts up, a list that builds up line by line, or two things side by side (what \
     was, or what it is not, which is struck out, and then what is). Choose the moments that carry the message: the \
     claim, the result, the surprising number, the steps, the mistake to avoid, the comparison that makes it click. \
     About one for every 40 seconds of speech, never two within 10 seconds, and none in a stretch without a point. Say \
     the idea in fewer words than the speaker did, so that it is understood at a glance; do not transcribe, and never \
     turn around what was said: a warning is still a warning, and a doubt a doubt. Only numbers that were said. \
     Nothing for small talk, jokes, private data (passwords, codes, the number of a document, a card or a phone), \
     something said in passing, or a sentence that only announces the next one.\n";

pub(super) fn schema() -> Value {
    use json::*;
    let icons: Vec<&str> = std::iter::once("").chain(icons::names()).collect();
    let line = object(&[
        (
            "text",
            string(
                "phrase: 9 words or fewer, the one that matters between *asterisks*. number: only the number with its \
                 unit or currency. list and compare: 6 words or fewer.",
            ),
        ),
        (
            "said",
            string("The 2 to 8 words of the transcript with which this line comes in, copied verbatim."),
        ),
    ]);
    object(&[
        ("op", json!({"type": "string", "enum": ["highlight"]})),
        ("sentence", string("Sentence id, such as s12: where it begins.")),
        ("to_sentence", string("The last sentence it is about; the same id for one sentence.")),
        (
            "look",
            one_of(
                &["phrase", "number", "list", "compare"],
                "phrase and number have 1 line. list has 2 to 6, in the order in which they are said. compare has 2: \
                 the first one is struck out, so it is what was or what it is not, and the second one is what is, \
                 whichever was said first. It is on the screen for 9 s at most, and a list for 16 s.",
            ),
        ),
        ("kicker", string("Small line above, 4 words or fewer, or empty.")),
        ("lines", list(line)),
        (
            "detail",
            string("Small line below that says what the number or the comparison is about, 9 words or fewer, or empty."),
        ),
        ("icon", one_of(&icons, "What it is about, or empty.")),
    ])
}

/// What is written, if it can be read at a glance.
fn read(h: &Proposal) -> Result<Highlight, Refusal> {
    let (count, most) = match h.look {
        HighlightLook::Phrase => (1..=1, 90),
        HighlightLook::Number => (1..=1, 28),
        HighlightLook::Compare => (2..=2, 44),
        HighlightLook::List => (2..=6, 64),
    };
    // Some number the lines by themselves, and the picture does that.
    let bare = |s: &str| {
        // And others put a dash, which is a minus when a number comes right after it.
        let mut s = s.trim_start();
        while let Some(rest) = ["- ", "* ", "– ", "•"].iter().find_map(|b| s.strip_prefix(b)) {
            s = rest.trim_start();
        }
        let digits = s.len() - s.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let after = s[digits..]
            .strip_prefix(['.', ')'])
            .filter(|r| digits > 0 && r.starts_with(' '));
        after.unwrap_or(s).to_string()
    };
    let lines = h.lines.iter().map(|l| match h.look {
        HighlightLook::Phrase => clean(&l.text, 200),
        HighlightLook::Number => clean(&l.text, 200).replace('*', ""),
        _ => clean(&bare(&l.text), 200).replace('*', ""),
    });
    let lines: Vec<String> = lines.collect();
    if !count.contains(&lines.len()) {
        return Err(wrong(
            "a phrase and a number have 1 line, a comparison 2, a list 2 to 6",
        ));
    }
    if lines.iter().any(|l| tokens(l).is_empty()) {
        return Err(wrong("a line is empty"));
    }
    if lines.iter().any(|l| l.chars().count() > most) {
        return Err(wrong(format!(
            "a line is too long to be read at a glance: {most} characters at most"
        )));
    }
    if lines.join("\n").chars().count() > LONGEST_TEXT {
        return Err(wrong(format!(
            "too long to be read at a glance: {LONGEST_TEXT} characters at most in all the lines"
        )));
    }
    if h.look == HighlightLook::Number && !lines[0].contains(|c: char| c.is_ascii_digit()) {
        return Err(wrong("a number is written in figures"));
    }
    if h.look == HighlightLook::Compare && tokens(&lines[0]) == tokens(&lines[1]) {
        return Err(wrong("both sides say the same"));
    }
    let icon = h.icon.as_deref().unwrap_or("").trim();
    Ok(Highlight {
        look: h.look,
        kicker: clean(h.kicker.as_deref().unwrap_or(""), 44),
        text: lines.join("\n"),
        detail: clean(h.detail.as_deref().unwrap_or(""), 90),
        icon: icons::strokes(icon).map_or_else(String::new, |_| icon.to_string()),
        ..Highlight::default()
    })
}

/// Where secrets are told, by sentence, and the words that are heard nowhere else.
pub(super) struct Secrets {
    told: Vec<bool>,
    words: HashSet<String>,
}
impl Secrets {
    fn of(snap: &Snapshot) -> Self {
        let all: Vec<String> = snap.sentences.iter().map(|s| snap.text(s)).collect();
        let told = tell_secrets(&all);
        let said = |secret: bool| {
            let of = all.iter().zip(&told).filter(move |(_, t)| **t == secret);
            of.flat_map(|(s, _)| tokens(s)).collect::<HashSet<_>>()
        };
        let words = &said(true) - &said(false);
        Self { told, words }
    }
    /// Whether something that comes from around these sentences would give one away.
    fn shown_by(&self, shown: &str, near: std::ops::Range<usize>) -> bool {
        tells_a_secret(shown)
            || self.told[near].contains(&true)
            || tokens(shown).iter().any(|w| self.words.contains(w))
    }
}

impl Board<'_> {
    pub(super) fn highlight(&mut self, h: Proposal) -> Result<(), Refusal> {
        let (a, _) = self.sentence(&h.sentence)?;
        let last = filled(h.to_sentence.clone());
        let (b, _) = self.sentence(last.as_ref().unwrap_or(&h.sentence))?;
        let (a, b) = (a.min(b), a.max(b));
        let mut what = read(&h)?;
        // What is said right before and right after is still the same subject, and one sentence off the usual slip.
        let near = a.saturating_sub(1)..(b + 2).min(self.snap.sentences.len());
        let heard = self.snap.sentences[near.clone()].iter();
        let heard: Vec<String> = heard.map(|s| self.snap.text(s)).collect();
        let heard = heard.join(" ");
        // "Três passos" counts the lines that come under it, whether somebody said how many or not.
        let counted = match what.look {
            HighlightLook::List => format!("{heard}\n{} itens", what.text.lines().count()),
            _ => heard.clone(),
        };
        let around = format!("{}\n{}", what.kicker, what.detail);
        let said = |shown: &str, heard: &str| numbers_were_said(shown, heard, self.snap.lang());
        if !said(&what.text, &heard) || !said(&around, &counted) {
            return Err(wrong("it shows a number that is not said in those sentences"));
        }
        let shown = format!("{around}\n{}", what.text);
        let secrets = self.secrets.get_or_insert_with(|| Secrets::of(self.snap));
        if secrets.shown_by(&shown, near) {
            return Err(no(
                "a password, a code or the number of a document, a card or a phone is told there",
            ));
        }

        let parts = self.said(a, b, h.look, &h.lines)?;
        let take = parts[0].1.clone();
        let gone = || no("that is cut from the video");
        let seen = parts.iter().map(|p| self.on_timeline(&p.0, p.2));
        let seen: Vec<TimeRange> = seen.collect::<Option<_>>().ok_or_else(gone)?;
        let mut when: Vec<Us> = parts.iter().map(|p| p.2.start).collect();
        let first = seen.iter().map(|r| r.start).min().ok_or_else(gone)?;
        let mut last = seen.iter().map(|r| r.start).max().unwrap_or(first);
        let mut end = seen.iter().map(|r| r.end).max().unwrap_or(last);
        if h.look == HighlightLook::Phrase {
            // What is written may be said after the words that were quoted, and has to be there to be read.
            when = self.word_by_word(&what.text, a, b, parts[0].2.start);
            let word = when.iter().max().map(|w| TimeRange::new(*w, w + 300 * MS));
            match word.and_then(|w| self.on_timeline(&parts[0].0, w)) {
                Some(w) if w.end - first <= SPREAD.max(end - first) => {
                    (last, end) = (last.max(w.start), end.max(w.end));
                }
                _ => when.clear(),
            }
        }
        let (at, moments) = (TimeRange::new(first, end), (first, last));
        // Long enough to be read, however fast it is said.
        let words = tokens(&shown).len();
        let read = TimeRange::new(at.start, at.end.max(at.start + reading_time(words) - 1300 * MS));

        let others = |o: &Overlay| match &o.kind {
            OverlayKind::Highlight(h) => Some((*self.map.shown(o).first()?, h.full)),
            _ => None,
        };
        let others: Vec<_> = self.doc.overlays.iter().filter_map(others).collect();
        let stage = self.stage.take();
        let stage = stage.unwrap_or_else(|| Stage::new(&self.doc, &self.map, self.telemetry));
        // The end of the recording may leave less time than that, and what was said still has to be seen.
        let place = stage.show(read, moments, h.look, &others).or_else(|e| match e {
            NoRoom::Time => stage.show(at, moments, h.look, &others),
            e => Err(e),
        });
        self.stage = Some(stage);
        let (out, full) = place.map_err(|e| match e {
            NoRoom::Time => wrong(
                "it would be on the screen for too long (9 s at most, a list 16 s) or, at the end of the video, for too \
                 short a time; quote words that are closer to each other",
            ),
            NoRoom::Close => no("too close to another highlight"),
            NoRoom::Covers => {
                no("a slide, a drawing, an element of the author or another text of this plan has to be seen there")
            }
        })?;
        let from = self.map.at(out.start);
        let from = from.filter(|s| s.take.as_deref() == Some(&take));
        let said = parts.iter().map(|p| p.2.start).min().unwrap_or(0);
        let start = from.map_or(said, |s| s.to_source(out.start));
        what.full = full;
        what.beats = when.iter().map(|t| t - start).collect();
        let overlay = Overlay {
            span: Span::take_point(&take, start, out.len()),
            kind: OverlayKind::Highlight(what),
            origin: Origin::Ai,
            ..Overlay::default()
        };
        // Nothing else changes with it.
        let stage = self.stage.take();
        let done = self.emit_new(
            Family::Highlights,
            EditOp::PutOverlay {
                overlay: Box::new(overlay),
            },
        );
        self.stage = stage;
        done
    }

    /// When the words of each line are said, as (clip, take, take time). Those of a list come one after the other, and
    /// of a comparison either side may have been said first.
    fn said(
        &self,
        a: usize,
        b: usize,
        look: HighlightLook,
        lines: &[Line],
    ) -> Result<Vec<(String, String, TimeRange)>, Refusal> {
        let mut v: Vec<(String, String, TimeRange)> = vec![];
        for l in lines {
            let quote = l.said.as_deref().unwrap_or("");
            let mut found = self.snap.find_quote(a, b, quote);
            if found.is_empty() && !tokens(quote).is_empty() {
                // One sentence off is the usual slip.
                found = self.snap.find_quote(a.saturating_sub(1), b + 1, quote);
            }
            if tokens(quote).is_empty() && lines.len() == 1 {
                let s = &self.snap.sentences[a];
                found.push((s.clip.clone(), s.take.clone(), s.at));
            }
            let since = v.last().map(|l| l.2.start);
            let next = found.iter().find(|f| match look {
                HighlightLook::List => since.is_none_or(|t| f.2.start > t),
                _ => since != Some(f.2.start),
            });
            let Some(f) = next.cloned() else {
                let after = if look == HighlightLook::List && !v.is_empty() {
                    ", after the line before it"
                } else {
                    ""
                };
                return Err(wrong(format!(
                    "{quote:?} is not in those sentences{after}; copy it verbatim"
                )));
            };
            // Split or not, it is one recording: a time in it is the same time.
            if v.first().is_some_and(|x| x.1 != f.1) {
                return Err(wrong("all the lines have to be said in the same recording"));
            }
            let left: Us = self.map.pieces(&f.1, f.2).iter().map(|p| p.1.len()).sum();
            if left * 2 < f.2.len() {
                return Err(no("that is cut from the video"));
            }
            v.push(f);
        }
        Ok(v)
    }

    /// The moment of each word of `text`, when they are words that were said, in that order. Otherwise nothing, and
    /// they come in one after the other.
    fn word_by_word(&self, text: &str, a: usize, b: usize, from: Us) -> Vec<Us> {
        let take = &self.snap.sentences[a].take;
        let all = words_of(self.snap.project, take);
        let mut said = self.snap.sentences[a..=b]
            .iter()
            .filter(|s| s.take == *take)
            .flat_map(|s| &s.words)
            .filter_map(|i| all.get(*i))
            .filter(|w| w.start >= from)
            .map(|w| (json::token(&w.text), w.start));
        let word = |w: &str| {
            let want = json::token(w);
            said.find(|s| s.0 == want).map(|s| s.1)
        };
        text.split_whitespace()
            .map(word)
            .collect::<Option<_>>()
            .unwrap_or_default()
    }
}
