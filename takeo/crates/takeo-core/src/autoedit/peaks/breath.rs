//! Who speaks stops for a moment, and nothing was written there. Was it only to breathe, or does another
//! sentence begin? To take two for one shows what nobody said, and to cut one in two leaves out what makes it
//! true: "se você pagar à vista | custa 90 reais". So it goes on only when it can be nothing else.

use super::lexicon::{takes, Lang, Takes};
use super::lists::{scored, told_to_do};
use super::rest::{narrows, says_where, tells, with, CLOSES, PLACES, THAN};
use super::words::{acts, means, Stop, Tok, NOT_SO, OR};

const IS: &str = "é|são|is|are|es|son";
/// What is done after something else.
const NEXT: &str =
    "then|later|finally|lastly / at last / at|in the end / after that / depois|então|finalmente|enfim|aí|daí \
     / por fim|último / no fim|final / em seguida / luego|después|entonces / por fin|último / al fin|final";
/// A sentence that has more words than this has no end that anybody heard.
const LONG: usize = 80;
/// What a verb that needs an amount ends with: "economizou", "vendimos", "saved".
const DID: [&[&str]; 3] = [
    &[
        "ou", "eu", "iu", "ei", "amos", "emos", "imos", "aram", "eram", "iram",
    ],
    &["ed"],
    &["ó", "é", "í", "amos", "emos", "imos", "aron", "ieron"],
];
/// "Na primeira compra" only says where or when.
const SHORT: usize = 4;
/// More words than this may say something of their own.
const FEW: usize = 5;

/// "Uma coisa que eu faço questão que vocês gravem | alergia não é observação", "presta atenção no que eu vou
/// falar": these only say that it comes.
pub const COMES: &str =
    "que vocês|você|cês|todos|todas gravem|grave|guardem|guarde|lembrem|lembre|saibam|saiba|entendam|entenda \
     / no que eu vou falar|dizer|contar / é o seguinte / you to remember|know|understand / what im \
     about|going|gonna to? say|tell you? / heres the thing / que recuerden|recuerdes|sepan|sepas|entiendan|\
     entiendas / a? lo que voy|les|te a|voy a? decir|contar / es lo siguiente";
/// Whether no sentence ends with the last of these words: "o segredo é | treinar", "the price of | the
/// house".
pub fn waits(said: &[Tok], lang: &Lang) -> bool {
    /// "É isso que é", "know who you are"
    const ASKED: &str = "que|como|ele|ela|eles|elas|você|vocês|isso|what|it|you|they|we|he|she|that|this|\
                         there|here|cómo|él|ella|ellos|ellas|usted|ustedes|eso|así|assim|aqui|aí|aquí|ahí";
    /// These do something, and then it is said what. But "é com você", "quem faz sou eu".
    const I: &str = "eu|cê|i|we|they|he|she|yo|tú";
    const TO_WHOM: &str =
        "de|pra|para|com|por|em|entre|como|igual|nem|é|era|fui|sou|foi|of|for|to|with|than|like|as|es|soy|\
         con|en|según|segundo";
    /// To these something may be done: "eu trouxe ela".
    const THEY: &str = "ele|ela|eles|elas|você|vocês|nós|usted|ustedes|él|ella|ellos|ellas|nosotros|you|it";
    const THAT: &str =
        "que|se|quando|porque|mas|enquanto|that|if|when|because|but|while|si|cuando|pero|mientras";
    /// "O aluguel, fora | o condomínio, custa 900 reais"
    const ASIDE: &str =
        "fora|tirando|sem|só|menos|exceto|incluindo|contando|just|except|excluding|including|counting|\
         without|aparte|salvo|excepto|incluyendo|sin";
    /// "In | two weeks", but not "come in".
    const ALONE: &str = "in|to|at|on|with|for|from|by|about|between|under|entre|desde";
    let never = match lang.code {
        "pt" => {
            "o|a|os|as|ao|à|aos|às|de|do|da|dos|das|em|no|na|nos|nas|num|numa|com|por|pra|pro|para|durante|\
             sobre|e|ou|que|se|mas|porque|quando"
        }
        "es" => {
            "el|la|los|las|un|al|a|de|del|en|con|por|para|durante|sobre|y|o|que|si|pero|porque|cuando|mi|tu|\
             su"
        }
        _ => "the|a|an|its|thats|theres|of|and|or|but|if|than|as|because|when|every|my|your|our|their",
    };
    let named = |b: &Tok| !lang.is(&b.key, ASKED);
    let that = |b: &Tok| b.stop.is_some() || lang.is(&b.key, THAT);
    let from = said
        .iter()
        .rev()
        .skip(1)
        .take(LONG)
        .position(|t| t.stop.is_some());
    let from = from.map(|n| said.len() - 1 - n);
    // "Escolhe o período e por fim | confere os números"
    let last = said.iter().rev().take(5).position(|t| lang.is(&t.key, lang.and));
    let then = last.filter(|n| *n > 0).is_some_and(|n| {
        let from = said.len() - n;
        let k = keys_of(&said[from..]);
        // "E na última | conversa com o gestor", but not "a segunda e a terceira"
        let nth =
            |k: &str| lang.is(k, "último|última|last|next") || lang.ordinals.iter().any(|o| lang.is(k, o));
        let the = |k: &&str| lang.is(k, "o|a|no|na|the|in|on|el|la|en|lo");
        let which = nth(k[n - 1]) && k[..n - 1].iter().all(the);
        takes(NEXT, &k) == Some(n) || which && !(from > 1 && nth(&said[from - 2].key))
    });
    match said {
        _ if then || announces(said) => true,
        // "O prazo, que é | 30 de maio", but not "sei lá o que é".
        [.., a, b, t] if lang.is(&t.key, IS) && lang.is(&b.key, "que|which") && a.stop.is_some() => true,
        // "O segredo, e aí é que tá a pegadinha, é | não fazer nada"
        [.., b, t] if lang.is(&t.key, IS) => b.stop.is_some() || named(b),
        [.., b, t] if lang.is(&t.key, I) => b.stop.is_some() || !lang.is(&b.key, TO_WHOM),
        [.., b, a, t] if a.key == "a" && t.key == "gente" => that(b),
        [.., b, t] if lang.is(&t.key, THEY) => that(b),
        [.., b, t] if lang.is(&t.key, ASIDE) => b.stop.is_some() || lang.is(&b.key, "not|without|sem|sin"),
        // "The trick is to | not stir it"
        [.., b, t] if t.key == "to" && lang.is(&b.key, "is|was") => true,
        [.., t] if said.len() - from.unwrap_or(0) == 1 && lang.is(&t.key, ALONE) => true,
        // "Quatro em cada | dez", and "um | curso só", but not "custam 5 reais cada" nor "só um"
        [.., b, t] if lang.is(&t.key, "cada") => lang.is(&b.key, "a|de|em|e|por|pra|para|com|en|y|con"),
        [.., b, t] if lang.code != "en" && lang.is(&t.key, "um|uma|uns|umas|una|unos|unas") => {
            !lang.is(&b.key, "cada|só|mais|a|por|nem|solo|sólo|más|ni")
        }
        [t] if [I, THEY].iter().any(|l| lang.is(&t.key, l)) => true,
        [.., t] => lang.is(&t.key, never) || from.is_some_and(|i| only_begins(said, i, lang)),
        [] => false,
    }
}
/// Whether the last words of `said` only say that what comes matters.
pub fn announces(said: &[Tok]) -> bool {
    let k = keys_of(&said[said.len().saturating_sub(8)..]);
    (0..k.len()).any(|i| takes(COMES, &k[i..]) == Some(k.len() - i))
}
/// What who begins again after a silence had said already.
pub enum Again {
    /// So many words, one by one: "and it's | it's 2 inches".
    Same(usize),
    /// Only of what it is, in the first words that come: "the other one was | it was 38,500".
    It(usize),
}
/// Whether the words `ahead` begin again what the last ones of `said` had begun.
pub fn begins_again(said: &[Tok], ahead: &[Tok], lang: &Lang) -> Option<Again> {
    const MOST: usize = 3;
    const WAS: &str = "é|são|foi|foram|era|eram|is|are|was|were|es|son|fue|fueron|será|sería|seria";
    const IT: &str = "it|they|he|she|ele|ela|eles|elas|él|ella|ellos|ellas";
    /// "The problem was | it was 3 in the morning"
    const THAT: &str = "problem|issue|trouble|thing|point|catch|truth|reason|problema|questão|ponto|coisa|\
                        verdade|detalhe|motivo|cosa|punto|verdad|detalle";
    let near = |t: &[Tok]| t.iter().all(|t| t.stop.is_none() && !number(t, lang));
    let same = |n: &usize| {
        let (before, a) = said.split_at(said.len() - n);
        if !near(a) || !near(&ahead[..*n]) || keys_of(a) != keys_of(&ahead[..*n]) {
            return false;
        }
        // But not "vendi o carro | o carro era velho", nor "eu disse que não | não fui eu", nor "no es la
        // solución | la solución es dormir".
        let lead = |t: &Tok| lang.is(&t.key, lang.leads) && !lang.is(&t.key, IS);
        let begins = before.last().is_none_or(|t| t.stop.is_some() || lead(t));
        let small = || a.iter().all(|t| lang.is_weak(&t.key)) && waits(said, lang);
        !a.iter().any(|t| lang.is(&t.key, lang.turns)) && (begins || small())
    };
    let most = MOST.min(said.len()).min(ahead.len().saturating_sub(1));
    if let Some(n) = (1..=most).rev().find(same) {
        return Some(Again::Same(n));
    }
    let [.., what, last] = said else { return None };
    let [it, was, a, more @ ..] = ahead else {
        return None;
    };
    let much = number(a, lang) || a.stop.is_none() && more.first().is_some_and(|b| number(b, lang));
    let again = last.stop.is_none() && near(&ahead[..2]) && last.key == was.key;
    let again = again && much && !lang.is(&what.key, THAT);
    (again && lang.is(&was.key, WAS) && lang.is(&it.key, IT)).then_some(Again::It(2))
}
/// Whether the words from `from` on only say that one more part comes: "a camera, a microphone, and finally |
/// a good light", "o preço, o prazo, e a mais importante | a garantia".
fn only_begins(said: &[Tok], from: usize, lang: &Lang) -> bool {
    const BEST: &str = "o|a|the|el|la|lo mais|most|más|último|última|last|principal|main";
    let k = keys_of(&said[from..]);
    let and = usize::from(lang.is(k[0], lang.and));
    let best = and == 1 && takes(BEST, &k[1..]).is_some_and(|n| (1..=1 + n).contains(&(k.len() - n)));
    takes(NEXT, &k[and..]) == Some(k.len() - and) || best
}
/// Whether the last of the words `said` is the next number of what is told one by one: "one, charge it, two |
/// format it". What it numbers is not so many of anything.
pub fn counts_off(said: &[Tok], lang: &Lang) -> bool {
    let value = |t: &Tok| {
        lang.in_words(&[t])
            .map(|n| n.0)
            .or(lang.is(&t.key, "um|uma|one|un|uno|una").then_some(1.0))
    };
    let alone = |i: &usize| said[*i].stop.is_some() && (*i == 0 || said[*i - 1].stop.is_some());
    let [.., before, last] = said else {
        return false;
    };
    let last = value(last).filter(|_| before.stop.is_some() && last.stop.is_none());
    // Something was said between them: not "um, dois, três | minutos".
    let before = || {
        (0..said.len() - 2)
            .rev()
            .take(LONG)
            .filter(alone)
            .find_map(|i| value(&said[i]))
    };
    last.is_some_and(|b| before() == Some(b - 1.0))
}

/// What stands at the silence between the words `said` and the words `ahead`, when these can only be more of
/// the same sentence: nothing, or a comma. `long`: nobody takes that long to breathe.
pub fn goes_on(said: &[Tok], ahead: &[Tok], long: bool, lang: &Lang) -> Option<Stop> {
    /// What is further away says nothing of this silence.
    const NEAR: usize = 12;
    let from = said.len().saturating_sub(LONG);
    let from = from
        + said[from..]
            .iter()
            .rposition(|t| t.stop.ends())
            .map_or(0, |i| i + 1);
    let (before, said) = said.split_at(from);
    // Only a part of a list goes on after a comma that nobody closed.
    let comma = said.last().is_some_and(|t| t.stop.is_some());
    let from = said.iter().rev().skip(1).position(|t| t.stop.is_some());
    let from = from.map_or(0, |n| said.len() - 1 - n);
    let end = ahead.iter().position(|t| t.stop.ends());
    let next = &ahead[..end.map_or(ahead.len(), |i| i + 1).min(NEAR)];
    let end = next.iter().position(|t| t.stop.is_some());
    let s = Silence {
        before,
        said,
        clause: &said[from..],
        next,
        first: &next[..end.map_or(next.len(), |i| i + 1)],
        ahead,
        k: keys_of(next),
        lang,
    };
    if s.clause.is_empty() || next.is_empty() || s.takes_back() {
        return None;
    }
    if s.may_be_one_number() {
        return None;
    }
    // "Primeiro mede | a parede, depois…", "primeiro o cliente | liga, depois…": one part, and no comma.
    let one = || s.is_done_to() || s.does_it(said) || s.is_which();
    let part = s.is_a_part();
    if part.is_some() || long || comma {
        // "No fim do ano isso deu… | 13 mil reais": who waits that long wants everybody to hear it.
        let told = long && !comma && s.is_how_many();
        return part
            .map(|p| match p {
                _ if comma => Stop::Comma,
                Stop::Comma if one() => Stop::None,
                p => p,
            })
            .or(told.then_some(Stop::None));
    }
    let more = s.completes()
        || s.is_which()
        || s.adds_a_number()
        || s.is_how_many()
        || s.is_the_end()
        || s.tells_more();
    if s.only_names() || more {
        return Some(Stop::None);
    }
    // "O segredo, e aí é que tá a pegadinha | é não fazer nada": what was said in passing ends there.
    let passing = from > 0 && s.is_in_passing();
    if s.says_what() || s.does_it(said) || s.that().is_some_and(|c| s.does_it(c)) {
        return Some(if passing { Stop::Comma } else { Stop::None });
    }
    let comma = || {
        passing && s.does_it(&said[..from]) || s.is_one_of_them() || s.waited() || s.turns() || s.comes_then()
    };
    s.adds().or_else(|| comma().then_some(Stop::Comma))
}
/// Whether the words `next`, which end with a question, ask it by themselves: "the course costs 50 dollars |
/// is it worth it?". But "o desconto vale | na primeira compra?" is all of it.
pub fn asks_alone(next: &[Tok], lang: &Lang) -> bool {
    let asks = match lang.code {
        "pt" => {
            "que tal / será / sabe|sabia|adivinha|acredita|concorda|percebe|percebeu|entendeu|cadê / faz|fez \
             sentido / vale a pena / dá pra / e aí|você|vocês|agora / por quê|que / o que|quê / quem|como|\
             quanto|quantos|quantas|qual|quais"
        }
        "es" => {
            "qué|cómo|quién|cuánto|cuántos|cuántas|cuál|cuáles|verdad|sabes|sabías|adivina|crees|entiendes / \
             por qué / tiene sentido / vale la pena / y tú|usted|ustedes|ahora"
        }
        _ => {
            "is|are|was|were|do|does|did|can|could|would|will|have|has|should|isnt|arent|doesnt|dont it|\
             that|this|he|she|they|we|you|i|there|the|a|my|your|anyone|anybody|people / how|what|why|who|\
             which|right|guess / make|makes|made sense / and you"
        }
    };
    takes(asks, &keys_of(next)).is_some()
}

struct Silence<'a> {
    /// The sentences before it, the one that may go on, and the last clause of that.
    before: &'a [Tok],
    said: &'a [Tok],
    clause: &'a [Tok],
    /// What comes after it, up to a full stop or to the next silence, and the first clause of that.
    next: &'a [Tok],
    first: &'a [Tok],
    /// The same, with what is said after the silences that follow.
    ahead: &'a [Tok],
    k: Vec<&'a str>,
    lang: &'a Lang,
}
impl Silence<'_> {
    fn is(&self, i: usize, list: &str) -> bool {
        self.k.get(i).is_some_and(|k| self.lang.is(k, list))
    }
    fn begins(&self, list: &str) -> bool {
        takes(list, &self.k).is_some()
    }
    fn number(&self, t: &Tok) -> bool {
        number(t, self.lang)
    }
    /// "90% das pessoas desistem | só que não", "90 reais | não, 60 reais". But not "um desconto de 50% | não
    /// resolve um produto ruim".
    fn takes_back(&self) -> bool {
        /// "Muita gente faz | o contrário"
        const OPPOSITE: &str = "o|contrário|inverso|al|lo";
        let lang = self.lang;
        let corrects = takes(lang.corrects, &self.k).is_some_and(|n| {
            let not = lang.is(self.k[0], lang.not) || self.k[0] == "no";
            let not = n == 1 && not && self.next[0].stop.is_none();
            !not || self.next.get(1).is_some_and(|t| self.number(t))
        });
        // "50% de desconto | ou era 40", "… | é o contrário"
        let or = takes(OR, &self.k).filter(|n| self.first.len() <= n + 3);
        let or = or.is_some_and(|n| self.next.get(n).is_some_and(|t| self.number(t)));
        let not_so = takes(NOT_SO, &self.k) == Some(self.first.len()) && !self.is(0, OPPOSITE);
        corrects || or || not_so || self.begins(lang.denies) || self.begins(lang.refutes)
    }
    /// Whether what comes next is short, and there is nothing after it.
    fn short(&self) -> bool {
        self.first.len() <= SHORT && self.ends()
    }
    /// With a full stop that somebody wrote: "as vendas cresceram 38% | em 2023 | a gente abriu outra loja"
    /// may be either.
    fn ends(&self) -> bool {
        self.first.last().is_some_and(|t| t.stop.ends() && !t.silent)
    }
    /// Whether nobody else can say what comes next: "é", "is", which goes with what was said.
    fn does(&self, k: &str) -> bool {
        does(k, self.lang)
    }
    /// Whether the last clause was only said in passing: "o aluguel, sem contar a luz | custa 900 reais".
    fn is_in_passing(&self) -> bool {
        const OPENS: &str =
            "e|mas|que|não|sem|com|fora|tirando|incluindo|contando|inclusive|and|but|which|who|not|with|\
             without|including|excluding|counting|even|y|pero|no|sin|con|incluyendo|contando|aparte";
        self.lang.is(&self.clause[0].key, OPENS)
    }
    /// Whether an amount is missing after the last word: "a gente economizou | 12 mil reais", but not "a
    /// gente foi embora cedo | 40 reais".
    fn misses_an_amount(&self) -> bool {
        const HAS: &str = "tem|têm|temos|tenho|teve|tinha|tinham|deu|dá|fez|fiz|leva|levam|dura|demora|\
                           precisa|precisam|pede|exige|chega|foi|foram|era|eram|have|has|had|got|gets|need|\
                           needs|take|takes|took|make|makes|made|did|was|were|spent|lost|sold|lasts|weighs|\
                           reached|hit|won|tiene|tienen|tenemos|tengo|tuvo|tenía|hay|hizo|hicimos|dio|da|\
                           fue|fueron|eran|dura|necesita|necesitas|pide|\
                           lleva|devolve|cobra|oferece|vende|entrega|gasta|consome|usa|economiza|poupa|rende|\
                           representa|concentra|responde|atende|returns|offers|charges|uses|sells|gives|\
                           saves|holds|covers|devuelve|ofrece|ahorra|cobran|vendo|cobro|gasto|economizo|\
                           ahorro";
        const ONLY: &str = "só|apenas|quase|até|only|just|almost|nearly|solo|sólo|casi|hasta";
        /// Not after any other: "I gave up | 50 pounds", "hurry up | 50% off".
        const WENT: &str =
            "went|go|goes|going|gone|came|comes|come|been|moved|is|are|was|were|its|shot|jumped|climbed|\
             dropped|fell|crept";
        const BROUGHT: &str = "brings|bring|drove|drives|drive|pushed|push|speeds|speed|sped";
        const GOT: &str = "got|get|gets|getting";
        let lang = self.lang;
        let said = |t: &&Tok| !lang.is(&t.key, lang.about) && !lang.is(&t.key, ONLY);
        let mut said = self.clause.iter().rev().filter(said).peekable();
        // "Sales grew by | twenty percent"
        let by = said
            .next_if(|t| lang.code == "en" && lang.is(&t.key, "by|to"))
            .is_some();
        let Some(last) = said.next() else {
            return false;
        };
        let k = last.key.as_str();
        // "It comes out to | 13,460 dollars", "that adds up to | 50"
        const COMES: &str = "comes|came|come|adds|added|works|worked|amounts|amounted|goes|went|equals|equal";
        let way = lang.is(k, "up|down|out");
        let before = said.next().map(|t| t.key.as_str());
        if by && lang.is(before.filter(|_| way).unwrap_or(k), COMES) {
            return true;
        }
        // "That brought the price down | 50 dollars", "we got our bill down | 40", but not "I got up | 40
        // minutes late"
        let first = &self.clause[..self.clause.len() - 1];
        let brought = |t: &Tok| lang.is(&t.key, BROUGHT) || lang.is(&t.key, lang.changes);
        let got = first
            .split_last()
            .is_some_and(|f| f.1.iter().any(|t| lang.is(&t.key, GOT)));
        if way && !before.is_some_and(|k| lang.is(k, WENT)) && !got && !first.iter().any(brought) {
            return false;
        }
        let changes = [lang.rises, lang.falls].iter().any(|l| lang.is(k, l));
        let ends = match lang.code {
            "pt" => DID[0],
            "es" => DID[2],
            _ => DID[1],
        };
        let did = k.chars().count() > 3 && !lang.is_weak(k) && ends.iter().any(|e| k.ends_with(e));
        changes || !by && (did || lang.is(k, HAS) || self.does(k))
    }

    /// Whether nothing was told yet: "um desconto de 50% | não resolve um produto ruim", "a 40 minute video |
    /// nobody watches", "80% das invasões | começam com uma senha fraca".
    fn only_names(&self) -> bool {
        const THE: &str =
            "o|a|os|as|um|uma|meu|minha|meus|minhas|nosso|nossa|nossos|nossas|esse|essa|este|esta|the|an|my|\
             our|this|that|these|those|el|la|los|las|un|una|mi|mis|nuestro|nuestra|nuestros|nuestras|ese|esa";
        // "Um curso de 40 aulas | e 20 pessoas já terminaram" tells two things, and so do "80% dos alunos | o
        // meu curso custa 90 reais" and "a 30 quadros | em 60 só em full hd".
        let other = self.is(0, self.lang.and) || self.is(0, THE) && self.k.len() > 2;
        let place = self.begins(PLACES) && self.first.iter().any(|t| self.number(t));
        !other && !place && just_names(&keys_of(self.said), self.lang).is_some()
    }

    /// "O curso tem trinta | e seis aulas" is 36 of them, or 30 and then 6.
    fn may_be_one_number(&self) -> bool {
        let value = |t: &Tok| self.lang.in_words(&[t]).map(|n| n.0).or(t.key.parse().ok());
        let tens = |a: f64, b: f64| a >= 20.0 && b < 10.0 && a % 10.0 == 0.0 || b < 100.0 && a % 100.0 == 0.0;
        let last = value(&self.clause[self.clause.len() - 1]).filter(|a| *a > 0.0);
        let next = self.next.get(1).filter(|_| self.is(0, self.lang.and));
        let one = last.zip(next.and_then(value)).is_some_and(|(a, b)| tens(a, b));
        // "A consulta custa 200 | e 30 minutos é o tempo dela" are two things.
        one && !self.completes() && !self.tells_of(1)
    }
    /// "Tem desconto de 20 | e 30 por cento", but not "o frete custa 25 | e 38% dos clientes desistem".
    fn adds_a_number(&self) -> bool {
        const OF_IT: &str = "por cento|ciento / percent|cento";
        let lang = self.lang;
        let next = self.is(0, lang.and) && self.first.get(1).is_some_and(|t| self.number(t));
        let k = &self.k[..self.first.len()];
        let rest = k.get(2..).unwrap_or_default();
        let rest = &rest[takes(OF_IT, rest).unwrap_or(0)..];
        // "Custa 2 mil | e 500 reais"
        let all = rest.is_empty() || narrows(rest, lang) || rest.len() == 1 && !self.tells_of(1);
        next && all && self.number(&self.clause[self.clause.len() - 1])
    }
    /// Whether the clause after the silence says something of its word `i`: "dias de teste são grátis".
    fn tells_of(&self, i: usize) -> bool {
        let k = self.k[..self.first.len()].get(i..).unwrap_or_default();
        let end = k
            .iter()
            .position(|k| self.lang.is(k, self.lang.and))
            .unwrap_or(k.len());
        end > 0 && tells(&k[..end], self.lang)
    }
    /// What the last clause says after a "que": "a verdade é que o primeiro mês".
    fn that(&self) -> Option<&[Tok]> {
        const THAN: &str = "do|de|o|lo|mais|menos|más|the|so";
        let that = |i: &usize| {
            let than = *i > 0 && self.lang.is(&self.clause[i - 1].key, THAN);
            self.lang.is(&self.clause[*i].key, "que|that") && !than
        };
        let at = (0..self.clause.len()).rev().find(that)?;
        Some(&self.clause[at + 1..])
    }
    /// "A pasta | errada.", "backups fail | when nobody tests them.": few words, and a full stop that
    /// somebody wrote after them.
    fn is_the_end(&self) -> bool {
        /// These say something alone.
        const ALONE: &str =
            "exato|exatamente|perfeito|show|fim|obrigado|obrigada|tchau|simples|fácil|rápido|mentira|errado|\
             nada|nunca|jamais|sempre|acabou|funciona|funcionou|ponto|fato|óbvio|lógico|legal|ótimo|feito|\
             compensa|resolve|vale|exactly|done|simple|easy|boom|never|nothing|period|true|false|wrong|great|\
             nice|cool|thanks|bye|perfect|perfecto|exacto|gracias|sencillo|cierto|punto|hecho|siempre|\
             genial|funcionó|adiós";
        let lang = self.lang;
        if self.is_done_to() {
            return true;
        }
        if !self.ends() || self.first.len() > FEW {
            return false;
        }
        let last = &self.clause[self.clause.len() - 1];
        // "Você não sobrevive | nem três meses.", "é não fazer | nada."
        let no = self.clause.iter().any(|t| lang.is(&t.key, lang.not));
        let nor = no && self.is(0, "nem|sequer|ni|nada|ninguém|nadie|nothing|nobody");
        let lists = [ALONE, lang.apart, lang.fillers, lang.leads];
        let said = lists.iter().any(|l| self.is(0, l)) || takes(lang.cries, &self.k).is_some();
        let word = self.first.len() == 1 && !said && !self.number(&self.first[0]) && !self.does(self.k[0]);
        // "Publicar todos | los días"
        let all = lang.is(&last.key, "todos|todas") && self.is(0, "os|as|los|las") && self.short();
        let when = self.is(0, "quando|when|cuando") && self.k.len() > 1;
        word || nor || all || when
    }

    /// "Não abrir | o forno.", "terceiro, põe | a luva", "write | it down": what something is done to.
    fn is_done_to(&self) -> bool {
        const THE: &str =
            "o|a|os|as|um|uma|meu|minha|meus|minhas|seu|sua|seus|suas|the|an|my|your|his|her|our|their|el|la|\
             los|las|un|una|mi|mis|tu|tus|su|sus";
        const IT: &str = "it|them down|up|out|off|in|on|away|again|first|twice?";
        /// "A notebook with | your mistakes"
        const WITH: &str = "at|in|on|with|from|by|for|into|about|to";
        /// These come between the steps, and then what is to be done.
        const THEN: &str =
            "e|and|y|depois|então|then|luego|después|entonces|não|not|no|agora|now|ahora|finally|last|next|\
             finalmente|fim|fin|aí|ahí|daí|você|cê|tu|you|we|i|gente|eu|tú|usted|yo";
        let lang = self.lang;
        let last = &self.clause[self.clause.len() - 1];
        // "Confere | o saldo e só compra depois"
        let of = self
            .first
            .iter()
            .take_while(|t| !lang.is(&t.key, lang.and))
            .count();
        let who = takes(lang.subjects, &self.k).is_some();
        let what = self.is(0, THE) && !who && of <= FEW && !tells(&self.k[..of], lang);
        let what = what || lang.code == "en" && takes(IT, &self.k) == Some(self.first.len());
        let before = self
            .clause
            .len()
            .checked_sub(2)
            .map(|i| self.clause[i].key.as_str());
        let nth = |k: &str| lang.ordinals.iter().any(|o| lang.is(k, o));
        let order = before.is_none_or(|k| lang.is(k, THEN) || nth(k));
        let order = order && told_to_do(&[last.key.as_str()], lang);
        // "Be careful not to delete | the original file"
        let to = lang.is(&last.key, WITH) || before == Some("to") && !self.number(last);
        let does = acts(&last.key, lang) || self.does(&last.key) || lang.code == "en" && to;
        // "Medir | a parede, com calma"
        let whole = self.ends() && of == self.first.len();
        let whole = whole || of <= 3 && !self.k.get(of).is_none_or(|k| self.does(k));
        what && (order || does && whole)
    }

    /// "Primeira | regra: o que você não mede", "3 out | of 4", "price | minus cost"
    fn is_which(&self) -> bool {
        const ONE: &str = "passo|coisa|erro|regra|dica|parte|etapa|motivo|razão|step|thing|mistake|rule|tip|\
                           part|reason|paso|cosa|error|regla|consejo|razón";
        let (lang, last) = (self.lang, &self.clause[self.clause.len() - 1]);
        let nth = self.clause.len() == 1 && lang.ordinals.iter().any(|o| lang.is(&last.key, o));
        let of = last.key == "out" && self.is(0, "of");
        nth && self.is(0, ONE) || of || lang.code == "en" && self.is(0, "minus|plus")
    }

    /// An amount that was cut in two.
    fn completes(&self) -> bool {
        /// "Cem reais | por mês", "20 dollars | a month"
        const EVERY: &str = "por|per|a|al|ao|à|cada|every|each la|el? dia|mês|semana|hora|ano|minuto|pessoa|\
                             aluno|cliente|unidade|day|month|week|hour|year|minute|person|student|customer|\
                             unit|día|mes|año|persona|alumno|unidad";
        const CENTS: &str = "centavos|cents|céntimos";
        /// How words of a price begin.
        const BOUGHT: &str = "preço|precio|price|compr|bought|vale|valia|valía|worth";
        let (lang, last) = (self.lang, &self.clause[self.clause.len() - 1]);
        // "38 | por cento", "cento | e vinte reais", and "economizou | 12 mil reais". But in "as vendas
        // cresceram | 30% dos clientes voltaram" that is of something else.
        let whole: Vec<&Tok> = std::iter::once(last).chain(self.next).collect();
        // And "o preço subiu | 90 reais é muito" tells two things.
        const OTHER: &str = "de|do|da|dos|das|del|of|é|são|era|foi|foram|is|are|was|were|es|son|fue|fueron";
        let verb = self.misses_an_amount() && !lang.is(&last.key, IS);
        let own = |n: usize| {
            let of = self.next[..self.next.len().min(n + 3)].iter().skip(n);
            !of.clone().take(1).any(|t| lang.is(&t.key, OTHER))
                && !of.skip(1).any(|t| lang.is(&t.key, "é|is|es"))
        };
        let amount =
            amount(&whole, lang).is_some_and(|n| n > 1) || verb && amount(&whole[1..], lang).is_some_and(own);
        // "2 horas | e meia", "90 reais | e 50 centavos"
        let half = self.is(0, lang.and) && {
            let i = 1 + usize::from(self.is(1, "a"));
            let of = self.number(last) || lang.is(&last.key, lang.time);
            let half = of && self.is(i, lang.half) && self.next[i].stop.is_some();
            // But not "12 reais | e 50 centavos vão pra caixinha".
            let cents = lang.is(&last.key, lang.money) && self.is(2, CENTS);
            half || cents && (self.next[2].stop.is_some() || self.is(3, "por|per|a|al|cada|each|every"))
        };
        // "Custa 38 reais | por mês", "3 | em cada 10"
        let near = &self.clause[self.clause.len().saturating_sub(4)..];
        let rate = near.iter().any(|t| self.number(t)) && takes(EVERY, &self.k) == Some(self.first.len())
            || self.number(last) && self.begins(lang.out_of);
        // "10 | mil", "três | meses", "são três | passos: …", "3 | dos 10 maiores bancos", but not "em 2023 |
        // mil pessoas vieram"
        let counted = self.number(last) && !(last.key.len() == 4 && last.is_number()) && {
            // "O corte custa 45 | minutos depois você sai pronto", "custa 30 | dias de teste são grátis"
            let stems = || {
                lang.pays
                    .split('|')
                    .chain(lang.earns.split('|'))
                    .chain(BOUGHT.split('|'))
            };
            let price = |t: &Tok| stems().any(|s| t.key.starts_with(s));
            let later = self.is(1, "depois|antes|later|ago|before|después") || self.tells_of(0);
            let time = [lang.time, lang.times].iter().any(|l| self.is(0, l));
            let time = time && !(later && self.clause.iter().any(price));
            let unit = (time || self.is(0, lang.listed)) && self.k[0].ends_with('s') && self.k[0] != "mês";
            // "Sales grew 38% | of the 10 people I asked, 3 said yes"
            let of = !last.text.contains('%')
                && self.is(0, "de|dos|das|of")
                && (1..3).any(|i| self.next.get(i).is_some_and(|t| self.number(t)));
            unit || of || self.is(0, POWERS)
        };
        // "Caiu de 30 dias | para 2 dias"
        let from = |i: usize| {
            let before = &self.clause[i.saturating_sub(2)..i];
            before.iter().any(|t| lang.is(&t.key, lang.from))
        };
        let to = self.is(0, lang.to) && self.next.iter().skip(1).take(3).any(|t| self.number(t));
        let becomes = to && (0..self.clause.len()).any(|i| self.number(&self.clause[i]) && from(i));
        // "Entre 100 | e 200 metros"
        let other = self.is(0, lang.and) && self.next.get(1).is_some_and(|t| self.number(t));
        let between = |s: &[Tok]| lang.is(&s[0].key, "entre|between") && self.number(&s[1]);
        let between = other && self.clause.windows(2).any(between);
        amount || half || rate || counted || becomes || between
    }

    /// "A gente economizou | 12 mil reais", "o nosso time tem | 14 pessoas": that is all there is after it.
    fn is_how_many(&self) -> bool {
        let number = |t: &Tok| self.number(t);
        let of = |t: &&Tok| number(t) || self.lang.is(&t.key, self.lang.and);
        let first = &self.first[about(self.first.iter(), self.lang)..];
        let n = first.iter().take_while(of).count();
        // "14 reais por hora"
        let whole = |n: usize| n == first.len() || narrows(&keys_of(&first[n..]), self.lang);
        let all = amount(&first.iter().collect::<Vec<_>>(), self.lang).is_some_and(whole);
        let thing = n + 1 == first.len() && means(&first[n], self.lang);
        let whole = self.ends() && n > 0 && (all || thing);
        whole && !self.clause.iter().any(number) && self.misses_an_amount()
    }

    /// "Atracción, conversión | y fidelización", "você paga uma vez | e usa pra sempre"
    fn adds(&self) -> Option<Stop> {
        /// "And that's dangerous" is told of all of it.
        const ITS: &str = "thats|its|theres|heres|hes|shes|im|theyre|youre";
        let lang = self.lang;
        let and = |t: &Tok| lang.is(&t.key, lang.and) || lang.is(&t.key, lang.or);
        // "Ovos, leite e farinha | e o João gostou": that was all of them.
        if !and(&self.next[0]) || self.clause.iter().any(and) {
            return None;
        }
        let own = |t: &Tok| self.number(t) || lang.is(&t.key, IS) || lang.is(&t.key, ITS);
        let short = self.first.len() <= SHORT + 1 && self.ends() && !self.first.iter().any(own);
        // "E por fim você escolhe PDF" is another thing to do.
        let step = takes(NEXT, &self.k[1..]).is_some();
        // "Subimos el precio de 20 a 45 dólares | y nadie se quejó": the numbers are told by then.
        let told = self.clause.iter().any(|t| self.number(t));
        (short && !step).then_some(if told { Stop::Comma } else { Stop::None })
    }
    /// "São três passos: abre o aplicativo | escolhe uma foto | e envia pro cliente", "são três perfis |
    /// administrador, editor e leitor": one more of what was announced, when as many follow as were announced
    /// and it can be told which one is the last.
    fn is_a_part(&self) -> Option<Stop> {
        /// More words than this are not one part of anything.
        const MOST: usize = 9;
        /// Without an "e" before the last one they have to be shorter.
        const FEW: usize = 5;
        /// "E eu vou falar de cada uma" is of who speaks.
        const SPEAKS: &str =
            "eu|nós|vou|vamos|i|we|ill|im|ive|lets|let|yo|nosotros|voy|vamos|deixa|déjame / a gente / isso|\
             that|thats|this|eso|esto";
        let lang = self.lang;
        let and = |t: &Tok| lang.is(&t.key, lang.and) || lang.is(&t.key, lang.or);
        let (n, told) = self.announced()?;
        let mut v = clauses(self.ahead, lang);
        v.truncate(n);
        // "E por fim," has its own comma.
        let apart = v
            .first()
            .is_some_and(|c| c[..c.len() - 1].iter().any(|t| t.stop.is_some()));
        // The words that say what it is, without "e", "depois" and the like.
        let own = |c: &'_ [Tok]| {
            let k = keys_of(c);
            let i = usize::from(and(&c[0]));
            // "Next, choose the period", but not "next week".
            let next = c
                .get(i)
                .is_some_and(|t| lang.is(&t.key, "next|last") && t.stop == Stop::Comma);
            let n = takes(NEXT, &k[i..]).or(next.then_some(1));
            i + n.filter(|n| i + n < k.len()).unwrap_or(0)
        };
        let act = |c: &[Tok]| told_to_do(&keys_of(&c[own(c).min(c.len() - 1)..]), lang);
        // "Ovos, leite e farinha | e o João gostou": those were all of them. But "refoga o alho e a cebola"
        // is only one, and so is "o que pergunta o preço e some | e o que pergunta o preço e compra".
        let two = |c: &[Tok]| {
            let i = (1..c.len().max(2) - 1).rev().find(|i| and(&c[*i]));
            i.is_some_and(|i| c.len() == 3 || act(&c[..i]) == act(&c[i + 1..]))
        };
        let same = |a: &[Tok], b: &[Tok]| {
            let (a, b) = (&a[own(a)..], &b[own(b)..]);
            a.len() > 1 && b.len() > 1 && (0..2).all(|i| a[i].key == b[i].key)
        };
        let again = told.last().zip(v.first()).is_some_and(|(a, b)| same(a, b));
        let so_far = told.len() + told.iter().filter(|c| !again && two(c)).count();
        let left = n.checked_sub(so_far).filter(|left| *left > 0)?;
        let last = v.get(left - 1).filter(|c| c.len() <= MOST);
        let closes = last.is_some_and(|c| and(&c[0]) || own(c) > 0);
        let ends = |c: &[Tok]| c[c.len() - 1].stop.ends();
        let both = || {
            v.get(left.checked_sub(2)?)
                .filter(|c| two(c) && ends(c) && c.len() <= MOST)
        };
        let all = |left: usize| told.iter().chain(&v[..left]);
        let alike = || {
            let brief = |c: &&[Tok]| c.len() <= FEW;
            let name = |c: &&[Tok]| brief(c) && !act(c);
            last.is_some_and(|c| ends(c)) && (all(left).all(|c| brief(c) && act(c)) || all(left).all(name))
        };
        let left = match (closes, both().is_some()) {
            (true, _) => left,
            (_, true) => left - 1,
            _ if alike() => left,
            _ => return None,
        };
        let speaks = |c: &[Tok]| takes(SPEAKS, &keys_of(&c[own(c)..])).is_some();
        // "São três passos: abrir a caixa | a tampa é dura, e medir a peça"
        let is = |c: &[Tok]| {
            c.iter()
                .any(|t| lang.is(&t.key, IS) || lang.is(&t.key, "está|estão|tá|están"))
        };
        let passing = |c: &[Tok]| !act(c) && is(c) && told.iter().any(|c| act(c));
        let fits = v[..left]
            .iter()
            .all(|c| c.len() <= MOST && !speaks(c) && !passing(c));
        let whole =
            left == 1 && and(&self.next[0]) && !told.is_empty() && !self.clause.iter().any(and) && !apart;
        fits.then_some(if whole { Stop::None } else { Stop::Comma })
    }
    /// "São três passos: abrir a caixa | medir a peça | …", "três tipos de cliente | o que compra por preço |
    /// o que compra por confiança | …": the same, before it is known where they end.
    fn is_one_of_them(&self) -> bool {
        let (lang, a, b) = (self.lang, self.clause, self.first);
        let act = |c: &[Tok]| {
            let first = c.iter().find(|t| !lang.is(&t.key, lang.not));
            first.is_some_and(|t| acts(&t.key, lang))
        };
        let same = a.len() > 1 && b.len() > 1 && (0..2).all(|i| a[i].key == b[i].key);
        let two = b.len() <= SHORT && b.iter().any(|t| lang.is(&t.key, lang.and));
        let alike = act(a) && act(b) || same || a.len() <= 2 && (b.len() <= 2 || two);
        // There is one more after it, or it is two of them.
        alike && (self.announced()).is_some_and(|(n, told)| !told.is_empty() && told.len() + 1 < n)
    }
    /// How many things were announced, and what was told of them so far: "são dois passos: abre o site | e
    /// entra com a sua conta", "duas coisas | um microfone perto da boca | e um quarto sem eco".
    fn announced(&self) -> Option<(usize, Vec<&[Tok]>)> {
        const MOST: usize = 8;
        let lang = self.lang;
        let value = |t: &Tok| t.key.parse().ok().or_else(|| Some(lang.in_words(&[t])?.0));
        let units = [lang.time, lang.money, lang.times];
        let count = |c: &[Tok]| {
            let last = &c[c.len() - 1];
            let k = keys_of(c);
            let listed = |i: &usize| lang.is(k[*i], lang.listed);
            let of = |i: usize| {
                let noun = (i + 1..c.len().min(i + 4)).find(listed);
                last.colon || noun.is_some_and(|n| !scored(&k, i, k[n], lang))
            };
            // "São três perfis", and nothing more.
            let unit = units.iter().any(|u| lang.is(&last.key, u));
            let named = |i: usize| {
                let near = (i + 2..=i + 3).contains(&c.len()) && last.key.ends_with('s');
                near && !unit && !scored(&k, i, &last.key, lang)
            };
            let n = |i: usize| value(&c[i]).filter(|_| of(i) || named(i));
            (0..c.len())
                .rev()
                .find_map(n)
                .filter(|n| (2.0..=MOST as f64).contains(n) && n.fract() == 0.0)
        };
        let mut clauses = clauses(self.said, lang);
        let far = clauses.len().saturating_sub(MOST);
        if let Some((i, n)) = (far..clauses.len())
            .rev()
            .find_map(|i| Some((i, count(clauses[i])?)))
        {
            return Some((n as usize, clauses.split_off(i + 1)));
        }
        let half = self.before.last().is_some_and(|t| t.silent) && clauses.len() < MOST;
        let clause = self.before.iter().rev().skip(1).position(|t| t.stop.is_some());
        let clause = &self.before[clause.map_or(0, |n| self.before.len() - 1 - n)..];
        half.then(|| count(clause))
            .flatten()
            .map(|n| (n as usize, clauses))
    }
    /// "Primeiro abre o app | depois escolhe a foto": one thing after the other.
    fn comes_then(&self) -> bool {
        let lang = self.lang;
        let and = usize::from(self.is(0, lang.and));
        let then = takes(NEXT, &self.k[and..]).is_some_and(|n| and + n < self.k.len());
        let first = |c: &[Tok]| {
            let k = keys_of(c);
            let lead = k.iter().take_while(|k| lang.is(k, lang.leads)).count();
            takes(lang.first, &k[lead..]).is_some_and(|n| lead + n < k.len())
        };
        then && self.said.split_inclusive(|t| t.stop.is_some()).any(first)
    }

    /// Where, when, what for, than what: "o frete é grátis | na primeira compra".
    fn tells_more(&self) -> bool {
        const WHOM: &str =
            "só? pra|para quem / só? pros|pras que / só? para os|as que / solo|sólo? para quien|quienes / \
             solo|sólo? para los|las que / only? for people|those|anyone|everyone|everybody|whoever";
        const THEN: &str = "quero|queria|vou|deixa|deixe|quiero|voy|deja|dejen|let|lets";
        let lang = self.lang;
        let last = &self.clause[self.clause.len() - 1];
        let where_ = self.short() && self.says_where(self.first);
        let k = keys_of(self.first);
        // "Mas só na primeira compra" comes after a comma.
        let but = lang.is(k[0], "mas|but|pero");
        let place = where_ || self.ends() && !but && !with(&k, lang) && narrows(&k, lang);
        // "O desconto é de 50% | pra quem já é aluno"
        let whom = self.ends() && self.begins(WHOM);
        // "Demorei dez anos | pra entender que menos é mais"
        let verb = |t: &Tok| {
            if lang.code == "en" {
                !lang.is(&t.key, "be")
            } else {
                acts(&t.key, lang)
            }
        };
        let closes = || {
            let k = &self.k[2..];
            let who = takes(lang.subjects, k).is_some() || k.first().is_some_and(|k| lang.is(k, THEN));
            self.is(1, CLOSES) && (who || told_to_do(k, lang))
        };
        let why = self.ends() && self.is(0, "pra|para|to") && self.next.get(1).is_some_and(verb);
        let why = why && !closes();
        // "Aprende mais errando | do que assistindo aula"
        let as_much = self.is(0, "as") && self.clause.iter().any(|t| lang.is(&t.key, "same|as"));
        let than = (self.begins(THAN) || as_much) && !self.next.iter().any(|t| t.stop == Stop::Question);
        // "De carro são 2 horas | de avião 40 minutos"
        let numbers = |c: &[Tok]| c.iter().any(|t| self.number(t));
        let other = numbers(self.clause) && numbers(self.first);
        let place = place && !(other && self.is_how_much_there());
        place || whom || why || than || self.is_given() || !other && tells_more(last, self.next, lang)
    }
    /// Whether what comes next is how much it is somewhere else: "a gasolina custa 5,90 | no centro 6,20", "a
    /// 30 quadros | em 60 só em full hd". But not "nos primeiros 30 dias", "em 12 vezes", "na versão 2" nor
    /// "em média 75 reais por mês".
    fn is_how_much_there(&self) -> bool {
        const FIRST: &str =
            "primeiros|primeiras|últimos|últimas|próximos|próximas|outros|outras|first|last|next|other|past|\
             early|late|primeros|primeras|próximos|otros|otras|mais|menos|más|more|less|fewer|over|under|até|\
             hasta|média|total|average|exactly|promedio";
        /// "Em compras acima de R$ 1.000", "on carts worth 100 dollars", but not "no centro acima de R$ 2.000".
        const BOUGHT: &str =
            "compras|compra|pedidos|pedido|carrinhos|carrinho|valores|valor|vendas|notas|contas|faturas|\
             planos|contratos|contrato|projetos|depósitos|transferências|investimentos|assinaturas|serviços|\
             produtos|orders|order|purchases|purchase|carts|cart|bills|bill|invoices|sales|plans|totals|\
             baskets|contracts|projects|deposits|transfers|investments|subscriptions|services|products|items|\
             carritos|carrito|facturas|ventas|planes|proyectos|transferencias|inversiones|suscripciones|\
             servicios|productos";
        const LIMIT: &str =
            "acima|abaixo|partir|above|below|beyond|exceeding|totaling|worth|valor|minimum|maximum|mínimo|\
             máximo";
        /// Right after the first word these say when: "em exatos 3 meses", but not "at the door literally 40
        /// dollars" nor "in full 200 dollars".
        const RIGHT: &str =
            "apenas|escasos|escasas|exatos|exatas|exatamente|exactos|exactas|exactamente|míseros|míseras|\
             incríveis|increíbles|longos|largos|barely|literally|precisely|merely|record|single|following|\
             short|long|whole|full|poucos|poucas|pocos|pocas|few|several|uns|umas|unos|unas";
        const A: &str = "a|an|just|only|um|uma|uns|umas|un|una|unos|unas|só|solo|sólo";
        const ONLY: &str = "só|somente|apenas|only|solo|sólo";
        let lang = self.lang;
        let i = self.first.iter().position(|t| self.number(t));
        let Some(i) = i.filter(|_| self.begins(PLACES) && !self.begins(lang.limits)) else {
            return false;
        };
        let (much, before) = (&self.first[i], &self.first[i.saturating_sub(1)]);
        let weak = |t: &Tok| lang.is_weak(&t.key);
        let other = [FIRST, lang.numbered, lang.about]
            .iter()
            .any(|l| lang.is(&before.key, l));
        let bought = self.first[1..i.max(1)].iter().find(|t| !weak(t));
        let bought = bought.is_some_and(|t| lang.is(&t.key, BOUGHT));
        let limit = bought && self.first[..i].iter().any(|t| lang.is(&t.key, LIMIT));
        let money = much.text.contains(['$', '€', '£'])
            || self.first.get(i + 1).is_some_and(|t| lang.is(&t.key, lang.money));
        let when = i > 1 && !money && lang.is(&before.key, RIGHT);
        let when = when && self.first[1..i - 1].iter().all(|t| lang.is(&t.key, A));
        let place = i > 1 && !weak(before) && !other && !limit && !when;
        let of = self.first.get(i + 1).filter(|_| much.stop.is_none());
        let exact = much
            .text
            .trim_end_matches(['.', ','])
            .contains(['.', ',', '%', '$', '€']);
        // "Em 60 só em full hd", "em 2023 só 20 mil reais", but "em 2023 só com indicação" is when.
        let year = much.text.len() == 4 && ["19", "20"].iter().any(|c| much.text.starts_with(c));
        let again = || self.first.iter().skip(3).take(2).any(|t| self.number(t));
        let only = i == 1 && self.is(2, ONLY) && (!year || again());
        place && (exact || of.is_some_and(|t| !weak(t))) || only
    }
    /// "O curso custa 90 reais | se você pagar à vista". But "se você tiver dúvida, me escreve" says all of
    /// it, and "se prepara" is no condition.
    fn is_given(&self) -> bool {
        const ONE: &str =
            "você|vocês|cê|eu|ele|ela|eles|elas|a|o|os|as|um|uma|não|for|tiver|quiser|der|houver|fizer|puder|\
             só|alguém|ninguém|isso|esse|essa|meu|minha|seu|sua|já|nada|tudo";
        const ELSE: &str = "senão|se|mas|e|ou|otherwise|or|but|and|if|si|sino|pero|y|o";
        let lang = self.lang;
        let own = lang.code != "pt"
            || !self.is(0, "se")
            || self.k.get(1).is_some_and(|k| lang.is(k, ONE) || k.ends_with('r'));
        // "A diária é 300 reais | se ficar mais de uma semana | eles fazem por 220": of which one is it?
        let open = |t: &Tok| t.stop == Stop::Comma || t.silent;
        let rest = self.ahead.get(self.first.len());
        let whole = self.first.last().is_some_and(open) && rest.is_some_and(|t| !lang.is(&t.key, ELSE));
        self.begins(lang.given) && own && !whole
    }
    fn says_where(&self, c: &[Tok]) -> bool {
        says_where(&keys_of(c), self.lang)
    }

    /// "O segredo do sucesso | é acordar cedo", "nunca misturar | estas três coisas"
    fn says_what(&self) -> bool {
        const NAMED: &str = "é|são|foi|era|está|tá|is|are|was|were|es|son|fue|for|to|para|pra|pro";
        const WAS: &str = "é|são|foi|foram|era|eram|es|son|fue|fueron";
        const THE: &str = "o|a|os|as|el|la|los|las";
        const THESE: &str = "estas|estes|essas|esses|aquelas|aqueles|these|those|estos|esas|esos";
        /// In English nobody leaves out who it is, and a sentence begins with none of these.
        const DOES: &str = "is|are|was|were|isnt|arent|wasnt|has|gets|makes|means|beats|matters|comes|takes";
        const MATTERS: &str = "é|são|vale|importa|vence|ganha|traz|gera|muda|es|son|gana|cambia";
        /// "Gente | é muito fácil"
        const CALLED: &str = "gente|pessoal|galera|moçada|turma|pronto|enfim|olha|chicos|chicas|amigos|listo";
        let (lang, said) = (self.lang, self.said);
        let all: Vec<&str> = keys_of(said).into_iter().chain(self.k.iter().copied()).collect();
        let opens =
            |i: &usize| *i == 0 || said[i - 1].stop.is_some() || lang.is(&said[i - 1].key, lang.leads);
        let spans = |i: usize| {
            let labels = lang.cues.iter().filter(|c| c.takes == Takes::Rest);
            let mut n = labels.filter_map(|c| takes(c.said, &all[i..]));
            n.any(|n| i + n > said.len())
        };
        let named = self.is(0, NAMED) && (0..said.len()).filter(opens).any(spans);
        let name = |t: &Tok| means(t, lang) && !lang.is(&t.key, CALLED) && !self.does(&t.key);
        let bare = match lang.code {
            "en" => self.is(0, DOES),
            _ => self.is(0, MATTERS) && said.len() <= 2 && said.iter().any(name),
        };
        // "O salário médio de um programador júnior | é de 4 mil reais"
        let mut value = self.next.iter().skip(2).take(4);
        let much = self.is(0, WAS) && self.is(1, "de") && value.any(|t| self.number(t));
        let first = said.iter().find(|t| !lang.is(&t.key, lang.leads));
        let of =
            much && first.is_some_and(|t| lang.is(&t.key, THE)) && !said.iter().any(|t| lang.is(&t.key, WAS));
        let last = &said[said.len() - 1];
        let to = |t: &Tok| lang.is(&t.key, "to|never|always");
        let does = acts(&last.key, lang) || lang.code == "en" && said.iter().rev().skip(1).take(2).any(to);
        // "O que eu mais gosto | é o preço baixo"
        let k = keys_of(self.clause);
        let lead = k.iter().take_while(|k| lang.is(k, lang.leads)).count();
        let what = takes("o que / lo que / what", &k[lead..]).is_some() && !k.iter().any(|k| lang.is(k, WAS));
        let what = what && self.is(0, WAS);
        named || bare || of || what || does && self.is(0, THESE) && self.short()
    }

    /// "O preço do curso | é 90 reais", "as vendas da loja | cresceram 38%", "the gym on Main Street | costs
    /// 90 dollars": only the name was said, or the verb goes with it.
    fn does_it(&self, said: &[Tok]) -> bool {
        const THE: &str = "o|a|os|as|el|la|los|las|meu|minha|nosso|nossa|mi|nuestro|nuestra";
        const DOES: &str = "era|tem|têm|fue|fueron|tiene|tienen";
        const HAS: &str = "cost|costs|saves|saved|lasts|lasted|pays|paid|earns|earned|sells|sold|has|had";
        const BY: &str = "by|from|to|up|down|about|around|almost|nearly|only|just|over";
        const WHO: &str = "i|you|we|they|he|she|it|its|im|youre|there|theres";
        let lang = self.lang;
        let verbs = [lang.changes, lang.rises, lang.falls];
        let verb = verbs.iter().any(|l| self.is(0, l));
        if lang.code == "en" {
            let mut value = self.next[1..].iter().skip_while(|t| lang.is(&t.key, BY));
            // "I love this place | costs 90 dollars"
            let told = said.iter().any(|t| lang.is(&t.key, WHO));
            return !told && (verb || self.is(0, HAS)) && value.next().is_some_and(|t| self.number(t));
        }
        let the = |i: usize| said.get(i).is_some_and(|t| lang.is(&t.key, THE));
        // "La vi" is not a name.
        let did = |t: &Tok| lang.code == "es" && ["é", "í", "ó"].iter().any(|e| t.key.ends_with(e));
        let mut i = said.iter().take_while(|t| lang.is(&t.key, lang.leads)).count();
        let mut names = the(i);
        while names {
            i += usize::from(the(i));
            // "O primeiro mês | é por nossa conta"
            let nth = |t: &Tok| lang.ordinals.iter().any(|o| lang.is(&t.key, o)) || t.key == "último";
            i += usize::from(i + 1 < said.len() && nth(&said[i]));
            names = said.get(i).is_some_and(|t| means(t, lang) && !did(t));
            i += 1;
            if i >= said.len() || !lang.is(&said[i].key, "de|do|da|dos|das|del") || said[i - 1].stop.is_some()
            {
                break;
            }
            i += 1;
        }
        names && i == said.len() && (verb || self.is(0, DOES) || self.does(self.k[0]))
    }
    /// Whether what was said waits for the rest: "se você pagar à vista | custa 90 reais", "de cada 10
    /// clientes | 3 voltam", "pra passar na prova | você precisa de 21".
    fn waited(&self) -> bool {
        const IF: &str =
            "mesmo|até|só|even|only|aun|incluso? se|quando|enquanto|caso|si|cuando|mientras|if|when|while|\
             unless|whenever / mesmo|ainda|sempre que / siempre|aun que / aunque|although|though|embora / \
             pra|para|por|a cada / for every|each / every time / toda vez que";
        const DAY: &str = "todo|toda|cada dia|noite|manhã|semana|mês|ano|vez|hora|venda|compra|cliente|día|\
                           noche|mes|año|venta / todos|todas os|as|los|las dias|noites|días|noches / every|\
                           each day|night|morning|week|month|year|time|sale";
        const WHO: &str =
            "ninguém|nada|tudo|todo|ele|ela|nobody|everyone|everybody|nothing|it|they|he|she|nadie|él|ella";
        let lang = self.lang;
        let waits = |c: &[Tok]| {
            let k = keys_of(c);
            let skipped = |k: &&&str| lang.is(k, lang.leads) || lang.is(k, lang.fillers);
            let lead = k.iter().take_while(skipped).count();
            let begins = |list: &str| [0, lead].iter().any(|i| takes(list, &k[*i..]).is_some());
            // "De 10 mil reais por mês | a gente foi pra 80 mil"
            let from = lang.is(k[0], lang.from) && c.get(1).is_some_and(|t| self.number(t));
            begins(IF) || begins(lang.out_of) || from
        };
        let clauses: Vec<&[Tok]> = self.said.split_inclusive(|t| t.stop.is_some()).collect();
        // It is all that was said, and not the rest of what was said before.
        let alone = clauses.len() == 1 && !self.before.last().is_some_and(|t| t.silent);
        // "No posto da esquina | no centro tá 6,20" are two places.
        let k = keys_of(self.clause);
        let place = self.clause.len() <= SHORT && self.says_where(self.clause) || narrows(&k, lang);
        let place = place && !self.begins(PLACES);
        let goal =
            |c: &[Tok]| lang.is(&c[0].key, "pra|para|to") && c.get(1).is_some_and(|t| acts(&t.key, lang));
        let goal = goal(self.clause) || lang.is(&self.clause[0].key, "to");
        // "The truth is that with debt | you don't sleep well", "o problema é que o cliente liga | você não
        // atende"
        let that = (1..self.clause.len().max(2) - 1)
            .rev()
            .find(|i| lang.is(&self.clause[*i].key, "que|that") && lang.is(&self.clause[i - 1].key, IS));
        let after = that.is_some_and(|i| {
            let c = &self.clause[i + 1..];
            let whole = || takes(DAY, &keys_of(c)) == Some(c.len());
            let who = || takes(lang.subjects, &self.k).is_some() || self.is(0, WHO);
            waits(c) || c.len() <= SHORT + 2 && self.says_where(c) || whole() || c.len() <= SHORT && who()
        });
        waits(self.clause) || after || alone && (place || goal)
    }
    /// What is said of the same thing, and changes what it says: "a garantia é de 10 anos | mas só no motor",
    /// "levava 4 horas | e agora leva 20 minutos".
    fn turns(&self) -> bool {
        const BUT: &str = "mas|porém|but|pero|sino|which";
        let lang = self.lang;
        let limited = self.begins(lang.limited) || self.begins(lang.unless) || self.is(0, BUT);
        let other = self.is(0, lang.and) || self.is(0, lang.now);
        let numbers = |s: &[Tok]| s.iter().any(|t| self.number(t));
        limited || other && numbers(self.said) && numbers(self.next)
    }
}

/// The clauses of the words `w`. "E por fim, confere os números" is only one.
fn clauses<'a>(w: &'a [Tok], lang: &Lang) -> Vec<&'a [Tok]> {
    let mut v = vec![];
    let (mut from, mut to) = (0, 0);
    for c in w.split_inclusive(|t| t.stop.is_some()) {
        to += c.len();
        let k = keys_of(c);
        let k = &k[usize::from(lang.is(k[0], lang.and))..];
        let begins = !k.is_empty() && (takes(NEXT, k) == Some(k.len()) || matches!(k, ["last" | "next"]));
        if !begins || to == w.len() {
            v.push(&w[from..to]);
            from = to;
        }
    }
    v
}
/// Whether what was `said` before a silence says that what the words `next` begin with is not so: "a gente
/// nunca cobrou | 50 reais por isso", "I don't think | you need 10 thousand dollars". But "não tem segredo |
/// o curso custa 90 reais" tells two things.
pub fn denies(said: &[Tok], next: &[Tok], lang: &Lang) -> bool {
    /// Who hears one of these waits for what it is, and in English nothing joins them.
    const SAYS: &str =
        "say|saying|said|think|thinking|thought|believe|believed|mean|meant|claim|claimed|true|sure|guess|\
         promise|promised|told|recommend|suggest";
    let end = next.iter().position(|t| t.stop.is_some());
    let end = end.map_or(next.len(), |i| i + 1);
    let from = said.iter().rev().skip(1).position(|t| t.stop.is_some());
    let last = &said[from.map_or(0, |n| said.len() - 1 - n)..];
    if !last.iter().any(|t| lang.is(&t.key, lang.turns)) {
        return false;
    }
    let before = &next[..(next[..end].iter().position(|t| number(t, lang))).unwrap_or(end)];
    let verbs = [
        IS,
        lang.costs,
        lang.changes,
        lang.rises,
        lang.falls,
        lang.becomes,
        "tem|têm|has|have|tiene",
    ];
    let does =
        |t: &Tok| (verbs.iter().any(|l| lang.is(&t.key, l)) || does(&t.key, lang)) && !acts(&t.key, lang);
    let own = before.iter().any(does) || takes(lang.subjects, &keys_of(before)).is_some();
    !own || lang.code == "en" && last.last().is_some_and(|t| lang.is(&t.key, SAYS))
}

/// Whether the words `k` only name so many of something: "um desconto de 50%", "a 40 minute video", "80% das
/// invasões". `Some(true)` when nobody says so much and stops there: "8 em cada 10 clientes", "um desconto de
/// 50%", but not "50% de desconto".
pub fn just_names(k: &[&str], lang: &Lang) -> Option<bool> {
    const THE: &str =
        "o|a|os|as|um|uma|meu|minha|meus|minhas|nosso|nossa|nossos|nossas|esse|essa|este|esta|the|an|my|our|\
         this|that|these|those|el|la|los|las|un|una|mi|mis|nuestro|nuestra|nuestros|nuestras|ese|esa";
    const THEIRS: &str = "seu|sua|seus|suas|your|their|his|her|its|tu|tus|su|sus";
    const OF: &str = "de|do|da|dos|das|del|of|com|con|with";
    const PART: &str =
        "do|da|dos|das|del|of / de|del la|los|las|mi|mis|tu|tus|su|sus|nuestros|nuestras|todo|toda";
    const WHOLE: &str = "inteiro|inteira|todo|toda|entero|entera";
    const ALMOST: &str = "só|somente|apenas|quase|only|just|almost|nearly|solo|sólo|casi|como";
    const CENT: &str = "por|per cento|ciento|cent / percent";
    const WHICH: &str = "que|that|who|which";
    let is = |i: usize, list: &str| k.get(i).is_some_and(|k| lang.is(k, list));
    let number = |i: usize| k.get(i).is_some_and(|k| amounts(k, lang));
    let skip = |mut i: usize, is: &dyn Fn(usize) -> bool| {
        while i < k.len() && is(i) {
            i += 1;
        }
        i
    };
    let the = |i: usize| (is(i, THE) || is(i, THEIRS)) && !number(i);
    let of = |i: usize| is(i, OF);
    let after = |i: usize, list: &str| takes(list, k.get(i..)?).map(|n| i + n);
    // "Um em cada quatro"
    let first = skip(0, &|i| {
        [lang.leads, lang.fillers, lang.about, ALMOST]
            .iter()
            .any(|l| is(i, l))
    });
    let one = is(first, lang.one) && after(first + 1, lang.out_of).is_some_and(number);
    let name = if one { first } else { skip(first, &the) };
    let named = !one && name < k.len() && !number(name) && of(name + 1);
    let from = if named { skip(name + 2, &the) } else { name };
    let mut unit = if one { from + 1 } else { skip(from, &number) };
    if unit == from {
        return None;
    }
    // "70 por cento das pessoas", "8 em cada 10 clientes"
    unit = after(unit, CENT).unwrap_or(unit);
    let out = after(unit, lang.out_of).filter(|i| number(*i));
    unit = out.map_or(unit, |i| skip(i, &number));
    // What it is of: "40 minutos", "2 terços do planeta", "80% das invasões", "2 das 5 lojas".
    let mut end = unit + usize::from(!of(unit));
    let share = of(end);
    let part = out.is_some() || share && after(end, PART).is_some();
    if share {
        end = skip(skip(end + 1, &the), &number) + 1;
    }
    // "El 40% de la comida que compramos"
    if part && is(end, WHICH) && k.len() - end <= 5 {
        end = k.len();
    }
    // And how that is: "um curso de 40 aulas gravadas", "a 40 minute video". But in "90% das pessoas
    // desistem" and "the 40 students quit" it was all told.
    let plural = |i: usize| k.get(i).is_some_and(|k| k.ends_with('s'));
    let how = match lang.code {
        "en" => !share && !plural(end - 1),
        _ => plural(end - 1) && plural(end) || is(end, WHOLE),
    };
    let all = end >= k.len() || end + 1 == k.len() && how;
    let says = name > first || from > name || end > unit + 1 || out.is_some();
    (all && says).then_some(name > first || part)
}

/// Whether nobody else can say the word `k`: "é", "costs", "vendi", but not "o vendedor" nor "o pagamento".
pub fn does(k: &str, lang: &Lang) -> bool {
    const VALUE: &str = "vale|valem|valen|valeu|costó|costaron|saves|saved|brings|brought";
    const NAMES: [&str; 14] = [
        "or", "ora", "ores", "oras", "inha", "inho", "inhas", "inhos", "mento", "mentos", "ança", "ción",
        "ment", "ments",
    ];
    let begins = |list: &str| list.split('|').any(|v| k.starts_with(v));
    let verbs = [IS, VALUE, lang.costs, lang.changes, lang.becomes];
    let named = NAMES.iter().any(|e| k.ends_with(e));
    verbs.iter().any(|l| lang.is(k, l)) || !named && (begins(lang.pays) || begins(lang.earns))
}
/// How many of these words say that a number is not exact: "uns 200", "un 20 por ciento".
fn about<'a>(w: impl Iterator<Item = &'a Tok>, lang: &Lang) -> usize {
    w.take_while(|t| lang.is(&t.key, lang.about) || t.key == "un")
        .count()
}
const POWERS: &str =
    "mil|milhão|milhões|bilhão|bilhões|thousand|million|billion|millón|millones|billón|billones";
fn number(t: &Tok, lang: &Lang) -> bool {
    t.is_number() || amounts(&t.key, lang)
}
fn amounts(k: &str, lang: &Lang) -> bool {
    k.contains(|c: char| c.is_ascii_digit()) || lang.counts(k) || lang.is(k, POWERS)
}
fn keys_of(s: &[Tok]) -> Vec<&str> {
    s.iter().map(|t| t.key.as_str()).collect()
}

/// How many of the words `w` are the money or the share they begin with: "R$ 90", "12 mil reais", "cento e
/// vinte euros".
fn amount(w: &[&Tok], lang: &Lang) -> Option<usize> {
    let about = about(w.iter().copied(), lang);
    if about > 0 {
        return amount(&w[about..], lang).map(|n| about + n);
    }
    let is = |i: usize, list: &str| w.get(i).is_some_and(|t| lang.is(&t.key, list));
    let words = |i: usize| lang.in_words(&w[i.min(w.len())..]).map_or(0, |(_, n)| n);
    let first = w.first()?;
    if first.text.contains(['$', '€', '£', '%']) {
        return if first.is_number() {
            Some(1)
        } else {
            w.get(1).filter(|t| t.is_number()).map(|_| 2)
        };
    }
    let mut n = if first.is_number() { 1 } else { words(0) };
    let powers = (n..w.len()).take_while(|i| is(*i, POWERS)).count();
    n += powers;
    if powers > 0 {
        // "Mil e duzentos reais", "2 milhões de reais"
        n += match is(n, lang.and) {
            true if words(n + 1) > 0 => 1 + words(n + 1),
            _ => usize::from(is(n, "de")),
        };
    }
    let unit = if is(n, "percent") || is(n, lang.money) {
        1
    } else if is(n, "por|per") && is(n + 1, "cento|ciento|cent") {
        2
    } else {
        return None;
    };
    (n > 0 && w[..n].iter().all(|t| t.stop.is_none())).then_some(n + unit)
}

/// Whether the words `next` tell more of the one before them: "eu não estou dizendo | que custa 90 reais", "o
/// preço | da casa".
fn tells_more(last: &Tok, next: &[Tok], lang: &Lang) -> bool {
    /// "De vez em quando", "of course": another sentence begins.
    const APART: &str =
        "manhã|tarde|noite|madrugada|repente|vez|novo|fato|verdade|graça|nada|qualquer|acordo|que|onde|quem|\
         cada|longe|cara|preferência|lá|cá|aí|certa|alguma|todos|todas|todo|toda|próxima|outra|última|mesma|\
         mesmo|contrário|lado|jeito|resto|course|hecho|pronto|verdad|nuevo|acuerdo|lo|ahí|aquí|día|otro";
    /// "Que maravilha"
    const CRIED: &str =
        "coisa|bom|boa|legal|maravilha|nada|pena|loucura|absurdo|delícia|lindo|linda|louco|louca|incrível|\
         massa|show|horror|triste|vergonha|chato|droga|bem|mal|bueno|buena|bien|maravilla|locura|va|rico|\
         rica|lástima|pasada|guay|mentira|piada|brincadeira|golpe|broma|estafa";
    /// "That you need", but not "that takes time".
    const WHO: &str =
        "i|you|he|she|it|we|they|the|a|an|my|your|his|her|our|their|people|everyone|everybody|nobody|theres|\
         youre|were|its|all|every|most|some|no|if|when";
    let is = |i: usize, list: &str| next.get(i).is_some_and(|t| lang.is(&t.key, list));
    let (that, of) = match lang.code {
        "en" => (is(0, "that") && is(1, WHO) || is(0, "who|whose"), is(0, "of")),
        _ => (is(0, "que") && !is(1, CRIED), is(0, "de|do|da|dos|das|del")),
    };
    // "De 10 pessoas, 3 voltam", "of the 10 people I asked, 3 said yes", but "caiu | de 30 dias para 2"
    const THE: &str = "o|a|os|as|meus|minhas|nossos|nossas|esses|essas|the|my|our|these|those|los|las|mis|\
                       nuestros|nuestras|esos|esas";
    let mut value = next
        .iter()
        .skip(1)
        .skip_while(|t| lang.is(&t.key, THE) && !t.is_number());
    let number = value.next().is_some_and(|t| t.is_number() || lang.counts(&t.key));
    let falls = [lang.changes, lang.rises, lang.falls]
        .iter()
        .any(|l| lang.is(&last.key, l));
    // "Esquece essa história | de que você precisa de 10 mil reais", but "de que adianta?"
    let what = is(1, "que") && !next.iter().any(|t| t.stop == Stop::Question);
    that || of && (what || !is(1, APART)) && (!number || falls)
}
