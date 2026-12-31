//! Numbers alone, and what goes from one to another.

use super::lexicon::{takes, Lang};
use super::lists::begins_to_tell;
use super::quantity::{in_figures, quantities, Kind, Quantity, OF_THEM};
use super::words::{
    depends, describes, excerpt, guessed, guessed_low, has_content, letters, means, say, say_on, splits,
    without_leads, Sentence, Tok, OPEN,
};
use super::{icons, phrase, Draft};
use crate::figure::plain;
use crate::model::{Highlight, HighlightLook};
use std::ops::Range;

/// `last` is the sentence before this one.
pub fn numbers(s: &Sentence, last: Option<&Sentence>, lang: &Lang, out: &mut Vec<Draft>) {
    const THAN: &str = "do que / de lo que / than / mesma|misma coisa|cosa que";
    let (mut all, names) = quantities(&s.words, lang);
    if all.is_empty() || s.question {
        return;
    }
    let k = s.keys();
    if let Some(d) = change(s, &all, lang).or_else(|| against(s, &all, lang).map(Some)) {
        out.extend(d);
        return;
    }
    // "Em 1 ano isso dá mais de 500 horas": the year is not another value.
    let within = |q: &Quantity| {
        q.kind == Kind::Time
            && q.words
                .start
                .checked_sub(1)
                .is_some_and(|i| lang.is(k[i], lang.within))
    };
    if !all.iter().all(within) {
        all.retain(|q| !within(q));
    }
    // "Prefiro pagar 100 agora do que 500 depois": neither says anything without the other.
    let held = |a: &Quantity, b: &Quantity| {
        let end = b.words.start;
        (a.words.end..end).any(|i| takes(THAN, &k[i..end]).is_some())
    };
    if all.iter().zip(all.iter().skip(1)).any(|(a, b)| held(a, b)) {
        return;
    }
    if let Some((i, d)) = range(s, &all, lang) {
        // "Pra criança de 3 a 6 anos eu recomendo no máximo 1 hora", "everyone between 18 and 25 pays 10
        // dollars": how old they are is not the point.
        let who = &all[i + 1];
        let bare = who.kind == Kind::Bare && all.iter().any(|q| q.kind == Kind::Money);
        let ages = bare || lang.is(who.unit(), "anos|years|años|years old");
        if all.len() == 2 || !ages {
            out.push(d);
            return;
        }
        all.drain(i..i + 2);
    }
    let parts = with_parts(s, &all, lang);
    if let Some(d) = of_those(s, &parts, lang).or_else(|| share(s, &parts, lang)) {
        out.extend(d);
        return;
    }
    let worth = s.words.iter().any(|t| lang.is(&t.key, lang.worth));
    let mut values: Vec<f64> = all.iter().map(|q| q.value).collect();
    values.sort_unstable_by(f64::total_cmp);
    values.dedup();
    let said_again = values.len() < all.len();
    let bonus = |yes: bool, by: f32| if yes { by } else { 0.0 };
    let places: Vec<_> = all.iter().map(|q| place(s, q, &all, lang)).collect();
    let same = |a: &Quantity, b: &Quantity| {
        let of = a.kind == b.kind || a.kind == Kind::Bare || b.kind == Kind::Bare;
        a.words != b.words && a.value == b.value && of
    };
    for (q, at) in all.iter().zip(&places) {
        let Some((before, mut after)) = at.clone() else {
            continue;
        };
        // "São três passos | abrir a conta, fazer o depósito…": what comes after it are the steps.
        let goes_on = s.words[q.words.end - 1].stop.is_none() && lang.is(q.unit(), lang.listed);
        if goes_on && begins_to_tell(&k, q.words.end, lang).is_some() {
            continue;
        }
        let (mut title, mut length) = (say(&s.words[before.clone()]), s.clause(q.words.start).len());
        // "São 200 por mês, então dá | 2.400 por ano": the others are what it was calculated from.
        let clause = s.clause(q.words.start).start..q.words.start;
        // "No final, | tinha dado 29.600"
        let after_all = (clause.start.checked_sub(1).map(|i| s.clause(i)))
            .is_some_and(|c| takes(AFTER_ALL, &k[c.clone()]) == Some(c.len()));
        let so = after_all
            || clause.start > 0
                && takes(SO, &k[clause.clone()]).is_some_and(|n| clause.start + n + 2 > clause.end);
        let mut lonely = false;
        if alone(s, &before, &after, lang) {
            // "No total foram 23 dias com ela parada, 23 dias": the first one says of what.
            // But in "que dá 10 dias, então você recebe os outros 10 em dinheiro" those are others.
            let told = |x: &(&Quantity, &Option<Around>)| {
                let as_much = q.kind == Kind::Bare || q.kind == x.0.kind;
                as_much && same(q, x.0) && x.1.as_ref().is_some_and(|(a, b)| !alone(s, a, b, lang))
            };
            if all.iter().zip(&places).any(|x| told(&x)) {
                continue;
            }
            // "Se der umas 4 horas de sol por dia, 4 horas, já dá pra plantar"
            let first = |p: &Quantity| p.kind == q.kind || p.words.start < q.words.start;
            let of = all.iter().filter(|p| same(q, p) && first(p));
            let of = of.map(|p| rest_of_clause(s, p.words.end, 9, lang));
            // "Dá 23 por dia, 23 questões"
            let rate = |r: &Range<usize>| takes(RATE, &k[r.clone()]).is_some();
            let mut of = of.into_iter();
            if let Some(of) = of.find(|r| has_content(&s.words[r.clone()], lang) || rate(r)) {
                after = of;
            } else if let Some(c) = context(s, q, last, lang) {
                title = c;
            } else {
                lonely = q.kind != Kind::Percent && !so;
            }
        } else if before
            .clone()
            .all(|i| lang.is(k[i], GIVES) || lang.is(k[i], lang.he))
        {
            // "Com a planilha, leva 5 minutos", "nas pessoas de 50 anos, 60% tinha o mesmo"
            let told = context(s, q, last, lang).filter(|_| !before.is_empty() || framed(s, q, lang));
            title = told.unwrap_or(title);
        } else if let Some(x) = all.iter().zip(&places).find(|x| same(q, x.0)) {
            // What is said again alone is stressed.
            length = length.min(x.1.as_ref().map_or(length, |_| s.clause(x.0.words.start).len()));
        }
        let base = match q.kind {
            Kind::Percent => 3.0,
            Kind::Money => 2.7,
            Kind::Times => 2.4,
            Kind::Thing => 1.7,
            Kind::Time => 1.5,
            Kind::Bare => 0.7,
        };
        // "Uns 30": nobody counted them.
        let rough = q
            .words
            .start
            .checked_sub(1)
            .is_some_and(|i| lang.is(&s.words[i].key, lang.about));
        // "No máximo 3": what must not be left is a rule, however small it is.
        let limit = bound(s, q.words.start, &[lang.limits], lang).is_some();
        let few = !limit && q.value < 10.0 && matches!(q.kind, Kind::Thing | Kind::Time | Kind::Bare);
        // "Não aquela lista de 30 regras"
        let not = (s.clause(q.words.start).start..q.words.start.saturating_sub(1))
            .any(|i| lang.is(k[i], lang.not) && lang.is(k[i + 1], lang.this));
        // "Trinta e oito por cento" is as short as "38%".
        let more = q.words.len().saturating_sub(2);
        let short = match (s.words.len() - more, length.saturating_sub(more)) {
            (..=5, _) => 1.2,
            (..=9, _) => 0.7,
            (_, ..=6) => 0.5,
            _ => 0.0,
        };
        // "100% certo" is a way of speaking; "100% das vagas" is not.
        let whole = q.kind == Kind::Percent && q.value == 100.0;
        let of = s.words.get(q.words.end).is_some_and(|t| lang.is(&t.key, OF));
        let score = base - bonus(whole && !of, 2.0)
            + short
            + bonus(q.value >= 1000.0, 0.5)
            + bonus(worth, 0.8)
            + bonus(said_again, 0.7)
            + bonus(limit, 0.9)
            + bonus(so && all.len() > 1, 0.9)
            - bonus(few, 0.8)
            - bonus(rough, 0.8)
            - bonus(not, 2.0)
            - bonus(lonely, 0.6)
            - 0.9 * (values.len() - 1) as f32
            - 0.8 * names as f32;
        let icon = icons::of_number(q.kind, &s.words, lang);
        let what = Highlight {
            look: HighlightLook::Number,
            kicker: title,
            text: q.text(),
            detail: say_on(&s.words[after.clone()]),
            // "Subiu -5%"
            icon: if q.value < 0.0 && icon == "trending-up" {
                ""
            } else {
                icon
            }
            .into(),
            ..Highlight::default()
        };
        let from = if before.is_empty() {
            q.words.start
        } else {
            before.start
        };
        let beat = s.words[q.words.start].at.start;
        let end = after.end.max(q.words.end);
        out.push(Draft::new(score, s, from..end, what, vec![beat], lang).made_of(s, &q.words));
    }
}
/// What is said before a number and after it.
type Around = (Range<usize>, Range<usize>);
/// The words before and after the number `q` that go with it. `None` when it is not to be shown.
fn place(s: &Sentence, q: &Quantity, all: &[Quantity], lang: &Lang) -> Option<Around> {
    let k = s.keys();
    // "É mito que 90%…", "se cair 10%, …", "pra cada real investido, voltam 4", "antes custava 100, hoje…"
    if unsure(s, &q.words, lang) || only_was(s, q, lang) || loose(s, q, all, lang) {
        return None;
    }
    // "De duas a 3 aulas", "três das 5 lojas": the other one was not read.
    let at = q.words.start;
    let of = |i: usize| lang.is(k[i], lang.to) || lang.is(k[i], "das|dos|of|de|a|to");
    let half = |i: usize| of(i) && i > 0 && lang.counts(k[i - 1]) && s.words[i - 1].stop.is_none();
    if (1..=2).any(|n| at > n && half(at - n) && (n == 1 || lang.is(k[at - 1], "the|these|those|las|los"))) {
        return None;
    }
    // "Economiza 20 ou 30 por cento", "de 20 e 30 reais": one of the two is not all of it.
    let two = at > 1 && (lang.is(k[at - 1], lang.or) || lang.is(k[at - 1], lang.and));
    if two && s.words[at - 2].stop.is_none() && s.words[at - 1].stop.is_none() {
        let bare = |p: &Quantity| p.words.end == at - 1 && p.kind == Kind::Bare;
        let one = lang.is(k[at - 1], lang.or) && (lang.counts(k[at - 2]) || lang.is(k[at - 2], lang.one));
        if one || all.iter().any(bare) {
            return None;
        }
    }
    // "Caiu de 10 mil pra 8": that is only where it began.
    let next = k
        .get(q.words.end)
        .filter(|_| s.words[q.words.end - 1].stop.is_none());
    let from = q
        .words
        .start
        .checked_sub(1)
        .is_some_and(|i| lang.is(k[i], lang.from));
    if from && next.is_some_and(|w| lang.is(w, lang.to)) {
        return None;
    }
    // "De 900 reais, sobrou 100": what matters is the other one.
    if of_all(s, q, lang).is_some() {
        return None;
    }
    // "A taxa é de 2,99%, | mais 40 centavos por venda": it is said with the other one.
    let own = s.clause(at).start;
    let other = |p: &Quantity| p.words.end <= own && s.clause(own - 1).start < p.words.end;
    if own > 0 && own + 1 == at && lang.is(k[own], "mais|plus|más") && all.iter().any(other) {
        return None;
    }
    let (mut before, mut after) = around(s, q, all, lang)?;
    // "A segunda custa 30": the second what?
    let nth = |i: usize| lang.ordinals.iter().any(|o| lang.is(k[i], o));
    let only_nth = before
        .clone()
        .all(|i| nth(i) || lang.is(k[i], COSTS) || !means(s.words[i], lang));
    if before.clone().any(nth) && only_nth && !has_content(&s.words[after.clone()], lang) {
        return None;
    }
    // "Pra cada real que eu coloco em anúncio voltam 4"
    let first = if before.is_empty() {
        q.words.start
    } else {
        before.start
    };
    if (s.clause(q.words.start).start..first).any(|i| takes(EACH, &k[i..first]).is_some()) {
        return None;
    }
    // "50%, mas só na segunda unidade": with all of it, or not at all.
    if let Some(c) = condition(s, after.end, lang) {
        after.end = c.end;
        if after.len() > 11 || letters(&s.words[after.clone()]) > 72 {
            return None;
        }
    }
    // "Você ganha 500 reais se indicar 10 amigos"
    if depends(&s.words, after.end, lang) {
        return None;
    }
    // "This is the $45 one", "só 6% deu, deu café especial"
    const NONE: &str =
        "one|ones|deu|deram|dá|dão|é|são|foi|foram|is|are|was|were|es|son|fue|fueron|dio|dieron";
    if k[after.clone()].iter().all(|w| lang.is(w, NONE)) {
        after.end = after.start;
    }
    // "Se você atrasar, você perde 20% do desconto": with what it depends on, or not at all. When only "dá"
    // is before the number, `context` finds it.
    const IF: &str = "se|caso|si|if|unless";
    const MOST: usize = 60;
    let says = before
        .clone()
        .any(|i| !lang.is(k[i], GIVES) && !lang.is(k[i], lang.he));
    let given = own
        .checked_sub(1)
        .map(|i| without_leads(&s.words, s.clause(i), lang).start);
    // "Se hizo la campaña" is not a condition.
    let cond = |i: usize| lang.is(k[i], IF) && !(lang.code == "es" && k[i] == "se");
    if let Some(i) = given.filter(|i| says && *i < own.min(before.start) && cond(*i)) {
        before.start = i;
        if letters(&s.words[before.clone()]) > MOST {
            return None;
        }
    }
    Some((before, after))
}
/// Whether nothing that is said beside a number tells of what it is.
fn alone(s: &Sentence, before: &Range<usize>, after: &Range<usize>, lang: &Lang) -> bool {
    before.is_empty() && !has_content(&s.words[after.clone()], lang)
}
/// What the number `q` is of, when it is said alone or only after a verb. `last` is the sentence before.
fn context(s: &Sentence, q: &Quantity, last: Option<&Sentence>, lang: &Lang) -> Option<String> {
    const MOST: usize = 7;
    const LETTERS: usize = 42;
    const IS: &str = "é|são|foi|foram|deu|dá|dava|dão|deram|is|are|was|were|es|son|fue|fueron|da|dan|dio";
    const HOW_MANY: &str = "quanto|quantos|quanta|quantas|cuánto|cuántos|cuánta|cuántas";
    /// "Antes o frete era grátis, agora custa 30 reais"
    const TURNS: &str = "mas|porém|só|agora|e|but|now|and|pero|ahora|y";
    /// "Sem brincadeira, custou 900 reais"
    const NOTHING: &str =
        "sem brincadeira|mentira|exagero|dúvida|zoeira|sacanagem|noção|comentários|enrolação|frescura / na \
         verdade|real|moral|boa|lata / no fundo|geral|fim|final|duro|entanto / com certeza / com todo? \
         respeito / em média|geral|tese|compensação / em outras palavras / por outro lado / se liga|prepara|\
         segura / se não me? engano / se você|vocês? quer|quiser|querem|quiserem saber / se for ver / se \
         bem que / se alguém perguntar / depois eu? falo|conto|explico|mostro / antes que alguém|você|vocês \
         / desde já / in fact|general|theory|total|all|short / in other words / in any case / at least|most|\
         all / at the end of the day / on the other hand / on top of that / with that said / with all due / \
         if youre wondering|curious / if you must|want|wanna know / since you asked / before anyone|you ask|\
         asks / when i say / by the way / without a? doubt|joke / en serio|general|realidad|promedio|total|\
         cambio|fin / en otras palabras / sin duda|broma|exagerar|embargo / si quieres|quieren saber|\
         saberlo / antes de que pregunten|preguntes / desde ya / al final";
    // "No" is "in the" in one language and "not" in another.
    let frames = match lang.code {
        "pt" => "se|quando|com|sem|na|no|nas|nos|em|num|numa|hoje|antes|depois|desde",
        "es" => "si|cuando|con|sin|en|hoy|antes|después|desde|al",
        _ => "if|when|with|without|in|on|at|after|before|today|since|by",
    };
    let (w, k) = (&s.words[..], s.keys());
    let clause = s.clause(q.words.start).start;
    let says = without_leads(w, clause..q.words.start, lang);
    let gives = |i: usize| lang.is(k[i], GIVES);
    if !says
        .clone()
        .all(|i| gives(i) || lang.is(k[i], lang.about) || lang.is(k[i], lang.he))
    {
        return None;
    }
    let fits = |v: &[&Tok]| (1..=MOST).contains(&v.len()) && letters(v) <= LETTERS && has_content(v, lang);
    if clause == 0 {
        // "Sabe quanto que sobrava? | 85 centavos"
        let l = last.filter(|l| l.question)?;
        let lk = l.keys();
        let asks = |i: &usize| lang.is(lk[*i], HOW_MANY) || takes("how much|many|long", &lk[*i..]).is_some();
        let from = (0..lk.len()).rev().find(asks)?;
        let mut asked: Vec<&Tok> = l.words[from..].to_vec();
        if lk.get(from + 1).is_some_and(|w| lang.is(w, "que")) {
            asked.remove(1);
        }
        // "Quanto custa e quanto tempo leva? | 300 reais"
        let one =
            l.clause(from).end == lk.len() && asked.len() > 1 && (0..lk.len()).filter(asks).count() == 1;
        let has = |list: &str| asked.iter().any(|t| lang.is(&t.key, list));
        let time = has("tempo|tiempo|long|demora|demorou|demoram|tarda|tardó|tardan") || has(lang.time);
        let price = has(
            "custa|custou|custam|cuesta|costó|cuestan|cost|costs|cobra|cobrou|charge|paga|pagou|pay|vale",
        );
        let each =
            lang.is(lk[from], "quantos|quantas|cuántos|cuántas") || lk[from..].starts_with(&["how", "many"]);
        let one = one
            && match q.kind {
                Kind::Time => time,
                Kind::Money => !time && !each,
                Kind::Percent => !time && !price,
                Kind::Thing | Kind::Times if each => asked.iter().any(|t| t.key == q.unit()),
                Kind::Thing | Kind::Times => !time && !price,
                Kind::Bare => true,
            };
        let opens = if lang.code == "es" { "¿" } else { "" };
        return (one && fits(&asked)).then(|| format!("{opens}{}", say(&asked)));
    }
    if (clause..says.start).any(|i| lang.is(k[i], TURNS)) || lang.is(k[clause - 1], "não|not|no") {
        return None;
    }
    // With the verb, when it says more than that it is so: "custou", "it takes".
    let verb = says.clone().any(|i| gives(i) && !lang.is(k[i], IS));
    let verb: Vec<&Tok> = says
        .filter(|i| verb && !lang.is(k[*i], lang.about))
        .map(|i| w[i])
        .collect();
    // "Com a planilha, leva | 5 minutos", "eu comprei uma câmera, que custou | 900 reais"
    let told = |r: Range<usize>, joint: &str| {
        let mut v = say(&w[r]) + if verb.is_empty() { "" } else { joint };
        for t in &verb {
            v.push(' ');
            v += &t.text.to_lowercase();
        }
        v
    };
    let before = without_leads(w, s.clause(clause - 1), lang);
    let frames = !before.is_empty() && lang.is(k[before.start], frames);
    // "Antes o estacionamento era de graça, custa 3 reais"
    let then = |i: usize| lang.is(k[i], "antes") && !lang.is(k[i + 1], "de|da|do|das|dos|del|que");
    let frames = frames && !then(before.start);
    let frames = frames && takes(NOTHING, &k[before.clone()]).is_none();
    // "Se você faz entrega é mil, 1.500 no máximo"
    let counts = before.clone().any(|i| w[i].is_number() || lang.counts(k[i])) && !framed(s, q, lang);
    // "Podem vender um terço, que dá | 10 dias", "se o cadastro tiver certinho, dá | 3 minutos"
    let which = lang.is(k[clause], WHICH);
    if (frames || which) && fits(&w[before.clone()]) && !counts {
        // "A taxa, que custa | 90 reais" is "a taxa custa".
        let joint = match (which, which && thing(s, &before, lang)) {
            (true, true) => String::new(),
            (true, false) => format!(", {}", w[clause].text),
            _ => ",".into(),
        };
        return Some(told(before, &joint));
    }
    // "A obra, com o tanque e a prensa, deu | 31 mil". But "o aluguel, fora o condomínio, custa 900 reais" is
    // not all of the rent.
    let first = without_leads(w, s.clause(0), lang);
    let more = first.end..clause;
    let with = more.is_empty()
        || lang.is(k[more.start], WHICH)
        || lang.is(
            k[without_leads(w, more.clone(), lang).start.min(clause)],
            "com|with|con",
        );
    let fine = first.end <= clause && with && fits(&w[first.clone()]) && thing(s, &first, lang);
    fine.then(|| told(first, ""))
}
/// Whether it is said of whom the number `q` is, right before it: "nas pessoas de 50 anos, | 60% tinha…".
fn framed(s: &Sentence, q: &Quantity, lang: &Lang) -> bool {
    const AMONG: &str = "na|no|nas|nos|entre|dentre|in|among|for|en";
    let clause = s.clause(q.words.start).start;
    let before = clause
        .checked_sub(1)
        .map(|i| without_leads(&s.words, s.clause(i), lang).start);
    q.kind == Kind::Percent && before.is_some_and(|i| i < clause && lang.is(&s.words[i].key, AMONG))
}
/// Whether the words `r` are only the name of something: "a obra", "só de delivery", but not somebody, nor
/// "a obra atrasou".
fn thing(s: &Sentence, r: &Range<usize>, lang: &Lang) -> bool {
    const THE: &str =
        "o|a|os|as|meu|minha|nosso|nossa|the|my|our|el|la|los|las|mi|nuestro|nuestra|de|do|da|dos|das|of|del";
    const JOINS: &str = "de|do|da|dos|das|com|sem|pra|para|of|for|with|del|con|sin";
    /// "O cliente, na hora de pagar, deu 50 reais"
    const WHO: &str =
        "cliente|clientes|moço|moça|homem|mulher|cara|menino|menina|pai|mãe|irmão|irmã|filho|filha|marido|\
         esposa|amigo|amiga|vizinho|vizinha|chefe|patrão|dono|dona|professor|professora|aluno|aluna|\
         pessoal|povo|governo|banco|guy|man|woman|boss|customer|client|friend|kid|son|daughter|mother|\
         father|brother|sister|teacher|bank|government|señor|señora|chico|chica|hombre|mujer|jefe|hijo|hija|\
         padre|madre|hermano|hermana|profesor|profesora|alumno|alumna|gobierno";
    let (w, k) = (&s.words[..], s.keys());
    let from = r.start + usize::from(lang.is(k[r.start], ONLY));
    let who = |i: usize| w[i].text.starts_with(char::is_uppercase) && i > 0 || lang.is(k[i], WHO);
    let after = |i: usize| i > from && (lang.is(k[i - 1], THE) || lang.is(k[i - 1], JOINS));
    from + 1 < r.end
        && lang.is(k[from], THE)
        && !(from..r.end).any(|i| who(i) || means(w[i], lang) && !after(i))
}
/// How often: "38 | por dia", "20 dollars | a month".
const RATE: &str = "por|per|a|al|la|ao|à|cada dia|mês|semana|hora|ano|minuto|pessoa|day|month|week|hour|\
                        year|minute|person|mes|año|persona";
const ONLY: &str = "só|somente|just|only|solo|sólo";
/// How a number begins that comes out of the ones before it.
const SO: &str =
    "então|logo isso? dá|são|deu|é|fica / isso|tudo dá|são|deu / ou seja / so|and thats / so its|youre / \
                  so you|we|i get|have / entonces eso|esto? son|da|es|queda / eso|esto son|da / o sea";
const AFTER_ALL: &str =
    "e|então|mas? no|ao|na final|fim|total|todo|verdade das? contas? / and|so|but? in the end|total / \
     y|entonces|pero? al|en final|total|realidad";
/// How much something is, or came to.
const GIVES: &str =
    "deu|dá|dava|dão|deram|custa|custou|custava|custam|fica|ficou|sai|saiu|é|são|foi|foram|costs|cost|was|is|\
     are|were|came|comes|to|da|dan|dio|cuesta|costó|es|son|fue|fueron|sale|salió|quedó|leva|levou|demora|\
     demorou|takes|took|tarda|tardó|lleva|llevó";
/// What a number may be of.
const OF: &str = "de|do|da|dos|das|of|del";
const EACH: &str = "pra|para|por|a|de|for|of|in|every cada|every|each";
/// "Até 2 horas antes": without it that says something else.
const WHEN: &str =
    "antes|depois|before|after|later|earlier|early|late|ago|atrás|después / mais|más cedo|tarde|\
                    temprano";
const COSTS: &str = "fica|vira|passa|custa|sai|costs|goes|sale|cuesta|queda|pasa";
const SOLD: &str =
    "sai|saem|saiu|saíram|fica|ficam|ficou|vai|vão|sale|salen|salió|queda|quedan|sell|sells|sold|goes|go";

/// Whether the number `q` is not told as something that is so, or not all that has to be known of it is
/// beside it.
fn unsure(s: &Sentence, q: &Range<usize>, lang: &Lang) -> bool {
    const IF: &str = "se|caso|quando|si|cuando|if|when|unless";
    let k = s.keys();
    let c = s.clause(q.start);
    let first = |c: &Range<usize>| without_leads(&s.words, c.clone(), lang).start;
    let said = |r: Range<usize>, list: &str| r.clone().any(|j| takes(list, &k[j..r.end]).is_some());
    // "Se você passar um pouquinho, até 20%, você paga uma diferença"
    let within = c.end < k.len() && c.start > 0 && c.len() <= 4 && {
        let before = s.clause(c.start - 1);
        let again = k[before.clone()].contains(&k[q.start]);
        lang.is(k[first(&before).min(k.len() - 1)], IF) && !again
    };
    // "Se o cadastro tiver certinho, dá 3 minutos" says what then, and "no mínimo 3" what must be.
    let to = bound(s, q.start, &[lang.limits], lang).unwrap_or(q.start);
    let says = has_content(&s.words[c.start..to], lang);
    let then = says || (c.start..to).any(|i| lang.is(k[i], GIVES));
    const MUST: &str = "no|como mínimo|máximo / mínimo|máximo de? / pelo menos / at least|most / a? \
                        minimum|maximum of? / al|por lo? menos";
    let within = within && !then && bound(s, q.start, &[MUST], lang).is_none();
    // "Pra formar 1 centímetro de solo, 1 centímetro, a natureza leva uns 400 anos": the other one is what is
    // told.
    let does =
        |w: &str| w.chars().count() > 2 && ["ar", "er", "ir", "or", "ôr"].iter().any(|e| w.ends_with(e));
    let to = without_leads(&s.words, 0..k.len(), lang).start.min(k.len() - 1);
    let to_do = lang.is(k[to], "pra|para") && k.get(to + 1).is_some_and(|w| does(w))
        || lang.code == "en" && k[to] == "to";
    let frame = s.clause(to);
    let only_for = to_do
        && k[frame.clone()].contains(&k[q.start])
        && s.words[frame.end..]
            .iter()
            .any(|t| t.is_number() && t.key != k[q.start]);
    lang.is(k[first(&c)], IF) && c.end < k.len()
        || only_for
        || within
        || said(c.start..q.start, lang.lies)
        || said(0..c.start, EACH)
        // "Quem disser que custa 300 reais tá mentindo"
        || said(q.end..s.clause(q.end - 1).end, lang.refutes)
}
/// Whether a number says something else when it is shown without what is around it.
fn loose(s: &Sentence, q: &Quantity, all: &[Quantity], lang: &Lang) -> bool {
    const GIVE: &str = "me dá|dê|empresta|passa / give|lend me / dame|deme|préstame";
    let k = s.keys();
    let at = q.words.start;
    let clause = without_leads(&s.words, s.clause(at), lang);
    // "De cada 100 reais que entram", "me dá 50 reais que eu resolvo"
    let every = |i: usize| {
        [lang.out_of, EACH]
            .iter()
            .any(|l| takes(l, &k[i..at]) == Some(at - i))
    };
    // But "a corrente você lubrifica a cada 500 quilômetros".
    let each = (at.saturating_sub(4)..at).any(|i| every(i) && (k[i] != "a" || all.len() > 1));
    let asked = clause.start < at && takes(GIVE, &k[clause.start..at]) == Some(at - clause.start);
    // "20, 25 reais", but not "94, 94 vezes".
    let before = all
        .iter()
        .find(|p| p.words.end == at && p.kind == Kind::Bare)
        .map(|p| p.value);
    let before = before.or_else(|| Some(lang.in_words(&s.words[at.checked_sub(1)?..at])?.0));
    let guess = at > 0 && s.words[at - 1].stop.is_some() && before.is_some_and(|v| v < q.value);
    let guess = guess || guessed(&s.words, at) || guessed_low(&s.words, &q.words);
    // "O imposto, que era de 6%, …"
    let was = lang.is(k[s.clause(at).start], WHICH) && used_to(s, s.clause(at).start..at, lang);
    // "A embalagem fala 500 gramas, mas vem 430"
    let next = s.clause(q.words.end - 1).end;
    let but = k.get(next).is_some_and(|w| lang.is(w, BUT)) && {
        let c = s.clause(next);
        all.iter().any(|p| c.contains(&p.words.start) && q.compares(p))
    };
    // "De 900 reais que eu coloquei no anúncio sobrou 100"
    let left = |p: &Quantity| p.words.start > at && p.value < q.value && q.compares(p);
    let of = clause.start < at
        && only_of(s, clause.start..at, lang)
        && all.iter().any(|p| clause.contains(&p.words.start) && left(p));
    // "…, depois é cinco reais a hora": it was free until then.
    let then = (s.clause(at).start..at)
        .rev()
        .find(|j| lang.is(k[*j], "depois|then|luego|después"));
    let goes = |w: &&str| lang.is_weak(w) || lang.is(w, COSTS);
    let later = q.kind == Kind::Money
        && then.is_some_and(|j| {
            j + 1 < at && !lang.is(k[j + 1], "de|da|do|das|dos|del|that") && k[j + 1..at].iter().all(goes)
        });
    // "Até dez pessoas, até vinte pessoas e acima disso": those are parts of something.
    let again = |p: &Quantity| {
        let apart = s.clause(p.words.start) != s.clause(at);
        apart
            && p.kind == q.kind
            && p.unit() == q.unit()
            && p.value != q.value
            && k[p.words.start - 1] == k[at - 1]
    };
    let until = at > 0 && lang.is(k[at - 1], "até|hasta|to");
    let again = until && all.iter().any(|p| p.words.start > 0 && again(p));
    each || asked || guess || was || but || of || later || again
}
/// The clause after the words before `end`, when they are only true with it: "…, se bater a meta", "…, mas só
/// no motor".
fn condition(s: &Sentence, end: usize, lang: &Lang) -> Option<Range<usize>> {
    let k = s.keys();
    // After a colon comes what it is: "três regras: não vale dedo no olho, …".
    let apart = end < k.len() && s.words[end - 1].stop.is_some() && !s.words[end - 1].colon;
    let lists = [lang.given, lang.limited, lang.unless];
    let begins = apart && lists.iter().any(|l| takes(l, &k[end..]).is_some());
    begins.then(|| end..s.clause(end).end)
}
const WHICH: &str = "que|that|who|which|quien";
const BUT: &str = "mas|but|pero";
/// Whether that is how much it was, and how much it is now is said beside it.
fn only_was(s: &Sentence, q: &Quantity, lang: &Lang) -> bool {
    let k = s.keys();
    let start = s.clause(q.words.start).start;
    let now = |r: Range<usize>| k[r].iter().any(|k| lang.is(k, lang.now));
    used_to(s, start..q.words.start, lang) && (now(q.words.end..k.len()) || now(0..start))
}
/// Whether the words `r` tell of the past.
fn used_to(s: &Sentence, r: Range<usize>, lang: &Lang) -> bool {
    let k = s.keys();
    // "Respondia em 18 horas", but not "a média", which only ends like that, nor "poderia".
    let was = |i: usize| {
        let would = ["ria", "riam", "ría", "rían"].iter().any(|e| k[i].ends_with(e));
        !would && lang.was.iter().any(|e| k[i].ends_with(e)) && i > 0 && !lang.is(k[i - 1], OPEN)
    };
    r.clone().any(|i| lang.is(k[i], lang.then) || was(i))
}

/// What is said right before and right after a number, in the same clause. `None` when that does not say what
/// it is.
fn around(s: &Sentence, q: &Quantity, all: &[Quantity], lang: &Lang) -> Option<(Range<usize>, Range<usize>)> {
    const MOST_BEFORE: usize = 7;
    /// Many short words are read as fast as a few long ones: "a diferença entre um e outro é de".
    const SHORT: usize = 36;
    const THE: &str = "o|a|os|as|um|uma|the|an|el|la|los|las|un|una";
    let w = &s.words[..];
    let joins = |i: usize| [lang.and, lang.or, BUT].iter().any(|l| lang.is(&w[i].key, l));
    let bound = bound(s, q.words.start, &[lang.limits, lang.bounds], lang).unwrap_or(q.words.start);
    let mut before = without_leads(w, s.clause(q.words.start).start..q.words.start, lang);
    // After any other number: "em 1 ano isso dá mais de 500 horas".
    // "Tem uma pesquisa aí que | mais de 70%", "a estatística é que | 8 em cada 10"
    const READ: &str =
        "pesquisa|pesquisas|estudo|estudos|estatística|estatísticas|levantamento|study|studies|\
                        survey|surveys|research|statistic|statistics|poll|estudio|estudios|encuesta|\
                        encuestas|estadística|estadísticas|investigación";
    const FOUND: &str =
        "é|mostrou|mostra|mostram|mostraram|diz|disse|dizem|fala|aponta|apontou|revela|revelou|descobriu|\
         concluiu|provou|is|found|shows|showed|says|said|proves|proved|reveals|revealed|es|muestra|mostró|\
         dice|dijo|encontró|demuestra|demostró|reveló";
    if let Some(i) = before.clone().find(|i| lang.is(&w[*i].key, READ)) {
        // But "a pesquisa que a gente fez custou 5 mil reais" tells of the survey.
        let found = |j: &usize| {
            lang.is(&w[*j].key, "que|that")
                && (lang.is(&w[j - 1].key, FOUND) || !has_content(&w[j + 1..before.end], lang))
        };
        let that = (i + 1..before.end).take(6).find(found);
        before.start = that.map_or(before.start, |j| j + 1);
    }
    let numbers = before.clone().filter(|i| w[*i].is_number()).map(|i| {
        let unit = lang.is(&w[i + 1].key, lang.time) || lang.is(&w[i + 1].key, lang.money);
        i + 1 + usize::from(unit) + usize::from(unit && w[i + 2].key == "old")
    });
    let others = all.iter().map(|p| p.words.end).filter(|e| before.contains(e));
    let long = |r: &Range<usize>| r.len() > MOST_BEFORE && letters(&w[r.clone()]) > SHORT;
    let mut lost = false;
    if let Some(end) = numbers.chain(others).max().filter(|_| long(&before)) {
        // "A casa tem 3 quartos grandes e o aluguel é"
        let own = |i: &usize| {
            let next = &w[i + 1];
            let begins = !lang.is(&next.key, OPEN) || lang.is(&next.key, THE);
            joins(*i) && begins && !next.is_number()
        };
        let own = (end..before.end.saturating_sub(1)).rev().find(own);
        // "89 e 90 de frete num negócio de 60": "de frete" goes with the other one, as "que eu coloquei"
        // does.
        let next = &w[end.min(before.end - 1)].key;
        let of = w[end - 1].stop.is_none() && (lang.is(next, OPEN) || lang.is(next, WHICH));
        let start = match own {
            Some(i) => i + 1,
            None if of => before.end,
            None => end.min(before.end),
        };
        before = without_leads(w, start..before.end, lang);
        // "Kids 3 to 6 years old | should get at most 1 hour": who does it was cut.
        const DOES: &str =
            "should|can|could|will|would|must|may|get|gets|has|have|is|are|deve|devem|pode|podem|tem|têm|\
             vai|vão|é|são|debe|deben|puede|pueden|tiene|tienen|va|van|es|son";
        if !before.is_empty() && lang.is(&w[before.start].key, DOES) {
            before.start = before.end;
        }
        lost = before.is_empty();
    }
    while before.len() > MOST_BEFORE {
        // From where something new begins: "a gente viu que o custo era" is "o custo era". But "in that
        // diner" is not cut there, nor "o lanche que eu vendo", nor "um e outro", nor "89 e 90".
        const ANDS: &str = "e|mas|porque|and|but|because|so|y|pero";
        const FOR_ME: &str = "mim|gente|mí|nosotros|me|us";
        let new = |i: &usize| {
            let (this, next, last) = (w[*i], w[i + 1], w[i - 1]);
            match this.key.as_str() {
                "que" | "that" => !describes(w, *i),
                "pra" | "para" | "for" => lang.is(&next.key, FOR_ME),
                key => {
                    let joins = lang.is(&next.key, OF) || next.is_number() || lang.is(&last.key, OPEN);
                    lang.is(key, ANDS) && !joins
                }
            }
        };
        let Some(at) = (before.start + 1..before.end).find(new) else {
            if long(&before) {
                return None;
            }
            break;
        };
        // "Pra mim não custa nem" is not "mim não custa nem".
        let goes = lang.is(&w[at].key, "pra|para|for");
        before = without_leads(w, at + usize::from(!goes)..before.end, lang);
    }
    // "Você leva duas camisetas, um boné e uma caneca por cem reais": that is for all of them. But "no meu
    // salão, corte e barba saem por 75".
    let price = before.len() > 2 && lang.is(&w[before.end - 1].key, "por|for|a");
    let sold = price && lang.is(&w[before.end - 2].key, SOLD);
    let names = before.end - usize::from(price) - usize::from(sold);
    if before.start > 0 && splits(w, 0, before.start, names, lang) {
        let the = |t: &Tok| lang.is(&t.key, THE) || lang.counts(&t.key) || t.is_number();
        let last = before.start - 1;
        let one = last.checked_sub(1).map(|i| w[i]).filter(|t| t.stop.is_none());
        // "Gasolina, pedágio e almoço deram 300"
        if price && !sold || one.map_or(!lang.is(&w[last].key, lang.leads), the) {
            return None;
        }
    }
    // "Uns 32%": nobody counts them.
    while before.end > before.start.max(bound) && lang.is(&w[before.end - 1].key, lang.about) {
        before.end -= 1;
    }
    // "O banco ele": who it is was already said. But "chegam a 400%".
    while before.len() > 1
        && lang.is(&w[before.end - 1].key, lang.he)
        && w[before.end - 1].key != "a"
        && means(w[before.end - 2], lang)
    {
        before.end -= 1;
    }
    // "20 por cento em 2023 e 30 por cento em 2024"
    if !before.is_empty() && joins(before.end - 1) {
        before.start = before.end;
    }
    let mut after = rest_of_clause(s, q.words.end, 9, lang);
    // "8 em cada 10 pessoas | vão ter uma dor nas costas daquelas fortes em algum momento da vida"
    if after.is_empty()
        && w[q.words.clone()]
            .iter()
            .any(|t| lang.is(&t.key, "cada|every|each"))
    {
        after = rest_of_clause(s, q.words.end, 13, lang);
    }
    // "O 50% eu nem preciso falar"
    if w[after.clone()].iter().any(|t| lang.is(&t.key, lang.says)) && !after.is_empty() {
        return None;
    }
    let when = takes(WHEN, &s.keys()[after.clone()]) == Some(after.len());
    if !when
        && w[after.clone()]
            .iter()
            .all(|t| t.is_number() || lang.is_weak(&t.key))
    {
        after.end = after.start;
    }
    // "30% a menos"
    if after.is_empty() && w[q.words.end - 1].stop.is_none() {
        let k = s.keys();
        let n = takes(lang.more, &k[q.words.end..s.clause(q.words.end - 1).end]).unwrap_or(0);
        after = q.words.end..q.words.end + n;
    }
    // "Em 40% dos casos", "with 20% down"
    let within = before.len() == 1 && lang.is(&w[before.start].key, "em|com|en|con|in|with");
    if !(within && q.kind == Kind::Percent && !after.is_empty()) {
        before = kicker(s, before, lang);
    }
    // "Menos de 1%", "nem 10%"
    if bound < q.words.start {
        before.start = if before.is_empty() {
            bound
        } else {
            before.start.min(bound)
        };
        before.end = q.words.start;
    }
    // "90% dos clientes, e isso eu falo por experiência, compram de novo": what do they do? But "75% de
    // presença" says it. And "40% de desconto" is not "40%".
    let end = s.clause(q.words.end - 1).end;
    let left = has_content(&w[after.end..end], lang);
    let of = q.words.end < end && lang.is(&w[q.words.end].key, OF);
    let whose =
        of && (w[q.words.end].key != "de" || w.get(q.words.end + 1).is_some_and(|t| lang.is(&t.key, THE)));
    let named = w[after.clone()].iter().filter(|t| means(t, lang)).count() == 1;
    let half = match (before.is_empty(), after.is_empty()) {
        (true, true) => q.kind == Kind::Percent && (left || end < w.len()),
        // "20% dos produtos trazem 80% do seu dinheiro" is not "80% do seu dinheiro".
        (true, false) => q.kind == Kind::Percent && whose && (left || lost || end < w.len() && named),
        (false, true) => of && left,
        (false, false) => false,
    };
    // "Às 19 horas": of what?
    let hour = before.is_empty() && q.words.start > 0 && w[q.words.start - 1].key == "às";
    let half = half || hour;
    let says = q.kind != Kind::Bare || !before.is_empty() || !after.is_empty();
    (says && !half).then_some((before, after))
}
/// The words `r` as the small line over a number, or none of them when they say nothing.
fn kicker(s: &Sentence, mut r: Range<usize>, lang: &Lang) -> Range<usize> {
    const LEAST: usize = 5;
    let w = &s.words[..];
    // "Põe aí"
    while r.end > r.start && lang.is(&w[r.end - 1].key, "aí|lá|ali|aqui|ahí|allí|there|here|like") {
        r.end -= 1;
    }
    let words = &w[r.clone()];
    // "I wanna say 9"
    let says = words.iter().any(|t| lang.is(&t.key, lang.says));
    if says || !has_content(words, lang) || letters(words) <= LEAST {
        r.end = r.start;
    }
    r
}
/// From word `i` on, when the clause goes on there.
fn rest_of_clause(s: &Sentence, i: usize, most: usize, lang: &Lang) -> Range<usize> {
    const WHO: &str = "quem|quien|quienes|whoever";
    if i >= s.words.len() || s.words[i - 1].stop.is_some() {
        return i..i;
    }
    let w = &s.words[..];
    let mut end = s.clause(i).end;
    // "15 reais pra São Paulo e 40 pro resto do Brasil": from that "e" on it is about the next one.
    const POWERS: &str = "mil|milhão|milhões|thousand|million|billion|millón|millones";
    let counts = |j: usize| w[j].is_number() || lang.counts(&w[j].key) || lang.is(&w[j].key, POWERS);
    let year = |j: usize| w[j].key.len() == 4 && ["19", "20"].iter().any(|y| w[j].key.starts_with(y));
    let joined = |n: usize| {
        let joins = |j: &usize| [lang.and, lang.or, BUT].iter().any(|l| lang.is(&w[*j].key, l));
        // But "2 mil e 600" and "em 2023 e 2024" are one of them.
        let one = |j: usize| j > i && counts(j - 1) && counts(j + 1) && (!year(j - 1) || year(j + 1));
        (i..n).rev().find(joins).filter(|j| !one(*j))
    };
    // "2 coisas boas e uma ruim"
    let one =
        |j: &usize| *j > i && lang.is(&w[*j].key, "um|uma|un|una|one") && lang.is(&w[j - 1].key, lang.and);
    end = (i..end)
        .filter(|j| counts(*j) || one(j))
        .find_map(joined)
        .unwrap_or(end);
    // "Trinta por cento pra mim | e o resto eu guardo"
    let k = s.keys();
    end = (i..end)
        .find(|j| takes("e o resto / and the rest / y el resto", &k[*j..end]).is_some())
        .unwrap_or(end);
    if takes(WHEN, &k[i..end]) == Some(end - i) {
        return i..end;
    }
    // Not from the middle of it: it goes on from the number. What it depends on in the next clause is for
    // whoever asks.
    let Some(mut e) = excerpt(&w[..end], i..end, most, lang).filter(|e| e.start == i) else {
        return i..i;
    };
    // "Num golpe que começou | com uma mensagem": without the end of it nobody knows what that says. "Quem
    // pagar | até o dia 5" says for whom it is.
    if e.end < end {
        let which = |j: &usize| describes(w, *j) || lang.is(&w[*j].key, WHO);
        if let Some(j) = e.clone().find(which) {
            e.end = if lang.is(&w[j].key, WHO) { i } else { j };
        }
    }
    e
}

/// Where what is said right before the number at word `i` and is a part of it begins: "no máximo 3", "menos
/// de 1%".
fn bound(s: &Sentence, i: usize, lists: &[&str], lang: &Lang) -> Option<usize> {
    let k = s.keys();
    let first = without_leads(&s.words, s.clause(i).start..i, lang).start;
    let ends = |j: &usize| lists.iter().any(|l| takes(l, &k[*j..i]) == Some(i - j));
    // "Then it goes up to 29 dollars"
    let goes = |j: &usize| {
        *j > first && k[*j] == "up" && lang.is(k[j - 1], "goes|go|going|went|gets|got|jumps|climbs")
    };
    (first.max(i.saturating_sub(4))..i)
        .find(ends)
        .filter(|j| !goes(j))
}
/// "Entre 7 e 9 horas", "100 a 120 por minuto": all of it, with the colour on the numbers, and which of them
/// is the first.
fn range(s: &Sentence, all: &[Quantity], lang: &Lang) -> Option<(usize, Draft)> {
    let k = s.keys();
    for (i, (a, b)) in all.iter().zip(all.iter().skip(1)).enumerate() {
        let between = a.words.end..b.words.start;
        let joined = between.len() == 1 && lang.is(k[between.start], lang.through);
        let same = a.kind == Kind::Bare && b.kind != Kind::Bare || a.kind == b.kind && a.unit() == b.unit();
        // "De 10 a 20 mil"
        let first = in_its_power(a, b, Some(true), lang).map_or(a.value, |a| a.value);
        // "2 a 3" is somebody who does not know, and "de 1 a 10" is all of it.
        let wide = first > 0.0 && b.value > first && b.value <= first * 4.0 && b.value - first >= 2.0;
        // And "até dez pessoas, até vinte pessoas" are two of them.
        if !joined
            || !same
            || !wide
            || s.words[a.words.end - 1..=between.start]
                .iter()
                .any(|t| t.stop.is_some())
        {
            continue;
        }
        let from =
            a.words.start - usize::from(a.words.start > 0 && lang.is(k[a.words.start - 1], lang.between));
        let opens = from < a.words.start;
        // "1 e 30" could be anything, and "de 100 metros e 200 metros" are two of them.
        let apart = !opens || a.kind != Kind::Bare && !lang.is(k[from], "entre|between");
        if apart && lang.is(k[between.start], lang.and) {
            continue;
        }
        let mut end = rest_of_clause(s, b.words.end, 5, lang).end.max(b.words.end);
        // "…, depende muito do tamanho"
        let all = without_leads(&s.words, s.clause(from).start..from, lang).start;
        if let Some(c) = condition(s, end, lang).filter(|c| letters(&s.words[all..c.end]) <= 72) {
            end = c.end;
        }
        let mut d = phrase(
            3.2,
            s,
            from..end,
            "",
            icons::of_number(b.kind, &s.words, lang),
            lang,
        );
        let mut start = without_leads(&s.words, s.clause(from).start..from, lang);
        if start.len() <= 5 && has_content(&s.words[start.clone()], lang) {
            start.end = from;
            d = phrase(
                3.2,
                s,
                start.start..end,
                "",
                icons::of_number(b.kind, &s.words, lang),
                lang,
            );
            d.what.text = say_marking_at(s, start.start..end, a.words.start..b.words.end);
        } else {
            d.what.text = say_marking_at(s, from..end, a.words.start..b.words.end);
        }
        return Some((i, d));
    }
    None
}
fn say_marking_at(s: &Sentence, r: Range<usize>, marked: Range<usize>) -> String {
    super::words::say_marking(&s.words[r.clone()], marked.start - r.start..marked.end - r.start)
}
/// Whether the words `r` are only "dos", "of the", "de los".
fn only_of(s: &Sentence, r: Range<usize>, lang: &Lang) -> bool {
    const THE: &str = "the|these|those|my|our|os|as|meus|minhas|nossos|nossas|los|las|mis|nuestros|nuestras";
    let is = |i: usize, list: &str| lang.is(&s.words[i].key, list);
    let of = !r.is_empty() && is(r.start, OF);
    of && (r.len() == 1 || r.len() == 2 && is(r.start + 1, THE))
}
/// Where "dos" is in "dos 50 produtos que eu vendo, …": how much there was, before what matters is said of
/// it.
fn of_all(s: &Sentence, q: &Quantity, lang: &Lang) -> Option<usize> {
    let clause = s.clause(q.words.start);
    let of = without_leads(&s.words, clause.start..q.words.start, lang).start;
    (only_of(s, of..q.words.start, lang) && clause.end < s.words.len()).then_some(of)
}
/// All of something with the words before it, a part of it, and whether it is a part of every so many.
type Part<'a> = (Range<usize>, &'a Quantity, &'a Quantity, bool);
/// "De cada 10 arquivos que chegam, uns 7 a gente devolve", "dos 50 produtos, 23 faltaram", "23 dos 50
/// produtos".
fn part_of<'a>(s: &Sentence, w: &'a Quantity, all: &'a [Quantity], lang: &Lang) -> Option<Part<'a>> {
    const FAR: usize = 9;
    let k = s.keys();
    let less = |p: &&Quantity| p.value < w.value && p.value > 0.0;
    let every = (w.words.start.saturating_sub(4)..w.words.start)
        .find(|i| takes(lang.out_of, &k[*i..]) == Some(w.words.start - i));
    if let Some(from) = every {
        let near = |p: &&Quantity| {
            let (a, b) = (p.words.start.max(w.words.start), p.words.end.min(w.words.end));
            a.saturating_sub(b) <= FAR
        };
        let part = all.iter().filter(less).find(near)?;
        return Some((from..w.words.end, w, part, true));
    }
    // "Dos 50 clientes, 23 pedidos atrasaram" are not 23 of the 50.
    let alike = |p: &&Quantity| p.kind == Kind::Bare || p.unit() == w.unit();
    let mut parts = all.iter().filter(less).filter(alike);
    if w.kind != Kind::Thing {
        return None;
    }
    let joined = |p: &&Quantity| only_of(s, p.words.end..w.words.start, lang);
    if let Some(part) = parts.clone().find(joined) {
        return Some((part.words.end..w.words.end, w, part, false));
    }
    let from = of_all(s, w, lang)?;
    let after = |p: &&Quantity| (w.words.end..=w.words.end + FAR).contains(&p.words.start);
    Some((from..w.words.end, w, parts.find(after)?, false))
}
/// With the 37 of "das 118 entregas, a gente teve que voltar em 37". After "em" a number is mostly the name
/// of something.
fn with_parts(s: &Sentence, all: &[Quantity], lang: &Lang) -> Vec<Quantity> {
    /// "Das 30 mesas, a gente separou em 3"
    const GROUPS: &[&str] = &[
        "separ", "divid", "split", "repart", "agrup", "group", "junt", "cort", "cut", "quebr", "organiz",
    ];
    let (w, k) = (&s.words[..], s.keys());
    let mut v = all.to_vec();
    let ends = |i: usize| i + 1 == w.len() || w[i].stop.is_some();
    let year = |p: &Quantity| (1900.0..2100.0).contains(&p.value) && !p.figure.contains(['.', ',']);
    let grouped = |p: &Quantity| {
        let before = &k[s.clause(p.words.start).start..p.words.start];
        before.iter().any(|w| GROUPS.iter().any(|g| w.starts_with(g)))
    };
    let within = |i: &usize| lang.is(k[i - 1], "em|en|in|on") && w[i - 1].stop.is_none() && ends(*i);
    let part = |p: &Quantity| {
        let more = |q: &Quantity| q.kind == Kind::Thing && q.value > p.value && q.words.end < p.words.start;
        let new = !all.iter().any(|q| q.words.contains(&p.words.start));
        p.value > 0.0 && all.iter().any(more) && new && !year(p) && !grouped(p)
    };
    let parts = (1..w.len())
        .filter(within)
        .filter_map(|i| in_figures(w[i], i, lang));
    v.extend(parts.filter(part));
    v.sort_by_key(|q| q.words.start);
    v
}
/// "A gente mandou 200 e-mails, e desses 200 só 12 responderam", "eu fiz 10 bolos e vendi 8 deles": 12 of the
/// 200, 8 of the 10. `Some(None)` when that is what is said and it cannot be shown.
fn of_those(s: &Sentence, all: &[Quantity], lang: &Lang) -> Option<Option<Draft>> {
    const THESE: &str =
        "dessas|desses|destas|destes|daquelas|daqueles / dos|das / out? of those|these|the / de esas|esos|\
         estas|estos|las|los|aquellas|aquellos";
    const MOST: usize = 10;
    let (w, k) = (&s.words[..], s.keys());
    let these = |q: &Quantity| {
        let at = q.words.start;
        (at.saturating_sub(3)..at).find(|i| takes(THESE, &k[*i..at]) == Some(at - i))
    };
    // How many there are, from where on it is said what a part of them is, and whether they are "elas".
    let again = all.iter().filter(|a| a.kind == Kind::Thing).find_map(|a| {
        let of = |q: &&Quantity| q.value == a.value && q.words.start > a.words.end && q.kind == Kind::Bare;
        let again = all.iter().find(of)?;
        let from = these(again)?;
        // "Cada uma das 30 vende 5 por dia"
        if (from.saturating_sub(2)..from).any(|i| lang.is(k[i], "cada|each|every")) {
            return None;
        }
        let she = k[from..again.words.start].iter().any(|w| w.ends_with("as"));
        Some((a, from, again.words.end, None, she))
    });
    let them = |p: &Quantity| takes(OF_THEM, &k[p.words.end..]).filter(|_| w[p.words.end - 1].stop.is_none());
    let could = |p: &Quantity| -> Vec<&Quantity> {
        let more = |a: &&Quantity| a.kind == Kind::Thing && a.words.end <= p.words.start && a.value > p.value;
        all.iter().filter(more).collect()
    };
    // "Tenho 3 filhos e 12 clientes, e 2 deles moram comigo": which of them?
    let unclear = |p: &Quantity| them(p).is_some() && could(p).windows(2).any(|a| a[0].unit() != a[1].unit());
    if again.is_none() && all.iter().any(unclear) {
        return Some(None);
    }
    let of_them = || {
        let (p, n) = all.iter().find_map(|p| Some((p, them(p)?)))?;
        let a = could(p).pop()?;
        // "Eu tenho 5 filhos e 2 delas são médicas"
        let she = k[p.words.end + n - 1].ends_with("as");
        let other = if she { "os" } else { "as" };
        let from = s.clause(p.words.start).start.max(a.words.end);
        (lang.code == "en" || !a.unit().ends_with(other)).then_some((a, from, from, Some(p), she))
    };
    let (whole, from, begins, part, she) = again.or_else(of_them)?;
    let less = |p: &&Quantity| p.words.start >= begins && p.value < whole.value && p.value > 0.0;
    let alike = |p: &&Quantity| p.kind == Kind::Bare || p.unit() == whole.unit();
    // Without the part, all of them is not the point.
    let Some(part) = part.or_else(|| all.iter().filter(less).find(alike)) else {
        return Some(None);
    };
    let the = match lang.code {
        "pt" if she => "das",
        "pt" => "dos",
        "es" if she => "de las",
        "es" => "de los",
        _ => "of the",
    };
    let after = rest_of_clause(s, part.words.end + them(part).unwrap_or(0), 9, lang);
    let after = Some(after).filter(|r| has_content(&w[r.clone()], lang));
    // "E vendi 8 deles no primeiro dia"
    let begins = begins.max(s.clause(part.words.start).start);
    // "Fiz 40 bolos na semana e no máximo 5 deles ficaram bons"
    let joins = |i: &usize| lang.is(k[*i], lang.and) || lang.is(k[*i], BUT);
    let begins = (begins..part.words.start)
        .rev()
        .find(joins)
        .map_or(begins, |i| i + 1);
    let mut before = without_leads(w, begins..part.words.start, lang);
    let weak = "em|en|in|on|for|com|con|with|só|solo|sólo|only";
    while !before.is_empty() && lang.is(k[before.end - 1], weak) {
        before.end -= 1;
    }
    // "Menos de 12 responderam"
    let limit = bound(s, part.words.start, &[lang.limits, lang.bounds], lang).filter(|b| *b >= begins);
    if let Some(b) = limit {
        let own = before.start.min(b)..b;
        before = if has_content(&w[own.clone()], lang) {
            own.start
        } else {
            b
        }..part.words.start;
    }
    let says = limit.is_some() || has_content(&w[before.clone()], lang);
    let told = says && before.len() <= MOST && letters(&w[before.clone()]) <= 60;
    if !told && (says || after.is_none()) || unsure(s, &part.words, lang) {
        return Some(None);
    }
    let what = Highlight {
        look: HighlightLook::Number,
        kicker: if told { say(&w[before]) } else { String::new() },
        text: format!("{}{} {the} {}", part.before, part.figure, whole.text()),
        detail: after.clone().map_or(String::new(), |r| say_on(&w[r])),
        icon: icons::about(&s.words, lang).into(),
        ..Highlight::default()
    };
    let at = from..after.map_or(part.words.end, |r| r.end);
    let beat = w[part.words.start].at.start;
    let d = Draft::new(4.2, s, at, what, vec![beat], lang);
    Some(Some(d.made_of(s, &whole.words).made_of(s, &part.words)))
}
/// 7 of every 10, 23 of the 50. `Some(None)` when that is what is said and it cannot be shown: 7 alone would
/// be wrong.
fn share(s: &Sentence, all: &[Quantity], lang: &Lang) -> Option<Option<Draft>> {
    const THEY: &str =
        "eu|você|vocês|nós|ele|ela|eles|elas|i|you|we|he|she|they|yo|tú|él|ella|nosotros|ellos|ellas / a \
         gente";
    const NAMED: &str = "o|a|do|da|no|na|ao|à|el|la|del|al|the|número|number";
    let (whole, w, part, each) = all.iter().find_map(|w| part_of(s, w, all, lang))?;
    let k = s.keys();
    let is = |i: usize, list: &str| k.get(i).is_some_and(|k| lang.is(k, list));
    let stops = |i: usize| s.words[i].stop.is_some();
    // "3 ou 4", "2 a 3", and "a 6 ficou tremida", which is the name of one of them.
    let (first, end) = (part.words.start, part.words.end);
    let next = s.words.get(end + 1).filter(|_| !stops(end - 1));
    let open = next.is_some_and(|t| t.is_number() || lang.counts(&t.key))
        && (is(end, lang.or) || is(end, lang.through));
    if open || first > 0 && !stops(first - 1) && is(first - 1, NAMED) {
        return Some(None);
    }
    // "Menos de 3"
    let bound = bound(s, first, &[lang.limits, lang.bounds], lang).unwrap_or(first);
    let mut between = whole.end..bound.max(whole.end);
    while !between.is_empty() && is(between.end - 1, lang.about) {
        between.end -= 1;
    }
    // What is said of the part before it: "viram 3 vendas", "…que chegam, a gente chama 5", "que entram eu
    // guardo 20".
    let last = (whole.end..=between.end).rev().find(|i| stops(i - 1));
    // But "YouTube pays you" is not something that you do.
    let does = |i: &usize| takes(THEY, &k[*i..between.end]).is_some_and(|n| i + n < between.end);
    let they = between.clone().rev().find(does);
    let own = match last {
        Some(i) => i..between.end,
        None if !between.is_empty() && is(between.start, WHICH) => they.unwrap_or(between.end)..between.end,
        None if !between.is_empty() && is(between.start, OF) => they.unwrap_or(between.start)..between.end,
        None => between.clone(),
    };
    let own = without_leads(&s.words, own, lang);
    let own = if has_content(&s.words[own.clone()], lang) {
        own
    } else {
        between.end..between.end
    };
    // "8 em cada 10 pessoas | vão ter uma dor nas costas daquelas fortes em algum momento da vida"
    let most = if each && own.is_empty() { 13 } else { 9 };
    // "A cada 1000 visualizações o YouTube te paga 2 dólares": those are not 2 of the 1000.
    // But "a cada 3 clientes 1 pede desconto" are.
    let of_them = part.kind == Kind::Thing && whole.end == bound;
    let other = part.kind != Kind::Bare && part.unit() != w.unit() && !of_them;
    if each && other && !is(whole.start, "de|em|en|out|of|in") {
        if first < whole.start {
            return None;
        }
        // "Pra cada 2 copos de água | você coloca", "for every 100 dollars you spend | you get"
        let goes_on = last.is_none() && !between.is_empty() && !is(between.start, WHICH);
        let to = they.unwrap_or(if is(between.start, OF) {
            between.end
        } else {
            between.start
        });
        if goes_on && to - whole.end <= 4 {
            let own = without_leads(&s.words, to..between.end, lang);
            return Some(rate(s, whole.start..to, own, (bound, part), lang));
        }
        return Some(rate(s, whole, own, (bound, part), lang));
    }
    // In the middle of a line: "7 de cada 10", wherever the sentence begins.
    let of = say_on(&s.words[whole.start..w.words.start]).to_lowercase();
    // "2 thousand make money": there it is not what is counted.
    let counted = part.kind != Kind::Thing || s.words[whole.clone()].iter().any(|t| t.key == part.unit());
    let end = (end - usize::from(!counted)).max(whole.end);
    let mut after = rest_of_clause(s, end, most, lang);
    // "23 dos 50 produtos que mais vendem faltaram"
    let rest = end..if end == k.len() || stops(end - 1) {
        end
    } else {
        s.clause(end).end
    };
    if (1..=most).contains(&rest.len()) && is(end, WHICH) {
        after = rest.clone();
    }
    let said = has_content(&s.words[after.clone()], lang);
    let mut detail = s.words[own.clone()].to_vec();
    detail.extend(&s.words[after.clone()]);
    // "Eu fecho com 2"
    while !said && detail.last().is_some_and(|t| lang.is_weak(&t.key)) {
        detail.pop();
    }
    if detail.len() > most {
        return Some(None);
    }
    // 23 of the 50, but nothing says what about them.
    if !each && detail.is_empty() {
        return None;
    }
    // "Isso acontece com 1 em cada 3 pessoas"
    let start = first.min(whole.start);
    let mut before = start..start;
    if !said && own.is_empty() {
        before = without_leads(&s.words, s.clause(start).start..start, lang);
        before = kicker(s, before, lang);
        if before.is_empty() || before.len() > 6 {
            // "8 em cada 10 pessoas" already says of what.
            if w.kind != Kind::Thing {
                return None;
            }
            before = start..start;
        }
    }
    if before.is_empty() && bound < first {
        before = bound..first;
    }
    let from = if before.is_empty() {
        start
    } else {
        start.min(before.start)
    };
    let what = Highlight {
        look: HighlightLook::Number,
        kicker: say(&s.words[before]),
        text: format!("{}{} {of} {}", part.before, part.figure, w.text()),
        detail: say_on(&detail),
        icon: icons::about(&s.words, lang).into(),
        ..Highlight::default()
    };
    let at = from..part.words.end.max(whole.end).max(after.end);
    let beat = s.words[first.max(whole.start)].at.start;
    let d = Draft::new(4.0, s, at, what, vec![beat], lang);
    Some(Some(d.made_of(s, &whole).made_of(s, &part.words)))
}
/// "2 dólares", every 1000 views: `whole`. `own`: what is said between the two, and `from` where the words
/// that limit the value begin.
fn rate(
    s: &Sentence,
    whole: Range<usize>,
    own: Range<usize>,
    (from, q): (usize, &Quantity),
    lang: &Lang,
) -> Option<Draft> {
    // "Pra cada real que eu coloco em anúncio voltam 4"
    let which = lang.is(&s.words[whole.end].key, WHICH) && s.words[whole.end - 1].stop.is_none();
    let mut before = if from < q.words.start {
        own.start.min(from)..q.words.start
    } else {
        own
    };
    if from == q.words.start {
        before = kicker(s, before, lang);
    }
    // "Uns 2 dólares, 3 dólares"
    let guess = guessed(&s.words, q.words.start) || guessed_low(&s.words, &q.words);
    if which || guess || before.len() > 6 {
        return None;
    }
    let after = rest_of_clause(s, q.words.end, 4, lang);
    let mut detail = s.words[after.clone()].to_vec();
    detail.extend(&s.words[whole.clone()]);
    let what = Highlight {
        look: HighlightLook::Number,
        kicker: say(&s.words[before]),
        text: q.text(),
        detail: say_on(&detail).to_lowercase(),
        icon: icons::of_number(q.kind, &s.words, lang).into(),
        ..Highlight::default()
    };
    let beat = s.words[q.words.start].at.start;
    let d = Draft::new(3.8, s, whole.start..after.end, what, vec![beat], lang);
    Some(d.made_of(s, &whole).made_of(s, &q.words))
}
/// "120 por mês de sistema contra 250 em cada venda"
fn against(s: &Sentence, all: &[Quantity], lang: &Lang) -> Option<Draft> {
    const MOST: usize = 5;
    let k = s.keys();
    for (a, b) in all.iter().zip(all.iter().skip(1)) {
        let between = a.words.end..b.words.start;
        let Some(vs) = between.clone().find(|i| lang.is(k[*i], lang.against)) else {
            continue;
        };
        if b.words.start - vs > 2 || !a.compares(b) || a.value == b.value {
            continue;
        }
        let end = rest_of_clause(s, b.words.end, MOST, lang).end.max(b.words.end);
        let (old, new) = (&s.words[a.words.start..vs], &s.words[b.words.start..end]);
        if old.len() > MOST + 1 {
            continue;
        }
        let side = |q: &Quantity, w: &[&super::Tok]| {
            format!("{} {}", q.text(), say_on(&w[q.words.len()..]))
                .trim()
                .to_string()
        };
        let mut lead = without_leads(&s.words, s.clause(a.words.start).start..a.words.start, lang);
        lead = kicker(s, lead, lang);
        if lead.len() > 5 {
            lead = a.words.start..a.words.start;
        }
        let what = Highlight {
            look: HighlightLook::Compare,
            kicker: say(&s.words[lead.clone()]),
            text: format!("{}\n{}", side(a, old), side(b, new)),
            ..Highlight::default()
        };
        let beats = vec![s.words[a.words.start].at.start, s.words[b.words.start].at.start];
        let from = if lead.is_empty() {
            a.words.start
        } else {
            lead.start
        };
        let d = Draft::new(4.4, s, from..end, what, beats, lang);
        return Some(d.made_of(s, &a.words).made_of(s, &b.words));
    }
    None
}

/// "Foi de 70 pra 118 sacas", "mil reais viraram 2 mil", "era 11 minutos e agora são 40 segundos".
/// `Some(None)` when one did become the other and nobody can show how: each of them alone would say something
/// else.
fn change(s: &Sentence, all: &[Quantity], lang: &Lang) -> Option<Option<Draft>> {
    const SOLD: &str = "sai|saem|saiu|saíram|fica|ficou por / sale|salen|salió por|en / sells|sold|goes for";
    /// Alone these are other things: "sem 10", "cada 10".
    const EACH: &str = "sem|sin|without|cada|every|plus";
    let k = s.keys();
    let any = |r: Range<usize>, list: &str| k[r].iter().any(|k| lang.is(k, list));
    // "Menos de 1 segundo", from its first word.
    let limited = |q: &Quantity| {
        let from = bound(s, q.words.start, &[lang.limits, lang.bounds], lang);
        // And not "passou de 1.500 alunos pra 4.200".
        let to = s.words[q.words.end - 1].stop.is_none()
            && k.get(q.words.end).is_some_and(|w| lang.is(w, lang.to));
        let goes = |i: &usize| to && lang.is(k[*i], lang.changes);
        from.filter(|i| !lang.is(k[*i], EACH) && !goes(i))
            .unwrap_or(q.words.start)
    };
    // "Por mês", "a la semana", "a month"
    let rate = |i: usize| {
        let word = |i: usize, list: &str| k.get(i).is_some_and(|k| lang.is(k, list));
        let the = i + 1 + usize::from(word(i + 1, "la|el|o|the"));
        word(i, "por|a|ao|à|al|cada|per|an|each|every") && word(the, lang.time)
    };
    for (i, a) in all.iter().enumerate() {
        // The next one that may be of the same thing.
        let Some(j) = (i + 1..all.len()).find(|j| a.compares(&all[*j])) else {
            continue;
        };
        let b = &all[j];
        // "Levava 4, 5 horas, agora leva 1"
        if [a, b].iter().any(|q| guessed(&s.words, q.words.start)) {
            continue;
        }
        // "Em 5 meses esses mil reais viraram 2 mil": they did, not the months.
        if all[i + 1..j].iter().any(|q| q.compares(b)) {
            continue;
        }
        // "De cada 10 clientes vuelven 3"
        if (a.words.start.saturating_sub(4)..a.words.start)
            .any(|i| takes(lang.out_of, &k[i..]) == Some(a.words.start - i))
        {
            continue;
        }
        // "Era em 10 dias, agora é em 2, às vezes 3": there is a number that nobody read.
        let year = |k: &str| k.len() == 4 && (k.starts_with("19") || k.starts_with("20"));
        let read = |i: usize| all.iter().any(|q| q.words.contains(&i));
        if (a.words.end..b.words.start).any(|i| s.words[i].is_number() && !year(k[i]) && !read(i)) {
            continue;
        }
        let (since, until) = (limited(a), limited(b));
        let between = a.words.end..until.max(a.words.end);
        // "Saiu de 18 reais e foi pra 32", "de 10 por mês pra 30"
        let goes_on = |i: usize| {
            [lang.and, lang.changes, lang.about]
                .iter()
                .any(|l| lang.is(k[i], l))
        };
        let to = between
            .clone()
            .next_back()
            .is_some_and(|i| lang.is(k[i], lang.to))
            && match between.len() {
                ..=2 => true,
                3 if rate(between.start) => true,
                3 | 4 => (between.start..between.end - 1).all(goes_on),
                _ => false,
            };
        let from = since.checked_sub(1).is_some_and(|i| lang.is(k[i], lang.from));
        // The verb may be in the clause before: "caiu 3%, de 5,80 pra 5,62".
        let goes_from = to && from;
        let goes = goes_from && any(since.saturating_sub(5)..since, lang.changes);
        // "Viraram quase 5 mil", but not "300 viram o anúncio e 12 clicaram".
        let verb = between
            .clone()
            .rev()
            .find(|i| !lang.is(k[*i], lang.about) && !lang.is(k[*i], "mais|de|un|into|a"));
        let becomes = between.len() <= 6 && verb.is_some_and(|i| lang.is(k[i], lang.becomes));
        // "O que era 250 reais sai por 175", but not "o básico 29, o completo sai por 59"
        let sold = [a, b].iter().any(|q| q.kind == Kind::Money)
            && takes(SOLD, &k[between.clone()]) == Some(between.len())
            && s.words[between.start - 1..between.end]
                .iter()
                .all(|t| t.stop.is_none());
        let here = a.words.start.saturating_sub(8)..a.words.start;
        let there = between.start.max(b.words.start.saturating_sub(8))..b.words.start;
        // "She was getting 9, 9 no shows a month, and now it's like 2": the same number again is not another
        // one.
        let others = all.iter().any(|q| q.value != a.value && q.value != b.value);
        let used_to = |r: Range<usize>| used_to(s, r, lang);
        // "Passou a 20", but not "passou quase 4 mil".
        let past = |i: usize| lang.is(k[i], "passou|pasó") && !lang.is(k[i + 1], "a|pra|para");
        let now = |mut r: Range<usize>| r.any(|i| lang.is(k[i], lang.now) && !past(i));
        let then_and_now = used_to(here.clone()) && now(there.clone()) && !others;
        // "Hoje eu gasto meia hora, antes eram 4": the other way round.
        let now_and_then = !then_and_now && now(here.clone()) && used_to(there.clone()) && !others;
        if !(goes || becomes || sold || then_and_now || now_and_then)
            || another(s, a, b, lang)
            || unsure(s, &a.words, lang)
        {
            continue;
        }
        // "A reunião passou de 14 pra 16 horas": from one hour of the day to another, or how long it takes?
        let hours = lang.is(b.unit(), "horas|hours") && [a, b].iter().all(|q| (7.0..24.0).contains(&q.value));
        if goes
            && hours
            && any(
                since.saturating_sub(5)..since,
                "passou|passaram|mudou|moved|pasó|cambió",
            )
        {
            return Some(None);
        }
        // "It would drop from 100 to 50, and it never did"
        if (goes || becomes) && any(since.saturating_sub(6)..until, lang.would) {
            return Some(None);
        }
        // "Era 1 real, virou 2, virou 5, e hoje é 8": no two of them are what happened.
        let again = |c: &Quantity| {
            let near = c.words.start.saturating_sub(4).max(b.words.end)..c.words.start;
            let same = c.kind == b.kind && c.unit() == b.unit();
            let last = near.clone().next_back().is_some_and(|i| lang.is(k[i], lang.to));
            same && c.value != b.value && (last || any(near.clone(), lang.becomes) || any(near, lang.now))
        };
        if all[j + 1..].iter().any(again) {
            return Some(None);
        }
        // "Caiu de 30 para 12 mil"
        let verb = |list: &str| any(since.saturating_sub(4)..since, list);
        let up = match (verb(lang.rises), verb(lang.falls)) {
            (true, false) => Some(true),
            (false, true) => Some(false),
            _ => None,
        };
        let Some((a, b)) = in_one_power(a, b, up, lang) else {
            continue;
        };
        let (a, b) = (&a, &b);
        let wrong = |(x, y): (f64, f64)| x == y || up.is_some_and(|up| up != (y > x));
        if a.value <= 0.0 || a.sizes(b).is_some_and(wrong) {
            continue;
        }
        // What is said of each one: "30% reclamava, hoje 95% elogia", "12 mil por ano e hoje 8 mil por mês".
        let ends = |i: &usize| {
            let lists = [lang.and, lang.now, lang.then, lang.becomes, lang.changes, BUT];
            lists.iter().any(|l| lang.is(k[*i], l)) || lang.is(k[*i], lang.to) && !rate(*i)
        };
        let end = s.clause(a.words.end - 1).end.min(until);
        let mut of_a = a.words.end..end;
        of_a.end = of_a.clone().find(ends).unwrap_or(end).max(a.words.end);
        while !of_a.is_empty() && lang.is_weak(k[of_a.end - 1]) {
            of_a.end -= 1;
        }
        let mut of_b = rest_of_clause(s, b.words.end, 8, lang);
        let left = of_b.is_empty() && has_content(&s.words[b.words.end..s.clause(b.words.end - 1).end], lang);
        // "400 a month, and now 90": it goes for both.
        let shared = of_b.is_empty() && !left && rate(of_a.start);
        let apart = !of_a.is_empty() && k[of_a.clone()] != k[of_b.clone()] && !shared;
        let fits = |r: &Range<usize>| r.len() <= 5 && letters(&s.words[r.clone()]) <= 26;
        if apart && (left || !fits(&of_a) || !fits(&of_b)) {
            continue;
        }
        // "…118 sacas por hectare, mas só no irrigado"
        let only = condition(s, of_b.end, lang).filter(|c| letters(&s.words[of_b.start..c.end]) <= 60);
        if let Some(c) = only.filter(|_| !apart && !shared) {
            of_b.end = c.end;
        }
        let (old, new, unit) = if now_and_then {
            both(b, a, lang)
        } else {
            both(a, b, lang)
        };
        let side = |from: Range<usize>, text: String, of: &Range<usize>| {
            let of = if apart { of.clone() } else { of.start..of.start };
            let all = [say_on(&s.words[from]), text, say_on(&s.words[of])];
            all.iter()
                .filter(|w| !w.is_empty())
                .cloned()
                .collect::<Vec<_>>()
                .join(" ")
        };
        let (from_a, from_b) = (since..a.words.start, until..b.words.start);
        let text = if now_and_then {
            format!("{}\n{}", side(from_b, old, &of_b), side(from_a, new, &of_a))
        } else {
            format!("{}\n{}", side(from_a, old, &of_a), side(from_b, new, &of_b))
        };
        let detail = match (apart, shared) {
            (true, _) => String::new(),
            (_, true) => say_on(&s.words[of_a]),
            _ => say_on(&s.words[of_b.clone()]),
        };
        // "O custo caiu de" is "o custo", and "our page used to load" is "our page".
        let mut lead = without_leads(&s.words, s.clause(since).start..since, lang);
        if then_and_now && !goes {
            while !lead.is_empty() && lang.is(k[lead.start], lang.then) {
                lead.start += 1;
            }
            let verb = |i: &usize| used_to(*i..*i + 1) && (*i == 0 || !lang.is(k[i - 1], OPEN));
            lead.end = lead.clone().find(verb).unwrap_or(lead.end);
        }
        let verbs = [lang.from, lang.changes, lang.then, lang.about, lang.not];
        while lead.end > lead.start && {
            let last = k[lead.end - 1];
            lang.is_weak(last) || verbs.iter().any(|v| lang.is(last, v))
        } {
            lead.end -= 1;
        }
        // "Vinham 20 por dia, hoje são 80"
        if lead.len() == 1 && ["am", "ían", "aban"].iter().any(|e| k[lead.start].ends_with(e)) {
            lead.end = lead.start;
        }
        lead = kicker(s, lead, lang);
        // "Hoje eu levo", over what it took before.
        let today = now_and_then && any(lead.clone(), lang.now);
        if today || lead.len() > 6 || s.words[lead.clone()].iter().any(|t| t.is_number()) {
            lead = since..since;
        }
        // "O dólar caiu 3%, de 5,80 pra 5,62"
        let clause = s.clause(since).start;
        if clause > 0 && clause + 1 == since && goes_from {
            let before = without_leads(&s.words, s.clause(clause - 1), lang);
            if before.len() <= 6 && has_content(&s.words[before.clone()], lang) {
                lead = before;
            }
        }
        // "Era a 12, agora é a 14", "passou de 8 pra 80": of what?
        let nameless = a.kind == Kind::Bare && b.kind == Kind::Bare;
        let score = match nameless {
            true if lead.is_empty() && detail.is_empty() && !apart => 3.0,
            true => 4.0,
            false => 5.0,
        };
        let what = Highlight {
            look: HighlightLook::Compare,
            kicker: say(&s.words[lead.clone()]),
            text,
            detail: if unit.is_empty() || detail.is_empty() {
                unit + &detail
            } else {
                // "Euros, pero solo hoy"
                let comma = !apart && !shared && s.words[b.words.end - 1].stop.is_some();
                [unit, detail].join(if comma { ", " } else { " " })
            },
            ..Highlight::default()
        };
        let mut beats = vec![s.words[a.words.start].at.start, s.words[b.words.start].at.start];
        if now_and_then {
            beats.reverse();
        }
        let from = if lead.is_empty() { since } else { lead.start };
        let at = from..of_b.end.max(b.words.end);
        let d = Draft::new(score, s, at.clone(), what, beats, lang);
        let mut d = d.made_of(s, &a.words).made_of(s, &b.words);
        // Nobody knows such numbers by heart.
        d.score += if nameless {
            0.0
        } else {
            0.5 * s.doubt(&at).min(2.0)
        };
        return Some(Some(d));
    }
    None
}
impl Quantity {
    /// Whether one may become the other.
    fn compares(&self, other: &Self) -> bool {
        let bare = |q: &Self| q.kind == Kind::Bare;
        let same = self.kind == other.kind && (self.kind != Kind::Thing || self.alike(other));
        // "De 2 para 3 horas e meia": there "e meia" is not of the first one.
        same || bare(self) != bare(other) && self.plain() && other.plain()
    }
}
/// Whether the second number is not what the first one became: "tinha 30, agora entraram mais 20", "pagava
/// 100 e hoje ganho 50", "devia 30 mil e hoje tenho 100 mil", "500 gramas de farinha e agora 10 gramas de
/// sal".
fn another(s: &Sentence, a: &Quantity, b: &Quantity, lang: &Lang) -> bool {
    let k = s.keys();
    let near = |q: &Quantity, list: &str| {
        let after = q.words.end..(q.words.end + 2).min(s.clause(q.words.end - 1).end);
        let before = q.words.start.saturating_sub(4).max(s.clause(q.words.start).start)..q.words.start;
        k[before].iter().chain(&k[after]).any(|k| lang.is(k, list))
    };
    let right_by = |q: &Quantity, list: &str| {
        let clause = s.clause(q.words.start);
        let is = |i: usize, list: &str| clause.contains(&i) && lang.is(k[i], list);
        // "20 a mais", but not "45 em menos de um ano"
        let after = q.words.end + usize::from(is(q.words.end, "a|de"));
        q.words.start > 0 && is(q.words.start - 1, list) || is(after, list)
    };
    // What each one is of.
    let of = |q: &Quantity| {
        let said = s.words[q.words.end - 1].stop.is_none() && lang.is(k.get(q.words.end)?, "de|of");
        k.get(q.words.end + 1).filter(|_| said).copied()
    };
    let verb = |r: Range<usize>, list: &str| k[r].iter().any(|k| list.split('|').any(|v| k.starts_with(v)));
    let (before, after) = (0..a.words.start, a.words.end..s.words.len());
    let paid =
        verb(before.clone(), lang.pays) && verb(after.clone(), lang.earns) && !verb(after.clone(), lang.pays);
    let earned =
        verb(before.clone(), lang.earns) && verb(after.clone(), lang.pays) && !verb(before, lang.pays);
    // Losing hours is spending them.
    let lately = a.words.start.saturating_sub(4).max(s.clause(a.words.start).start)..a.words.start;
    let owes = |r: Range<usize>| k[r].iter().any(|k| lang.is(k, lang.owes));
    let owed = a.kind != Kind::Time && owes(lately) != owes(after);
    let differ = of(a).zip(of(b)).is_some_and(|(a, b)| a != b);
    // "A 20 dollar fee"
    let fee = |q: &Quantity| {
        let goes_on = s.words.get(q.words.end).is_some_and(|t| means(t, lang));
        q.value >= 2.0 && k[q.words.end - 1] == "dollar" && goes_on
    };
    right_by(b, lang.added) || near(b, lang.wanted) || paid || earned || owed || differ || fee(a) != fee(b)
}
/// "De 80 para 120 mil": the first one is of thousands too. `up`: whether it is said that it grew. `None`
/// when nobody can tell what it is: "foi de 100 para 20 mil".
fn in_its_power(a: &Quantity, b: &Quantity, up: Option<bool>, lang: &Lang) -> Option<Quantity> {
    let whole = a.kind != Kind::Bare || a.value.abs() >= 1000.0;
    if a.power != 1.0 || b.power == 1.0 || whole {
        return Some(a.clone());
    }
    let of = b.value / b.power;
    let shares = match up {
        Some(false) => a.value > of,
        _ => a.value < of,
    };
    if shares {
        return Some(shared(a, b, lang));
    }
    // "Subiu de 500 para 20 mil"
    (up == Some(true)).then(|| a.clone())
}
/// `q` in the thousands or millions of `of`: "80 mil" beside "120 mil".
fn shared(q: &Quantity, of: &Quantity, lang: &Lang) -> Quantity {
    let word = of
        .figure
        .trim_start_matches(|c: char| c.is_ascii_digit() || ".,".contains(c));
    let value = q.value * of.power;
    Quantity {
        value,
        power: of.power,
        figure: if word.is_empty() {
            plain(value, lang.decimal_comma)
        } else {
            format!("{}{}", q.figure, of_many(word, q.value >= 2.0))
        },
        ..q.clone()
    }
}
/// Both, when it is known what they are.
fn in_one_power(a: &Quantity, b: &Quantity, up: Option<bool>, lang: &Lang) -> Option<(Quantity, Quantity)> {
    let short = b.power == 1.0 && a.power != 1.0 && b.kind == Kind::Bare && b.value < 1000.0;
    if !short {
        return Some((in_its_power(a, b, up, lang)?, b.clone()));
    }
    // "Subiu de 10 mil para 12" and "caiu de 10 mil para 800"; but in "caiu de 10 mil para 8" nobody knows.
    let grown = b.value * a.power > a.value;
    match up {
        Some(true) if grown => Some((a.clone(), shared(b, a, lang))),
        Some(false) if grown => Some((a.clone(), b.clone())),
        _ => None,
    }
}
/// "Milhão" or "milhões", with what is before it.
fn of_many(word: &str, many: bool) -> String {
    let ends = [("lhão", "lhões"), ("llón", "llones")];
    for (one, all) in ends {
        let (from, to) = if many { (one, all) } else { (all, one) };
        if let Some(w) = word.strip_suffix(from) {
            return format!("{w}{to}");
        }
    }
    word.to_string()
}
/// The two as they go side by side, and what is said of both under them. `None` when nobody can tell how much
/// each is.
pub fn compared(a: &Quantity, b: &Quantity, lang: &Lang) -> Option<(String, String, String)> {
    let (a, b) = in_one_power(a, b, None, lang)?;
    (a.compares(&b) && a.value != b.value).then(|| both(&a, &b, lang))
}
fn both(a: &Quantity, b: &Quantity, lang: &Lang) -> (String, String, String) {
    let (mut a, mut b, mut unit) = (a.clone(), b.clone(), String::new());
    if a.kind != b.kind {
        let known = if a.kind == Kind::Bare { &b } else { &a };
        let (before, after) = (known.before.clone(), known.after.clone());
        let glued = !after.starts_with(' ');
        if !glued {
            // "De 70 pra 118 sacas": what they are goes under both.
            unit = known.unit().to_string();
        }
        for q in [&mut a, &mut b] {
            q.after = if glued { after.clone() } else { String::new() };
            if q.kind == Kind::Bare && before.contains(|c: char| !"+-−".contains(c)) {
                q.before = before.clone();
            }
        }
    }
    // "R$ 1.000" beside "R$ 2 mil" are not read as the same thing.
    let whole = |q: &Quantity| q.value.fract() == 0.0 && q.value.abs() < 1e6;
    if (a.power == 1.0) != (b.power == 1.0) && whole(&a) && whole(&b) {
        for q in [&mut a, &mut b] {
            q.figure = plain(q.value, lang.decimal_comma);
        }
    }
    (a.text(), b.text(), unit)
}
