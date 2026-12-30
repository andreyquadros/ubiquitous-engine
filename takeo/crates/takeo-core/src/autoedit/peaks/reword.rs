//! A word that was heard wrong, and is corrected in the transcript, is corrected in what was written with it.

use super::lexicon::{self, Lang};
use super::or_nothing;
use super::quantity::{numbers_were_said, quantities};
use super::words::Tok;
use crate::autoedit::ends_sentence;
use crate::model::*;
use crate::time::{TimeRange, MS, SEC};

/// No sentence is read further than this from the word.
const FAR: usize = 60;

/// Writes the highlights of the automatic edit again, now that the word `index` is no longer `old`. One with a
/// number that nobody said goes away. What a person wrote is theirs.
pub fn reword(p: &mut Project, take: &str, index: usize, old: &str) {
    if let Some(overlays) = or_nothing(|| reworded(p, take, index, old)) {
        p.overlays = overlays;
    }
}
/// All that is over the picture, when something may have changed.
fn reworded(p: &Project, take: &str, index: usize, old: &str) -> Option<Vec<Overlay>> {
    let t = p.takes.iter().find(|t| t.id == take)?.transcript.as_ref()?;
    let words = &t.words;
    let new = words.get(index).map(|w| w.text.as_str()).filter(|w| *w != old)?;
    let ends = |i: &usize| ends_sentence(&words[*i].text);
    let from = (index.saturating_sub(FAR)..index).rev().find(ends);
    let from = from.map_or(index.saturating_sub(FAR), |i| i + 1);
    let last = words.len().min(index + FAR) - 1;
    let to = (index..last).find(ends).unwrap_or(last);
    let sentence = TimeRange::new(words[from].start.saturating_sub(SEC / 2), words[to].end);
    let said = |a: usize, b: usize, word: &str| -> Vec<String> {
        let one = |i: usize| if i == index { word } else { words[i].text.as_str() };
        (a..=b).map(|i| one(i).to_string()).collect()
    };
    let lang = lexicon::of(&t.lang);
    let amounts = |word: &str| lang.map_or(vec![], |l| amounts(&said(from, to, word), l));
    let (before, after) = (amounts(old), amounts(new));
    // A number somewhere around the sentence was said too.
    let (a, b) = (from.saturating_sub(FAR), (to + FAR).min(words.len() - 1));
    let (was, is) = (said(a, b, old).join(" "), said(a, b, new).join(" "));

    let told = |h: &Highlight, by: &str| {
        let all = [&h.kicker, &h.text, &h.detail]
            .map(|s| s.replace('*', ""))
            .join("\n");
        numbers_were_said(&all, by, &t.lang)
    };
    let mut all = p.overlays.clone();
    all.retain_mut(|o| {
        let here =
            matches!(&o.span.anchor, Anchor::Take { take: t } | Anchor::TakePoint { take: t } if t == take);
        let OverlayKind::Highlight(h) = &mut o.kind else {
            return true;
        };
        let shown = o
            .span
            .range()
            .len()
            .max(h.beats.iter().copied().max().unwrap_or(0));
        let shown = TimeRange::new(o.span.start, o.span.start + shown + 300 * MS);
        if !here || o.origin == Origin::Manual || !shown.overlaps(&sentence) {
            return true;
        }
        let known = told(h, &was);
        if before.len() == after.len() {
            for (b, a) in before.iter().zip(&after).filter(|(b, a)| b != a) {
                for (b, a) in b.iter().zip(a) {
                    replace(h, b, a);
                }
            }
        }
        replace(h, &Tok::written(old).text, &Tok::written(new).text);
        !known || told(h, &is)
    });
    Some(all)
}
/// Each amount of a sentence as it may have been written: "R$ 30 mil", and "30 mil" alone.
fn amounts(said: &[String], lang: &Lang) -> Vec<[String; 2]> {
    let all: Vec<Tok> = said.iter().map(|w| Tok::written(w)).collect();
    let all: Vec<&Tok> = all.iter().collect();
    let found = quantities(&all, lang).0;
    found.into_iter().map(|q| [q.text(), q.figure]).collect()
}
/// Puts `new` where `old` is, as whole words, with their marks, their capital letter and their times.
fn replace(h: &mut Highlight, old: &str, new: &str) {
    if old.is_empty() || new.is_empty() {
        return;
    }
    let (was, is) = (old.split_whitespace().count(), new.split_whitespace().count());
    let timed = h.look == HighlightLook::Phrase && h.beats.len() == h.text.split_whitespace().count();
    let low = |s: &str| s.to_lowercase();
    for (s, beats) in [
        (&mut h.text, timed),
        (&mut h.kicker, false),
        (&mut h.detail, false),
    ] {
        let mut from = 0;
        while let Some(at) = s[from..].char_indices().map(|(i, _)| from + i).find(|i| {
            let whole = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
            let Some(end) = end_of(&s[*i..], old).map(|n| i + n) else {
                return false;
            };
            low(&s[*i..end]) == low(old)
                && whole(s[..*i].chars().next_back())
                && whole(s[end..].chars().next())
        }) {
            let end = at + end_of(&s[at..], old).unwrap_or(0);
            let capital = |s: &str| s.chars().next().is_some_and(char::is_uppercase);
            let mut with = new.to_string();
            if capital(&s[at..end]) && !capital(old) {
                let first: String = new.chars().take(1).flat_map(char::to_uppercase).collect();
                with = first + new.chars().next().map_or("", |c| &new[c.len_utf8()..]);
            }
            if beats {
                let i = s[..at].split_whitespace().count() - usize::from(glued(&s[..at]));
                let (i, last) = (i.min(h.beats.len() - 1), (i + was).min(h.beats.len()));
                let time = h.beats[i];
                h.beats.splice(i..last, std::iter::repeat_n(time, is));
            }
            s.replace_range(at..end, &with);
            from = at + with.len();
        }
    }
}
/// Whether what comes next is a part of the last word: after the "*" of "*antes*".
fn glued(s: &str) -> bool {
    s.chars().next_back().is_some_and(|c| !c.is_whitespace())
}
/// Where as many letters as `word` has end in `s`.
fn end_of(s: &str, word: &str) -> Option<usize> {
    let n = word.chars().count();
    let mut ends = s.char_indices().map(|(i, _)| i).chain([s.len()]);
    ends.nth(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::{apply, EditOp};

    /// A second for each three words.
    fn heard(said: &str, all: Vec<Overlay>) -> Project {
        let words = said.split_whitespace().enumerate().map(|(i, w)| Word {
            text: w.into(),
            start: i as i64 * SEC / 3,
            end: i as i64 * SEC / 3 + SEC / 4,
            ..Word::default()
        });
        let take = Take {
            id: "a".into(),
            duration: 60 * SEC,
            transcript: Some(Transcript {
                lang: "pt".into(),
                words: words.collect(),
            }),
            ..Take::default()
        };
        let mut p = Project::from_take("x", take);
        p.overlays = all;
        p
    }
    fn shown(origin: Origin, h: Highlight) -> Overlay {
        Overlay {
            id: format!("{origin:?}"),
            span: Span::take_point("a", SEC, 4 * SEC),
            origin,
            kind: OverlayKind::Highlight(h),
            ..Overlay::default()
        }
    }
    fn correct(p: &mut Project, index: usize, text: &str) {
        let op = EditOp::SetWord {
            take: "a".into(),
            index,
            text: text.into(),
        };
        apply(p, &op).unwrap();
    }
    fn of(p: &Project, i: usize) -> &Highlight {
        match &p.overlays[i].kind {
            OverlayKind::Highlight(h) => h,
            k => panic!("{k:?}"),
        }
    }

    #[test]
    fn a_word_that_is_corrected_is_corrected_where_it_was_written() {
        let h = Highlight {
            look: HighlightLook::Phrase,
            kicker: "A planilha".into(),
            text: "Planilha salva\n*antes* de fichar".into(),
            beats: vec![0, 300 * MS, 600 * MS, 900 * MS, 1200 * MS],
            ..Highlight::default()
        };
        let said = "O importante é a planilha salva antes de fichar. Nada mais a dizer sobre isso por hoje, \
            e agora vamos em frente. E a planilha fica lá.";
        let all = [Origin::Auto, Origin::Ai, Origin::Manual].map(|o| shown(o, h.clone()));
        let mut p = heard(said, all.to_vec());
        // The same word said much later is another one.
        let before = p.overlays.clone();
        correct(&mut p, 24, "tabela.");
        assert_eq!(p.overlays, before);
        correct(&mut p, 8, "fechar.");
        assert_eq!(of(&p, 0).text, "Planilha salva\n*antes* de fechar");
        assert_eq!(of(&p, 0), of(&p, 1));
        assert_eq!(of(&p, 2), &h, "what a person wrote is theirs");
        assert_eq!(of(&p, 0).beats, h.beats);
        // With its capital letter, its marks and its time, in each place.
        correct(&mut p, 4, "tabela dinâmica");
        assert_eq!(
            (of(&p, 0).kicker.as_str(), of(&p, 0).text.as_str()),
            ("A tabela dinâmica", "Tabela dinâmica salva\n*antes* de fechar")
        );
        assert_eq!(
            of(&p, 0).beats,
            [0, 0, 300 * MS, 600 * MS, 900 * MS, 1200 * MS],
            "a time for each word"
        );
        correct(&mut p, 6, "depois");
        assert_eq!(of(&p, 0).text, "Tabela dinâmica salva\n*depois* de fechar");
    }

    #[test]
    fn a_number_that_is_corrected_is_not_shown_wrong() {
        let compare = |a: &str, b: &str| Highlight {
            look: HighlightLook::Compare,
            text: format!("{a}\n{b}"),
            ..Highlight::default()
        };
        let said = "O prazo caiu de trinta dias para dois dias. Custa R$ 1.200 por mês.";
        let all = vec![
            shown(Origin::Auto, compare("30 dias", "2 dias")),
            shown(Origin::Manual, compare("30 dias", "2 dias")),
        ];
        let mut p = heard(said, all);
        correct(&mut p, 4, "quarenta");
        assert_eq!(of(&p, 0).text, "40 dias\n2 dias");
        correct(&mut p, 7, "12");
        assert_eq!(of(&p, 0).text, "40 dias\n12 dias");
        // It was no number: what is shown was never said.
        let whole = p.clone();
        correct(&mut p, 4, "tantos");
        assert_eq!(p.overlays.len(), 1);
        assert_eq!(of(&p, 0).text, "30 dias\n2 dias", "the one of the person stays");
        // Another word of the sentence changes nothing, not even when the number was never heard as it is
        // written.
        let mut p = whole.clone();
        p.overlays.push(shown(Origin::Ai, compare("99 dias", "2 dias")));
        let all = p.overlays.clone();
        correct(&mut p, 1, "tempo");
        assert_eq!(p.overlays, all);
    }

    #[test]
    fn whatever_is_written_over_a_word_breaks_nothing() {
        let texts = ["", "İ", "ß*ß", "* *", "ação ação\nação", "R$ R$", "é", "😀 a😀a"];
        for text in texts {
            for look in [
                HighlightLook::Phrase,
                HighlightLook::Number,
                HighlightLook::Compare,
            ] {
                let h = Highlight {
                    look,
                    text: text.into(),
                    beats: vec![0; text.split_whitespace().count()],
                    ..Highlight::default()
                };
                for new in ["i̇", "SS", "a a a", "*", "😀", "R$"] {
                    let mut p = heard("ação İ ß R$ é 😀 a ação.", vec![shown(Origin::Auto, h.clone())]);
                    for i in 0..8 {
                        correct(&mut p, i, new);
                        for o in &p.overlays {
                            let OverlayKind::Highlight(h) = &o.kind else {
                                panic!()
                            };
                            let n = h.text.split_whitespace().count();
                            assert!(
                                look != HighlightLook::Phrase || h.beats.len() == n,
                                "{text:?} {new:?} {h:?}"
                            );
                        }
                    }
                }
            }
        }
    }
}
