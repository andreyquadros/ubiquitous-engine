//! The words that are heard in the finished video, how they are said, and which of them can be shown.

use super::lexicon::{takes, Lang};
use crate::autoedit::speech::{key_of, overlapping, Spoken, TakePlan};
use crate::autoedit::LevelTrack;
use crate::runs::Run;
use crate::time::{to_secs, TimeRange, Us, MS};
use std::ops::Range;

/// A word that is heard in the finished video.
#[derive(Debug, Clone)]
pub struct Tok {
    /// In the recording, and in the video.
    pub at: TimeRange,
    pub out: TimeRange,
    /// As it was written, without the punctuation around it.
    pub text: String,
    pub key: String,
    pub stop: Stop,
    /// What comes next is what it is: "Senha:".
    pub colon: bool,
    /// Against what is usual around it, in deviations.
    loud: f32,
    /// Silence before it, as it was recorded.
    pause: Us,
}
impl Tok {
    /// Without knowing when it was said.
    pub fn written(word: &str) -> Self {
        let kept = |c: char| c.is_alphanumeric() || "%$€£+-−°ºª&#".contains(c);
        let raw = word.trim_end_matches(['"', '\'', ')', '”', '’', '»']);
        Self {
            at: TimeRange::new(0, 0),
            out: TimeRange::new(0, 0),
            text: word.trim_matches(|c| !kept(c)).to_string(),
            key: key_of(word),
            stop: match raw.chars().last() {
                Some('?' | '？') => Stop::Question,
                Some('.' | '!' | '…' | '。' | '！') => Stop::End,
                Some(',' | ';' | ':' | '—' | '–') => Stop::Comma,
                _ => Stop::None,
            },
            colon: raw.ends_with(':'),
            loud: 0.0,
            pause: 0,
        }
    }
    pub fn is_number(&self) -> bool {
        self.text.contains(|c: char| c.is_ascii_digit())
    }
}
/// How often a text has one of the words with which a meaning turns around: "nunca", "sem", "é mito".
pub fn turns(text: &str, lang: &Lang) -> usize {
    let all = text.split_whitespace().map(key_of);
    all.filter(|k| lang.is(k, lang.turns)).count()
}
/// What comes after a word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    None,
    Comma,
    End,
    Question,
}
impl Stop {
    pub fn is_some(self) -> bool {
        self != Self::None
    }
    pub fn is_none(self) -> bool {
        self == Self::None
    }
    fn ends(self) -> bool {
        matches!(self, Self::End | Self::Question)
    }
}

pub fn words_of(r: &Run, spoken: &[Spoken], levels: Option<(&LevelTrack, Us)>) -> Vec<Tok> {
    /// Faster than this nobody understands it.
    const FASTEST: f64 = 1.6;
    /// Not every recogniser writes full stops.
    const SILENCE: Us = 700 * MS;
    let mut v: Vec<Tok> = vec![];
    let mut before: Option<Us> = None;
    for w in spoken {
        let pause = before.map_or(0, |b| (w.at.start - b).max(0));
        before = Some(w.at.end);
        if !r.src.overlaps(&w.at) {
            continue;
        }
        let Some(p) = r.place(w.at) else { continue };
        if p.kept * 2 < w.at.len() || p.max_speed > FASTEST {
            continue;
        }
        if pause >= SILENCE {
            if let Some(last) = v.last_mut().filter(|t| !t.stop.ends()) {
                last.stop = Stop::End;
            }
        }
        // Its first letters may be in a cut: it is said when the rest is heard.
        let start = match r.to_timeline(w.at.start) {
            Some(_) => w.at.start,
            None => r.to_source(p.out.start),
        };
        v.push(Tok {
            at: TimeRange::new(start, w.at.end.max(start)),
            out: p.out,
            loud: levels
                .and_then(|(l, offset)| loudness(l, offset, w.at))
                .unwrap_or(f32::NAN),
            pause,
            ..Tok::written(&w.text)
        });
    }
    against_the_usual(&mut v);
    v
}
/// Of the louder half of a word: the rest is its silences.
fn loudness(l: &LevelTrack, offset: Us, at: TimeRange) -> Option<f32> {
    if l.hop < MS {
        return None;
    }
    let i = |t: Us| ((t - offset).max(0) / l.hop) as usize;
    let mut db: Vec<f32> = l.db.get(i(at.start)..i(at.end).min(l.db.len()))?.to_vec();
    db.retain(|d| d.is_finite());
    db.sort_unstable_by(f32::total_cmp);
    let loud = &db[db.len() / 2..];
    (!loud.is_empty()).then(|| loud.iter().sum::<f32>() / loud.len() as f32)
}
/// The voice gets tired and moves away from the microphone: each word is compared with the minute around it.
fn against_the_usual(v: &mut [Tok]) {
    const AROUND: usize = 80;
    const STEP: usize = 16;
    let db: Vec<f32> = v.iter().map(|t| t.loud).collect();
    for (n, part) in v.chunks_mut(STEP).enumerate() {
        let i = n * STEP;
        let near = &db[i.saturating_sub(AROUND)..(i + STEP + AROUND).min(db.len())];
        let mut near: Vec<f32> = near.iter().copied().filter(|d| d.is_finite()).collect();
        let usual = median(&mut near);
        let mut far: Vec<f32> = near.iter().map(|d| (d - usual).abs()).collect();
        let wide = (median(&mut far) * 1.48).max(1.5);
        for t in part {
            t.loud = if t.loud.is_finite() {
                ((t.loud - usual) / wide).clamp(-3.0, 3.0)
            } else {
                0.0
            };
        }
    }
}
fn median(v: &mut [f32]) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let mid = v.len() / 2;
    *v.select_nth_unstable_by(mid, f32::total_cmp).1
}

// ----------------------------------------------------------------------------------------- the sentences

/// What is said without a stop, and how it is said.
pub struct Sentence<'a> {
    /// Without the words that mean nothing.
    pub words: Vec<&'a Tok>,
    pub question: bool,
    /// Louder and slower than usual, after a silence: 0 is as always, 3 cannot be missed.
    pub force: f32,
    /// How much of it is said while something is done on the screen, 0..1.
    pub busy: f32,
    /// It says little more than the one before.
    pub echo: bool,
    /// Where something is said that makes the words around it worth less, and how much.
    doubts: Vec<(TimeRange, f32)>,
}
impl<'a> Sentence<'a> {
    pub fn keys(&self) -> Vec<&'a str> {
        keys(&self.words)
    }
    /// The words between the commas around word `i`.
    pub fn clause(&self, i: usize) -> Range<usize> {
        let stops = |i: &usize| self.words[*i].stop.is_some();
        let from = (0..i).rev().find(stops).map_or(0, |i| i + 1);
        let to = (i..self.words.len())
            .find(stops)
            .map_or(self.words.len(), |i| i + 1);
        from..to
    }
    /// Whether the clause `c` only says that this is all: "…, acabou, …".
    pub fn closes(&self, c: &Range<usize>) -> bool {
        const CLOSES: &str =
            "e? acabou / é? só isso / é isso / mais nada / thats literally? it|all / ya está / se acabó / \
             eso es todo / nada más";
        takes(CLOSES, &self.keys()[c.clone()]) == Some(c.len())
    }
    /// As if the words `r` had not been said.
    pub fn without(&self, r: Range<usize>) -> Self {
        let words = self.words[..r.start].iter().chain(&self.words[r.end..]);
        Self {
            words: words.copied().collect(),
            doubts: self.doubts.clone(),
            ..*self
        }
    }
    /// Whether one of the words with which a meaning turns around is said beside the words `at` and is not in
    /// `shown`: "nunca misture estas três coisas" is not "estas três coisas".
    pub fn turned(&self, at: &Range<usize>, shown: &str, lang: &Lang) -> bool {
        let all = self.clause(at.start).start..self.clause(at.end.max(at.start + 1) - 1).end;
        let said = self.words[all].iter().filter(|t| lang.is(&t.key, lang.turns));
        said.count() > turns(shown, lang)
    }
    /// Reasons not to believe that the words `at` make a point: all of them when they are among those words,
    /// and less and less from there.
    pub fn doubt(&self, at: &Range<usize>) -> f32 {
        let (first, last) = (self.clause(at.start), self.clause(at.end.max(at.start + 1) - 1));
        let time =
            |r: Range<usize>| TimeRange::new(self.words[r.start].at.start, self.words[r.end - 1].at.end);
        let here = time(first.start..last.end);
        let before = first
            .start
            .checked_sub(1)
            .map_or(first.start, |i| self.clause(i).start);
        let after = if last.end < self.words.len() {
            self.clause(last.end).end
        } else {
            last.end
        };
        let near = time(before..after);
        let worth = |(r, w): &(TimeRange, f32)| {
            let far = match (r.overlaps(&here), r.overlaps(&near)) {
                (true, _) => 1.0,
                (_, true) => 0.5,
                _ => 0.25,
            };
            w * far
        };
        self.doubts.iter().map(worth).sum()
    }
}
pub fn keys<'a>(words: &[&'a Tok]) -> Vec<&'a str> {
    words.iter().map(|t| t.key.as_str()).collect()
}

pub fn sentences<'a>(words: &'a [Tok], plan: &TakePlan, lang: &Lang) -> Vec<Sentence<'a>> {
    let all: Vec<&[Tok]> = words.split_inclusive(|t| t.stop.ends()).collect();
    let pace = |s: &[Tok]| {
        let letters: usize = s.iter().map(|t| t.key.chars().count() + 1).sum();
        letters as f32 / to_secs(s.iter().map(|t| t.at.len()).sum::<Us>().max(50 * MS)) as f32
    };
    let mut usual: Vec<f32> = all.iter().filter(|s| s.len() > 3).map(|s| pace(s)).collect();
    let usual = median(&mut usual).max(1.0);
    let done = &plan.activity.done;
    let mut v: Vec<Sentence> = vec![];
    let mut supposing = false;
    for s in all {
        let words = without_noise(s, lang);
        let n = s.len().max(1) as f32;
        let mean = s.iter().map(|t| t.loud).sum::<f32>() / n;
        let peak = words.iter().map(|t| t.loud).fold(0.0, f32::max);
        // The mean of a few words is louder or quieter by chance.
        let sure = (n / 5.0).min(1.0).sqrt();
        let silence = to_secs(s[0].pause) as f32;
        let slow = 1.0 - pace(s) / usual;
        let force = 1.3 * mean * sure
            + 0.25 * peak
            + 0.7 * (silence - 0.5).clamp(0.0, 1.0)
            + 1.5 * (slow - 0.05).clamp(0.0, 0.3);
        let at = TimeRange::new(s[0].at.start, s[s.len() - 1].at.end);
        let used = overlapping(done, at).iter().filter_map(|d| d.intersect(&at));
        let used: Us = used.map(|d| d.len()).sum();
        let k: Vec<&str> = s.iter().map(|t| t.key.as_str()).collect();
        let mut doubts = vec![];
        // "Ô Rodrigo, abaixa esse compressor"
        for (a, b) in s.iter().zip(s.iter().skip(1)) {
            let name = b.text.starts_with(char::is_uppercase) && b.stop.is_some() && !lang.is_weak(&b.key);
            if name && a.stop.is_none() && lang.is(&a.key, lang.hails) {
                doubts.push((TimeRange::new(a.at.start, b.at.end), 4.0));
            }
        }
        for (weight, said) in lang.doubts {
            for i in 0..k.len() {
                // "Next month" is not "the next month", which is part of what is told.
                if i > 0
                    && k[i - 1] == "the"
                    && lang.is(k[i], "next|last")
                    && k[i + 1..].first() != Some(&"video")
                {
                    continue;
                }
                if let Some(n) = takes(said, &k[i..]) {
                    doubts.push((TimeRange::new(s[i].at.start, s[i + n - 1].at.end), *weight));
                }
            }
        }
        // "Vamos supor, né, que o produto custa 50 reais": nothing of it is so. After "imagina a seguinte
        // situação" comes the whole of it.
        let lead = (k.iter()).take_while(|w| lang.is(w, lang.leads) || lang.is(w, lang.fillers));
        let lead = lead.count();
        let supposed = takes(lang.supposes, &k).or_else(|| takes(lang.supposes, &k[lead..]));
        if supposed.is_some() || supposing {
            doubts.push((at, 8.0));
        }
        supposing = supposed.is_some() && s.len() <= 5;
        // "Assistir não é aprender, né?" asks nothing, and "isso se chama o quê, gente?" does.
        const CALLED: &str =
            "gente|pessoal|galera|moçada|turma|guys|folks|everyone|everybody|chicos|chicas|amigos";
        // "…, tá, gente?"
        let tag = |k: &str| lang.is(k, lang.apart) || lang.is(k, lang.fillers);
        let asks = |t: &&Tok| t.stop == Stop::Question;
        let asks = words.last().is_some_and(asks)
            || matches!(s, [.., said, t] if t.stop == Stop::Question && lang.is(&t.key, CALLED) && !tag(&said.key));
        let means = |t: &&&Tok| t.is_number() || t.key.chars().count() > 3 && !lang.is_weak(&t.key);
        let (mut told, mut again) = (0, 0);
        for t in words.iter().filter(means) {
            told += 1;
            again += usize::from(v.last().is_some_and(|b| b.words.iter().any(|w| w.key == t.key)));
        }
        v.push(Sentence {
            question: asks,
            force: force.clamp(0.0, 3.0),
            busy: used as f32 / at.len().max(1) as f32,
            echo: again * 2 >= told && again > 0,
            doubts,
            words,
        });
    }
    v
}
/// What somebody takes back as soon as it is said, in the video: "…, só que não", "certo? Errado", "50 reais,
/// quer dizer, 60 reais". What goes from before a correction to after it says neither one nor the other.
pub fn taken_back(words: &[Tok], lang: &Lang) -> Vec<TimeRange> {
    let mut v = vec![];
    // Where the clause and the sentence before the words `i` begin.
    let clause = |i: usize| {
        (0..i.saturating_sub(1))
            .rev()
            .find(|i| words[*i].stop.is_some())
            .map_or(0, |i| i + 1)
    };
    let sentence = |i: usize| {
        (0..i.saturating_sub(1))
            .rev()
            .find(|i| words[*i].stop.ends())
            .map_or(0, |i| i + 1)
    };
    let mut take = |r: Range<usize>| {
        if let (Some(a), Some(b)) = (words[r.clone()].first(), words[r].last()) {
            v.push(TimeRange::new(a.out.start, b.out.end));
        }
    };
    let counts = |r: Range<usize>| words[r].iter().any(|t| t.is_number() || lang.counts(&t.key));
    let mut start = 0;
    while start < words.len() {
        let end = (start..words.len())
            .find(|i| words[*i].stop.is_some())
            .map_or(words.len(), |i| i + 1);
        let k: Vec<&str> = words[start..end].iter().map(|t| t.key.as_str()).collect();
        let lead = k
            .iter()
            .take_while(|k| lang.is(k, lang.leads) || lang.is(k, lang.fillers))
            .count();
        let nothing = |n: usize| {
            k[n..]
                .iter()
                .all(|k| lang.is(k, lang.apart) || lang.is(k, lang.fillers))
        };
        let whole = |list: &str| {
            [0, lead]
                .iter()
                .any(|l| takes(list, &k[*l..]).is_some_and(|n| nothing(l + n)))
        };
        // "Yeah, right.", all of it.
        let all = || {
            let end = (start..words.len())
                .find(|i| words[*i].stop.ends())
                .unwrap_or(end - 1)
                + 1;
            let k: Vec<&str> = words[start..end].iter().map(|t| t.key.as_str()).collect();
            let begins = start == 0 || words[start - 1].stop.ends();
            begins && k.len() <= 6 && takes(lang.denies, &k) == Some(k.len())
        };
        // "…, dizem eles", "…, só que ninguém sabe de onde saiu esse número". A sentence that begins like that
        // tells something of its own when it goes on: "segundo o fabricante, …".
        let refuted = || {
            let short = end - start <= 8 && words[end - 1].stop.ends() && !k.contains(&"que");
            let own = words.get(start.wrapping_sub(1)).is_some_and(|t| t.stop.ends()) && !short;
            let skip = (k.iter())
                .take_while(|k| lang.is(k, lang.leads) || lang.is(k, lang.fillers) || lang.is(k, lang.apart))
                .count();
            let begins = |l: &usize| takes(lang.refutes, &k[*l..]).is_some();
            !own && [0, lead, skip].iter().any(begins)
        };
        // "Não." after what says no by itself only says it again.
        let no_word = |k: &str| k == "no" || lang.is(k, lang.not);
        let no = k[lead..].iter().all(|k| no_word(k)) && lead < k.len();
        let mut before = sentence(start)..start;
        // "90% do sucesso é aparecer. Pois é, não é bem assim."
        let noise = |t: &Tok| {
            let nothing = [lang.leads, lang.fillers, lang.apart];
            nothing.iter().any(|l| lang.is(&t.key, l))
        };
        if before.start > 0 && words[before.clone()].iter().all(noise) {
            before.start = sentence(before.start);
        }
        let own = words[before.clone()].iter().any(|t| lang.is(&t.key, lang.turns));
        // "Precisa de 10 mil reais, né? Não precisa."
        let same = |k: &str| k.chars().count() > 2 && words[before.clone()].iter().any(|t| t.key == k);
        let again = matches!(k[lead..], [n, v] if no_word(n) && same(v));
        if start > 0 && (whole(lang.denies) || all() || refuted() || (no || again) && !own) {
            take(before);
        }
        for i in start..end {
            // "São 50, não, 60", but "são 50, não 60".
            let alone =
                |n: usize| i == start && i + n == end || !k[i - start..][..n].iter().all(|k| no_word(k));
            let Some(n) = takes(lang.corrects, &k[i - start..]).filter(|n| alone(*n)) else {
                continue;
            };
            if start > 0 {
                take(i..i + n);
            }
            let old = if i > start { start..i } else { clause(start)..start };
            let next = (i + n..words.len())
                .find(|i| words[*i].stop.is_some())
                .map_or(words.len(), |i| i + 1);
            if counts(old.clone()) && counts(i + n..next) {
                take(old);
            }
        }
        start = end;
    }
    v
}
/// Without "né", ", tá," and whatever else is said while the next word comes.
fn without_noise<'a>(s: &'a [Tok], lang: &Lang) -> Vec<&'a Tok> {
    /// "Primeiro mede, depois corta, nunca o contrário"
    const PASSING: &str = "nunca|não o|ao contrário|inverso / never|not the other way around|round? / nunca|\
                           no al revés|contrario";
    let mut out: Vec<&Tok> = vec![];
    // "Tem três modos: claro, escuro e automático"
    let mut named = false;
    // "São cinco vogais: a, e, i, o e u"
    let mut letter = false;
    for group in s.split_inclusive(|t| t.stop.is_some()) {
        let was = std::mem::replace(&mut named, group.last().is_some_and(|t| t.colon));
        let one = matches!(group, [t] if t.key.chars().count() == 1);
        let was = std::mem::replace(&mut letter, one) && one || was;
        if takes(PASSING, &keys(&group.iter().collect::<Vec<_>>())) == Some(group.len()) {
            continue;
        }
        // "Es porque es bueno", "são duas contas, uma pessoal e outra da empresa"
        let says = matches!(group, [.., a, b] if lang.is(&a.key, "é|es|is|its") && lang.is(&b.key, "bom|\
             bueno|good")
            || a.key == "uma" && b.key == "pessoal");
        if !was
            && !says
            && group
                .iter()
                .all(|t| lang.is(&t.key, lang.apart) || lang.is(&t.key, lang.fillers))
        {
            continue;
        }
        out.extend(group.iter().filter(|t| !lang.is(&t.key, lang.fillers)));
    }
    out
}

// ------------------------------------------------------------------------------------- what can be shown

/// Letters that are read at a glance.
const MOST_CHARS: usize = 72;

pub fn letters(s: &[&Tok]) -> usize {
    s.iter().map(|t| t.text.chars().count() + 1).sum()
}
/// Carries something of what is said: not an article, a pronoun or the like.
pub fn means(t: &Tok, lang: &Lang) -> bool {
    t.is_number() || t.key.chars().count() >= 3 && !lang.is_weak(&t.key)
}
pub fn has_content(s: &[&Tok], lang: &Lang) -> bool {
    s.iter().any(|t| means(t, lang))
}
/// `r` without the words with which a sentence goes on from the one before.
pub fn without_leads(w: &[&Tok], mut r: Range<usize>, lang: &Lang) -> Range<usize> {
    const LOOKED_AT: &str =
        "o|a|os|as|um|uma|no|na|nos|nas|pro|pra|se|qual|quanto|quantos|quantas|onde|el|la|los|las|un|una|al|\
         si|cuál|cuánto|cuántos|cuántas|dónde";
    let from = r.start;
    let leads = |i: usize| lang.is(&w[i].key, lang.leads);
    while r.start < r.end {
        let (i, key) = (r.start, w[r.start].key.as_str());
        let next = w[i].stop.is_none().then(|| w[..r.end].get(i + 1)).flatten();
        // "Olha a data limite" tells what to do, and "só compra quando ficar verde" says when; "só que" and
        // "olha, …" are nothing.
        let says = match key {
            "olha" | "olhem" | "olhe" | "mira" | "miren" => next.is_some_and(|t| lang.is(&t.key, LOOKED_AT)),
            "só" | "solo" | "sólo" => next.is_some() && !leads(i + 1),
            // "Bom atendimento", "bem passada", "well done"
            "bom" | "bem" | "bueno" | "bien" | "well" => {
                next.is_some_and(|t| means(t, lang)) && !leads(i + 1)
            }
            // "É mentira que…", "é aí que mora o problema"
            "é" | "es" => {
                let said = |t: &&Tok| lang.is(&t.key, lang.lies) || lang.is(&t.key, "aí|assim|ahí|así");
                let that = w[..r.end]
                    .get(i + 2)
                    .is_some_and(|t| lang.is(&t.key, "que|donde"));
                next.is_some_and(said) && that
            }
            // "Ou é barato ou é bom"
            "ou" | "o" | "or" => (i + 2..r.end).any(|j| w[j].key == key),
            _ => false,
        };
        // "Aí sim você tem um preço"
        let yes = i > from && lang.is(key, "sim|sí|yes");
        if says || !leads(i) && !yes {
            break;
        }
        r.start += 1;
    }
    r
}
/// Whether the word `i` is a "que" after which only more is said of what is before it: "o pedido que |
/// atrasa". After "a gente viu que" something begins that stands by itself.
pub fn describes(w: &[&Tok], i: usize) -> bool {
    const TOLD: &str =
        "acho|acha|acham|achei|vi|viu|vimos|viram|vejo|vê|veja|descobri|descobriu|descobrimos|percebi|\
         percebeu|percebemos|sei|sabe|sabem|sabemos|sabia|disse|disseram|digo|diz|dizem|dizer|falei|falou|\
         falo|fala|falam|mostra|mostrou|mostram|significa|lembra|lembro|parece|garanto|garante|acontece|\
         aprendi|aprendeu|entendi|entendeu|entende|calculei|calculou|calculamos|notei|notou|nota|repara|\
         repare|concluí|confirma|confirmou|estima|estimam|imagina|acredito|acredita|verdade|certeza|claro|\
         óbvio|é|era|foi|será|só|sendo|já|ainda|agora|mesmo|até|para|depois|antes|assim|tanto|desde|sempre|\
         então|quanto|think|thinks|thought|know|knows|knew|see|sees|saw|seen|find|found|realize|realized|\
         realise|realised|notice|noticed|say|says|said|saying|show|shows|showed|mean|means|meant|is|was|\
         believe|learned|learnt|figured|tell|tells|told|out|guess|remember|imagine|estimate|estimated|sure|\
         clear|true|so|now|fact|creo|cree|vio|veo|ve|sé|saben|sabía|dije|dijo|dice|dicen|descubrí|descubrió|\
         noté|notó|muestra|mostró|parece|es|fue|aprendí|entendí|calculé|calculó|recuerda|resulta|claro|\
         verdad|seguro|así|ya|hasta|siempre";
    let is = |t: &Tok, list: &str| list.split('|').any(|x| x == t.key);
    i > 0 && is(w[i], "que|that") && w[i - 1].stop.is_none() && !is(w[i - 1], TOLD)
}
/// The same after a verb or a colon. There "olha pros dois lados" and "well done" are what is told, and only
/// what a comma sets apart says nothing.
pub fn without_joints(w: &[&Tok], mut r: Range<usize>, lang: &Lang) -> Range<usize> {
    const JOINS: &str = "e|mas|que|porque|pois|então|and|but|that|because|y|pero|porque|pues|entonces";
    let told = r.start > 0 && w[r.start - 1].colon;
    while r.len() > 1 && lang.is(&w[r.start].key, lang.leads) {
        if !lang.is(&w[r.start].key, JOINS) && (told || w[r.start].stop.is_none()) {
            break;
        }
        r.start += 1;
    }
    r
}
/// What the words `r` begin with, up to `most` of them and to where a clause ends; or to where it can be cut.
pub fn excerpt(w: &[&Tok], r: Range<usize>, most: usize, lang: &Lang) -> Option<Range<usize>> {
    beginning(w, without_leads(w, r, lang), most, lang)
}
/// All of the words `r`, when they are not too many and need nothing of what comes after them.
pub fn whole(w: &[&Tok], r: Range<usize>, most: usize, lang: &Lang) -> Option<Range<usize>> {
    let fits = r.len() <= most && letters(&w[r.clone()]) <= MOST_CHARS;
    let on = open(w, r.end - 1, lang)
        || splits(w, r.start, r.end, w.len(), lang)
        || waits(w, r.start, r.end, lang);
    (fits && !on && !depends(w, r.end, lang)).then_some(r)
}
/// Whether something has to come after the word `i`.
fn open(w: &[&Tok], i: usize, lang: &Lang) -> bool {
    // "Trinta por cento pra cada um"
    let each = i > 0 && lang.is(&w[i - 1].key, "cada|só|solo|sólo") && lang.is(&w[i].key, "um|uma|un|una");
    // "Dos" is "of the" in one language and two in another.
    lang.is(&w[i].key, OPEN) && !lang.counts(&w[i].key) && !each
}
/// Whether the last clause of the words from `from` to `n` says when, and what happens then comes after it: "a
/// segurança, então se você não tem óculos, | para o vídeo".
fn waits(w: &[&Tok], from: usize, n: usize, lang: &Lang) -> bool {
    const IF: &str = "se|quando|enquanto|si|cuando|mientras|if|when|while|unless";
    let last = (from..n - 1).rev().find(|i| w[*i].stop.is_some());
    let last = last.map_or(from, |i| i + 1);
    let skipped = |i: &usize| lang.is(&w[*i].key, lang.leads) || lang.is(&w[*i].key, "pues|since");
    let first = (last..n).find(|i| !skipped(i));
    // "De cada dez pessoas que eu atendo, | umas sete chegam…"
    let of = |i: usize| takes(lang.out_of, &keys(&w[i..n])).is_some();
    n < w.len() && w[n - 1].stop.is_some() && first.is_some_and(|i| lang.is(&w[i].key, IF) || of(i))
}
/// The same as `excerpt`, from the first word of `r` on.
pub fn beginning(w: &[&Tok], r: Range<usize>, most: usize, lang: &Lang) -> Option<Range<usize>> {
    let (from, to) = (r.start, r.end);
    let fits = |n: &usize| *n - from <= most && letters(&w[from..*n]) <= MOST_CHARS;
    let closed = |n: &usize| !open(w, *n - 1, lang) && !splits(w, from, *n, to, lang);
    // "Se não tá ligado, | não é agenda"
    let told = |n: &usize| *n == to || !waits(w, from, *n, lang);
    let clause = (from + 1..=to).filter(|n| w[n - 1].stop.is_some() || *n == to);
    let whole = clause.filter(fits).filter(closed).filter(told).max();
    let cut = || {
        // "Custa 50 | por mês"
        let counted = |n: usize| w[n - 1].is_number() || lang.counts(&w[n - 1].key) || w[n].is_number();
        let after = |n: usize| counted(n) || counted(n - 1);
        let joint =
            |n: &usize| lang.is(&w[*n].key, lang.joints) && !lang.is_weak(&w[n - 1].key) && !after(*n);
        (from + 4..to).filter(fits).filter(joint).max()
    };
    // One word of a sentence that goes on is not what it says. And a part of what must not be done is another
    // thing: "não salve | com esse nome".
    let denies = |n: &usize| w[from..*n].iter().any(|t| lang.is(&t.key, lang.turns));
    let end = whole
        .filter(|n| *n > from + 1 || to == from + 1)
        .or_else(|| cut().filter(|n| !denies(n)))?;
    (has_content(&w[from..end], lang) && !depends(w, end, lang)).then_some(from..end)
}
/// Whether the words before `end` are only true with the ones after them: "é de graça | se você indicar 3
/// amigos", "a garantia é de 10 anos, | mas só no motor".
pub fn depends(w: &[&Tok], end: usize, lang: &Lang) -> bool {
    let rest = keys(&w[end..]);
    let joined = end > 0 && w[end - 1].stop.is_none();
    let begins = |list: &str| takes(list, &rest).is_some();
    // "…, se você não tem equipe", and nothing after it that would be true then.
    let last = || w.len() - end <= 6 && !w[end..w.len() - 1].iter().any(|t| t.stop.is_some());
    begins(lang.unless) || begins(lang.limited) || begins(lang.given) && (joined || last())
}
/// Whether the comma before word `n` is one of an enumeration that goes on: "a média, | a mediana e a moda",
/// "em Minas, | São Paulo, Rio e Espírito Santo".
pub fn splits(w: &[&Tok], from: usize, n: usize, to: usize, lang: &Lang) -> bool {
    if n >= to || w[n - 1].stop != Stop::Comma {
        return false;
    }
    let last = (from..n - 1)
        .rev()
        .find(|i| w[*i].stop.is_some())
        .map_or(from, |i| i + 1);
    let ends = |i: usize| (i..to).find(|i| w[*i].stop.is_some()).map_or(to, |i| i + 1);
    let mut next = n..ends(n);
    let joined = |r: &Range<usize>| {
        let mut inside = (r.start + 1..r.end - 1).map(|i| w[i].key.as_str());
        inside.any(|k| lang.is(k, lang.and) || lang.is(k, lang.or))
    };
    while !joined(&next) && next.len() <= 2 && next.end < to {
        next = next.end..ends(next.end);
    }
    // "A gente trabalha com pão, bolo e salgado": the first one may have words before it.
    (n - last <= 4 || next.start > n) && next.len() <= 6 && joined(&next)
}
/// Whether word `w` is what is done, by its ending: "medir", "measuring".
pub fn acts(w: &str, lang: &Lang) -> bool {
    const NOT: &str =
        "qualquer|mulher|lugar|celular|quer|quiser|puder|tiver|estiver|cualquier|mujer|ayer|thing|nothing|\
         something|anything|everything|morning|evening";
    let ends = |list: &[&str]| list.iter().any(|e| w.ends_with(e));
    let does = match lang.code {
        "en" => w.len() > 4 && ends(&["ing"]),
        _ => w.chars().count() > 2 && ends(&["ar", "er", "ir", "ôr"]),
    };
    does && !lang.is(w, NOT)
}
/// Something has to come after these, in any of the languages.
pub const OPEN: &str = "a|o|os|as|um|uma|de|da|do|das|dos|em|no|na|nos|nas|num|numa|por|pra|pro|para|com|\
                    sem|e|ou|que|se|mas|ao|an|the|of|in|on|at|by|for|to|with|without|and|or|if|but|el|la|\
                    los|las|un|una|del|al|en|con|sin|y|si|pero|é|são|is|are|es|son";

/// The words as they are read: the first with a capital letter, and the commas between them.
pub fn say(s: &[&Tok]) -> String {
    say_marking(s, 0..0)
}
/// What goes on from what is over it.
pub fn say_on(s: &[&Tok]) -> String {
    write(s, 0..0, false)
}
/// With the words `marked` in the colour of the brand.
pub fn say_marking(s: &[&Tok], marked: Range<usize>) -> String {
    write(s, marked, true)
}
fn write(s: &[&Tok], marked: Range<usize>, capital: bool) -> String {
    let mut out = String::new();
    for (i, t) in s.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        if i == marked.start && !marked.is_empty() {
            out.push('*');
        }
        match t.text.chars().next() {
            // "pH" and "iPhone" have their own.
            Some(c) if i == 0 && capital && !t.text[c.len_utf8()..].contains(char::is_uppercase) => {
                out.extend(c.to_uppercase());
                out += &t.text[c.len_utf8()..];
            }
            _ => out += &t.text,
        }
        if i + 1 == marked.end && !marked.is_empty() {
            out.push('*');
        }
        if t.stop == Stop::Question {
            out.push('?');
        } else if t.stop.is_some() && i + 1 < s.len() {
            out.push(',');
        }
    }
    out
}
/// The word that carries a sentence: the last one that means something, unless another was said much louder.
pub fn strongest(s: &[&Tok], lang: &Lang) -> Range<usize> {
    let means = |t: &Tok| t.is_number() || t.key.chars().count() >= 4 && !lang.is_weak(&t.key);
    let Some(last) = s.iter().rposition(|t| means(t)).filter(|_| s.len() > 1) else {
        return 0..0;
    };
    let louder = |a: &usize, b: &usize| s[*a].loud.total_cmp(&s[*b].loud);
    let loudest = (0..s.len())
        .filter(|i| means(s[*i]))
        .max_by(louder)
        .unwrap_or(last);
    let i = if s[loudest].loud > s[last].loud + 1.2 {
        loudest
    } else {
        last
    };
    i..i + 1
}
