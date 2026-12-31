//! What the finder of the main points knows of each language. Words are compared as `Spoken::key` writes
//! them: lower case, letters and digits only ("lembre-se" is "lembrese").
//!
//! In an expression `a|b` is one word or the other, a `?` at the end marks what may be missing, and `..`
//! stands for up to eight words. `#` is any number.

use super::words::Tok;

pub struct Cue {
    /// Expressions between " / ".
    pub said: &'static str,
    /// The small line over the text. Empty: what was said is enough.
    pub kicker: &'static str,
    pub icon: &'static str,
    pub score: f32,
    pub takes: Takes,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Takes {
    /// What comes after the expression.
    Rest,
    /// What comes after the comma that follows it: "se for guardar uma coisa só de hoje, …"
    Next,
    /// The expression too.
    All,
    /// A name: a few words after it.
    Name,
}
use Takes::{All, Name, Next, Rest};
const fn cue(score: f32, kicker: &'static str, icon: &'static str, takes: Takes, said: &'static str) -> Cue {
    Cue {
        said,
        kicker,
        icon,
        score,
        takes,
    }
}

pub struct Lang {
    pub code: &'static str,
    pub decimal_comma: bool,
    /// Said without meaning anything, wherever it is.
    pub fillers: &'static str,
    /// The same when commas set them apart, alone or together.
    pub apart: &'static str,
    /// How a sentence goes on from the one before: a text does not begin with them.
    pub leads: &'static str,
    /// Articles, prepositions, pronouns, auxiliaries, adverbs: no text ends with them, and nothing is counted
    /// in them.
    pub weak: &'static str,
    /// Where a long sentence can be cut: before one of these.
    pub joints: &'static str,
    pub cues: &'static [Cue],
    /// Whoever says one of these is not making a point, or not of this video.
    pub doubts: &'static [(f32, &'static str)],
    /// Said with force and without anything to be read in it: "que coisa linda!"
    pub cries: &'static str,
    /// What comes next is said in few words.
    pub summary: &'static str,
    /// "não é", and the verb with which what it really is comes after that, one line for each verb.
    pub contrasts: &'static [(&'static str, &'static str)],
    /// These turn around what is said beside them, so they are never left out of what is shown.
    pub turns: &'static str,
    /// The same before a list: "corte três alimentos".
    pub drops: &'static str,
    /// Said alone after something, it takes it back: "certo? Errado", "…, só que não".
    pub denies: &'static str,
    /// Between two numbers, the second one takes the place of the first: "50 reais, quer dizer, 60".
    pub corrects: &'static str,
    /// Without what comes next, what came before is not true: "…, a não ser que".
    pub unless: &'static str,
    /// The same when nothing sets it apart: "é de graça se você indicar 3 amigos".
    pub given: &'static str,
    /// How a clause begins that takes a part of the one before it back: "…, mas só no motor", "…, isso sem o
    /// frete".
    pub limited: &'static str,
    /// How one begins after which nobody believes what came before: "…, dizem eles", "…, é golpe".
    pub refutes: &'static str,
    /// What comes after one of these is not so: "vamos supor, né, que…"
    pub supposes: &'static str,
    /// What comes after one of these is not told as true: "é mito que 90%…", "muita gente acha que".
    pub lies: &'static str,
    /// The same right before what is told: "minha sogra falou que". And how a clause begins that says who
    /// thinks so: "segundo esse guru, …", "pra ele, …"
    pub tells: &'static str,
    pub others: &'static str,
    /// What nobody shows as what something really is: "não é barato, é verdade, mas…"
    pub granted: &'static str,
    /// "Não", and what may be between it and the verb: "não me custa".
    pub not: &'static str,
    pub me: &'static str,
    /// "Não tô dizendo que", "não acho": nothing is denied there.
    pub says: &'static str,
    /// Verbs of a contrast that tell of the past.
    pub past: &'static str,
    /// Who the second half of a contrast may be about, besides the same words as the first.
    pub he: &'static str,
    /// Only points at something: "essa", "isso aqui".
    pub this: &'static str,
    /// A text that begins with one of these leaves who reads it asking which one.
    pub which: &'static str,
    /// A sentence that begins with one of these only says where.
    pub inside: &'static str,
    /// "Guarda isso": what is to be kept comes after that.
    pub keep: &'static str,
    /// Before the name of somebody who is called: "ô Rodrigo, …"
    pub hails: &'static str,
    /// With these somebody shows what is on the screen.
    pub looks: &'static str,
    /// What comes in numbers and is then told one by one.
    pub listed: &'static str,
    /// Announces the parts of something in their order.
    pub order: &'static str,
    /// Before the number of things that were already told: "as duas coisas".
    pub known: &'static str,
    /// Three of these in a row are the parts of one question: "o que é, quando é e onde é".
    pub asks: &'static str,
    pub ordinals: &'static [&'static str],
    /// How the steps of something begin, when they are said in one breath, and how each one goes on.
    pub first: &'static str,
    pub next: &'static str,
    /// Who does it, which is not said in a list of steps.
    pub subjects: &'static str,
    /// What each step may be called: "segundo passo", "a segunda coisa".
    pub step: &'static str,
    pub and: &'static str,
    pub or: &'static str,
    /// From one value to another: the words between them, and the verbs without which "de 1 a 10" is only a
    /// range.
    pub from: &'static str,
    pub to: &'static str,
    pub changes: &'static str,
    /// Which of them say where to.
    pub rises: &'static str,
    pub falls: &'static str,
    pub becomes: &'static str,
    /// Before a change that nobody saw: "ia cair de 100 pra 50".
    pub would: &'static str,
    /// Before a value of the past, and before the one of today.
    pub then: &'static str,
    /// How the verbs of the past end.
    pub was: &'static [&'static str],
    pub now: &'static str,
    /// Before the time that something takes, when that is not the point: "em 1 ano isso dá mais de 500
    /// horas".
    pub within: &'static str,
    /// Between two values that are held against each other: "120 por mês contra 250 por venda".
    pub against: &'static str,
    /// Nobody counted: "uns 30".
    pub about: &'static str,
    /// Right before a number that must not be left: "no máximo 3".
    pub limits: &'static str,
    /// Right before a number, and part of what it says: "menos de 1%", "nem 10%".
    pub bounds: &'static str,
    /// Right after a number, the same: "30% a menos".
    pub more: &'static str,
    /// Beside the second of two numbers, it is not what the first one became: "agora entraram mais 20",
    /// "queria 50".
    pub added: &'static str,
    pub wanted: &'static str,
    /// Spending is not compared with earning: "paguei 100 no curso e hoje ganho 50". Beginnings of words.
    pub pays: &'static str,
    pub earns: &'static str,
    /// Nor owing or losing with having. Whole words.
    pub owes: &'static str,
    /// Around a range: "entre 7 e 9 horas", "de 100 a 120".
    pub between: &'static str,
    pub through: &'static str,
    /// "De cada" 10, and "4 em cada" 10.
    pub out_of: &'static str,
    /// Makes a number worth telling.
    pub worth: &'static str,
    pub money: &'static str,
    /// The number after one of these verbs is a price in `currency`, when that is known from the language
    /// alone.
    pub costs: &'static str,
    pub currency: &'static str,
    pub cents: &'static str,
    pub times: &'static str,
    pub time: &'static str,
    pub months: &'static str,
    /// The number after one of these is a name: "versão 2", "às 7".
    pub numbered: &'static str,
    units: &'static [(&'static str, u16)],
    /// One, which is also an article: it only counts in "um milhão" and "vinte e um".
    pub one: &'static str,
    pub zero: &'static str,
    /// Before the decimals: "dois vírgula cinco".
    pub point: &'static str,
    /// "Dois milhões e meio".
    pub half: &'static str,
    /// After an "e", nobody counted the rest: "vinte e poucos".
    pub some: &'static str,
    /// Below zero when it is right before a number.
    pub minus: &'static str,
}

pub fn of(lang: &str) -> Option<&'static Lang> {
    let code = lang.split(['-', '_']).next().unwrap_or("").to_lowercase();
    [&PT, &EN, &ES].into_iter().find(|l| l.code == code)
}

/// How many of `keys` an expression takes, from the first on: the most it can.
pub fn takes(expression: &str, keys: &[&str]) -> Option<usize> {
    let mut best = None;
    for one in expression.split(" / ") {
        let n = follow(one, keys);
        best = best.max(n);
    }
    best
}
fn follow(expression: &str, keys: &[&str]) -> Option<usize> {
    let (word, rest) = match expression.split_once(' ') {
        Some((w, r)) => (w, Some(r)),
        None => (expression, None),
    };
    let after = |n: usize| match rest {
        Some(r) => follow(r, &keys[n..]).map(|m| n + m),
        None => Some(n),
    };
    if word == ".." {
        return (0..=keys.len().min(8)).find_map(after);
    }
    let (word, optional) = match word.strip_suffix('?') {
        Some(w) => (w, true),
        None => (word, false),
    };
    let count = |k: &str| k.starts_with(|c: char| c.is_ascii_digit());
    let here = keys.first().is_some_and(|k| {
        if word == "#" {
            count(k)
        } else {
            word.split('|').any(|w| w == *k)
        }
    });
    let with = if here { after(1) } else { None };
    with.or_else(|| if optional { after(0) } else { None })
}

impl Lang {
    /// The same where nobody knows of which country a price is.
    pub fn abroad(&self) -> Self {
        Self {
            costs: "",
            currency: "",
            ..*self
        }
    }
    pub fn is(&self, key: &str, list: &str) -> bool {
        list.split('|').any(|w| w == key)
    }
    /// What goes between a whole part and the decimals.
    pub fn comma(&self) -> &'static str {
        if self.decimal_comma {
            ","
        } else {
            "."
        }
    }
    /// A number in one word: "cinco", "cem".
    pub fn counts(&self, key: &str) -> bool {
        self.unit(key).is_some()
    }
    pub fn is_weak(&self, key: &str) -> bool {
        self.is(key, self.weak) || self.is(key, self.fillers) || self.is(key, self.leads)
    }
    /// Can be counted, as far as its form tells: not an adverb, nor a verb.
    pub fn is_thing(&self, key: &str) -> bool {
        // "5 tavam com o cinto"
        let verb = self.was.iter().any(|e| key.ends_with(e));
        !(verb || key.ends_with("mente") || self.code == "en" && key.ends_with("ly"))
    }
    /// A number said in words, from two on and without "mil", and how many words it takes.
    pub fn in_words(&self, s: &[&Tok]) -> Option<(f64, usize)> {
        let (mut sum, mut least, mut n, mut i) = (0u32, u16::MAX, 0, 0);
        while let Some(t) = s.get(i) {
            let key = t.key.as_str();
            // An article when it is alone, but not in "vinte e um" and "one hundred".
            let one = self.is(key, self.one) && t.key != "an" && {
                let hundred = s.get(i + 1).filter(|_| i == 0 && t.stop.is_none());
                n > 0 && least >= 10 && key != "a" || hundred.is_some_and(|t| t.key == "hundred")
            };
            if let Some(v) = self.unit(key).or(one.then_some(1)) {
                // "trinta e oito", "duzentos e dez": each one smaller than what is left of the one before.
                let hundred = v == 100 && self.code == "en" && sum > 0 && sum < 100;
                if hundred {
                    sum *= 100;
                    least = 100;
                } else if (v as u32) < least as u32 {
                    sum += v as u32;
                    least = if v >= 100 {
                        100
                    } else if v >= 20 && v % 10 == 0 {
                        10
                    } else {
                        0
                    };
                } else {
                    break;
                }
                n = i + 1;
            } else if n == 0 || n != i || !self.is(key, self.and) {
                break;
            }
            if t.stop.is_some() {
                break;
            }
            i += 1;
        }
        (sum >= 2).then_some((sum as f64, n))
    }
    fn unit(&self, key: &str) -> Option<u16> {
        let one = |k: &str| self.units.iter().find(|u| self.is(k, u.0)).map(|u| u.1);
        one(key).or_else(|| {
            // "twenty-five", "veintitrés"
            let tens = self.units.iter().filter(|u| (20..100).contains(&u.1));
            let mut parts = tens.flat_map(|u| u.0.split('|').map(|w| (w, u.1)));
            parts.find_map(|(w, v)| {
                let w = if self.code == "es" {
                    w.trim_end_matches('e')
                } else {
                    w
                };
                let rest = key.strip_prefix(w)?.trim_start_matches('i');
                let first = self.is(rest, self.one) && rest != "a" && rest != "an";
                let rest = one(rest).or(first.then_some(1));
                rest.filter(|r| *r < 10).map(|r| v + r)
            })
        })
    }
}

// ---------------------------------------------------------------------------------------- Portuguese

static PT: Lang = Lang {
    code: "pt",
    decimal_comma: true,
    fillers: "né|ahn|hum|ã|ahm|hein|uai|ó|ué",
    apart: "tá|é|tipo|assim|sabe|gente|cara|olha|olhem|olhe|então|bom|bem|viu|certo|entendeu|entenderam|\
            pessoal|galera|moçada|gurizada|turma|enfim|ok|beleza|sério|aí|ah|eh|oi|pronto|agora|claro|sim|\
            não|uma|só|mano|meu|calma|cê|você|vocês|vê|quer|dizer|quero|digo|bah|poxa|nossa|sinceramente|\
            inclusive|na|verdade|realmente|e|mas|porque|que|daí|tipo|acho|eu|tão|vendo|vejam|repara|reparem",
    leads: "e|mas|então|aí|daí|que|porque|pois|só|bom|bem|agora|olha|ah|é|tá|gente|pessoal|assim|também|\
            inclusive|enfim|aliás|portanto|logo|porém|ou|cara|olhem|ok|né|beleza|pronto|tipo",
    weak: "a|o|as|os|um|uma|uns|umas|de|da|do|das|dos|em|no|na|nos|nas|num|numa|por|pra|pro|pras|pros|para|\
           com|sem|e|ou|que|se|mas|ao|à|aos|às|até|como|quando|onde|porque|pois|nem|já|só|muito|muita|mais|\
           menos|tão|eu|você|vocês|ele|ela|eles|elas|nós|me|te|lhe|seu|sua|seus|suas|meu|minha|meus|minhas|\
           nosso|nossa|esse|essa|este|esta|isso|isto|aquele|aquela|aquilo|aqueles|aquelas|esses|essas|estes|\
           estas|desse|dessa|nesse|nessa|deste|desta|neste|nesta|é|são|foi|era|ser|está|estão|tá|tão|tem|\
           têm|ter|vai|vão|vou|pode|também|ainda|aí|lá|ali|aqui|cada|todo|toda|todos|todas|qual|quais|\
           quanto|quem|sobre|entre|desde|então|assim|bem|não|sim|uns|juntas|juntos|atrás|depois|antes|quase|\
           apenas|tudo|algum|alguma|outro|outra|né",
    joints: "que|porque|pra|para|quando|se|e|mas|com|sem|senão|enquanto|onde|como|antes|depois|até|por|ou",
    cues: &[
        cue(
            4.5,
            "O mais importante",
            "star",
            Rest,
            "o|a coisa|ponto|parte|detalhe|dica|passo|regra? mais \
             importante de? tudo|todas|todos|disso|aqui|hoje|nisso? é|são|foi que?",
        ),
        cue(
            4.0,
            "O que importa",
            "star",
            Rest,
            "o que mais? importa|conta|interessa mesmo|aqui|mais? é \
                                                 que?",
        ),
        cue(
            4.0,
            "O que faz a diferença",
            "sparkles",
            Rest,
            "o que faz|fez toda|a? diferença é|foi que?",
        ),
        cue(
            3.8,
            "O que funciona",
            "circle-check",
            Rest,
            "o que me? funciona|funcionou|salva|resolveu|\
             resolve|ajuda mesmo? pra|para? mim|gente? é|foi que?",
        ),
        cue(
            3.8,
            "O que ajudou",
            "circle-check",
            Rest,
            "o que mais? me|nos|a? gente? mais? ajudou|salvou \
                                                        mesmo? a|pra|para? mim|gente|nós? é|foi que?",
        ),
        cue(
            4.5,
            "O segredo",
            "key-round",
            Rest,
            "o grande|maior? segredo|truque|macete .. é|são|está|tá \
                                                  que?",
        ),
        cue(
            4.0,
            "Dica",
            "lightbulb",
            Rest,
            "a|uma|minha|outra|primeira grande|última|boa|melhor|principal? \
                                             dica que|de? eu|ouro? dou|daria? é|seria que? / fica|vai a|uma \
                                             dica",
        ),
        cue(
            3.6,
            "O problema",
            "triangle-alert",
            Rest,
            "o grande|maior|verdadeiro|real|único? problema \
             dele|dela|deles|disso|aqui|maior? é|era|foi|está|tá que?",
        ),
        cue(
            3.5,
            "A verdade",
            "quote",
            Rest,
            "a grande? verdade|realidade é que",
        ),
        cue(
            3.5,
            "Boa notícia",
            "thumbs-up",
            Rest,
            "a boa|ótima notícia é que?",
        ),
        cue(
            3.4,
            "O objetivo",
            "target",
            Rest,
            "o nosso|meu|principal|grande? objetivo é|era|aqui é? que?",
        ),
        cue(
            2.8,
            "A ideia",
            "lightbulb",
            Rest,
            "a grande|principal? ideia é que? / a sacada é que?",
        ),
        cue(
            3.5,
            "A vantagem",
            "thumbs-up",
            Rest,
            "a grande|maior|principal? vantagem é|está|tá que?",
        ),
        cue(
            3.5,
            "A diferença",
            "scale",
            Rest,
            "a grande|maior|principal|única? diferença é|está|tá que?",
        ),
        cue(
            3.0,
            "O resultado",
            "trending-up",
            Rest,
            "o resultado final? é|foi|disso que?",
        ),
        cue(
            3.6,
            "A regra",
            "scale",
            Rest,
            "a regra de|do? ouro|geral|básica|número? é que?",
        ),
        cue(4.5, "A fórmula", "calculator", Rest, "a fórmula é|fica"),
        cue(
            4.4,
            "O erro mais comum",
            "circle-x",
            Rest,
            "o erro mais comum .. é|são que?",
        ),
        cue(
            4.4,
            "O maior erro",
            "circle-x",
            Rest,
            "o grande|maior|pior|principal erro .. é|foi que?",
        ),
        cue(4.4, "O erro", "circle-x", Rest, "o erro que .. é|são que?"),
        cue(
            3.4,
            "A melhor parte",
            "sparkles",
            Rest,
            "a melhor parte|coisa é que?",
        ),
        cue(
            4.0,
            "O ponto principal",
            "target",
            Rest,
            "o ponto|aprendizado|conselho principal|chave|central \
             é que? / o ponto|aprendizado é que",
        ),
        cue(
            3.6,
            "Moral da história",
            "quote",
            Rest,
            "moral da história é? que?",
        ),
        cue(
            4.4,
            "Uma coisa só",
            "star",
            Next,
            "se for? .. uma|1 coisa só? hoje|desse|dessa|deste? vídeo|\
                                                aula|curso?",
        ),
        cue(
            4.4,
            "Guarde isto",
            "star",
            Next,
            "se .. esquecer|esquecerem|esquecesse|esquecessem tudo|resto / \
             se .. só? guardar|guardarem|lembrar|lembrarem|levar|levarem de? só? isso|disso|uma",
        ),
        cue(
            4.2,
            "O que ninguém conta",
            "megaphone",
            Rest,
            "o que ninguém te|lhe|me|nos? fala|conta|\
             explica .. é que",
        ),
        cue(
            4.2,
            "O que pouca gente sabe",
            "megaphone",
            Rest,
            "o que pouca|pouquíssima|quase gente|ninguém \
                                                               te|lhe|me|nos? sabe|percebe|fala|conta|\
                                                               explica|conhece .. é que / o que ninguém \
                                                               sabe|percebe .. é que",
        ),
        cue(
            3.6,
            "Não esqueça",
            "info",
            Rest,
            "não se? esqueça|esqueçam|esquece|esqueçe de|que?",
        ),
        cue(
            3.2,
            "Lembre-se",
            "brain",
            Rest,
            "lembre|lembrem|lembrese|lembremse se? sempre? de|que? / \
             é bom lembrar que? / vale lembrar que?",
        ),
        cue(
            3.6,
            "Cuidado",
            "triangle-alert",
            Rest,
            "cuidado com|pra|para? / tome|tomem|toma cuidado com|\
             pra|para?",
        ),
        cue(
            3.0,
            "Atenção",
            "megaphone",
            Rest,
            "atenção / presta|prestem|preste bem|muita? atenção nisso|\
             nisto|nesse|neste|nessa|nesta|aqui? / anota|anotem|anote|guarda|guardem|guarde|grava|gravem|\
             decora|decorem aí|isso|isto|essa aí?",
        ),
        cue(
            3.6,
            "O perigo",
            "triangle-alert",
            Rest,
            "o grande|maior|verdadeiro? perigo|risco aqui? é|está|\
             tá que?",
        ),
        cue(3.6, "", "triangle-alert", Rest, "pelo amor de deus"),
        cue(
            2.6,
            "",
            "scale",
            All,
            ".. é igual|igualzinho a? / .. é tipo / .. é a mesma coisa que / .. é \
             como se|quem|um|uma / .. é que nem",
        ),
        cue(
            3.0,
            "",
            "scale",
            All,
            ".. vale mais|menos do? que / .. ganha de / .. é melhor|pior|maior|menor|\
                                    mais .. do? que",
        ),
        cue(
            3.8,
            "",
            "scale",
            All,
            ".. não é a mesma coisa que|do / .. não é o mesmo que|do",
        ),
        cue(
            4.0,
            "",
            "trending-down",
            All,
            ".. caiu|caíram|diminuiu|diminuíram|reduziu|reduziram pela \
                                            metade",
        ),
        cue(
            3.8,
            "",
            "trending-up",
            All,
            ".. dobrou|dobraram|triplicou|triplicaram|quadruplicou|duplicou|\
                                          duplicaram",
        ),
        cue(
            3.4,
            "",
            "calendar",
            All,
            ".. vai|é|vale|fica|termina|encerra|fecha só? até o? dia? # / .. prazo \
                                       é|vai|termina|acaba .. #",
        ),
        cue(
            3.4,
            "",
            "gift",
            All,
            ".. é|são|sai|fica grátis|gratuito|gratuita|gratuitos / .. é|sai|fica de \
                                   graça",
        ),
        cue(
            2.2,
            "",
            "",
            All,
            "o que tu|você|vocês|a|ninguém|todo|faz|separa|muda|mata|estraga|segura|vale \
                               .. é|são",
        ),
        cue(1.8, "", "", All, "nunca|jamais"),
        cue(1.2, "", "", All, "sempre"),
        cue(
            3.0,
            "Resumindo",
            "quote",
            Rest,
            "resumindo / resumindo|resumo a|da ópera / em resumo / \
                                              concluindo / juntando tudo / no fim das contas / no final das \
                                              contas",
        ),
        cue(
            3.0,
            "O nome disso",
            "tag",
            Name,
            "isso|ele|ela|esse|essa|isto? se chama / é|são? chamado|\
                                               chamada|chamados|chamadas de / o nome disso|dele|dela|desse \
                                               é / a gente chama isso? de / chamamos isso? de",
        ),
    ],
    doubts: &[
        (
            4.0,
            "deixa eu / deixe eu / desculpa / desculpem / peraí / pera / espera aí / cadê / opa / ops / tá \
               gravando / esse vídeo|canal / inscreve|inscrevam|inscreva / like / nos comentários / comenta|\
               comentem|comentário / meu|minha|nosso número|zap|whatsapp|telefone|email|casa / obrigado|\
               obrigada / bom|boa dia|tarde|noite / tchau / outro|próximo|último vídeo / outra|próxima|\
               última aula / semana que vem|passada / antes que eu esqueça / o|meu|um link|links / link|\
               links na|no|nos|tá|está|aqui|abaixo / patrocinador|patrocínio / vou tomar / já falei|disse|\
               expliquei / isso|esse|essa eu já / volta|voltando aqui|aqui / me segue|sigam|siga / sininho / \
               notificação",
        ),
        (
            3.0,
            "meu|minha|uma|um marido|mulher|esposa|esposo|filho|filha|irmão|irmã|mãe|pai|vizinho|vizinha|\
               cunhado|cunhada|primo|prima|sogra|sogro|cachorro|gato|gata|namorado|namorada|avó|avô|tio|tia|\
               menina|menino / ninguém merece / brincadeira|brincando|piada / esquece o|a|isso / outra \
               história",
        ),
        (
            4.0,
            "faz favor / por gentileza / alma do negócio / 2|dois pesos e 2|duas medidas",
        ),
        (
            2.0,
            "nem sei / esqueci o|a|os|as|qual|como|agora|onde|que / chute|chutei|chutando|palpite / \
               queria|ia|quero dizer|falar / primeiro|segundo que / na|da primeira vez / ele|ela ganha|\
               recebe|ganhava|recebia|deve|devia|devendo / acho que / eu acho / sei lá / não sei / não \
               lembro / não tenho certeza / mais ou menos / por aí / vamos supor / digamos / se não me \
               engano / eu ia falar / nem vou / não vou falar / fazer? de conta / parece que / dizem que / \
               diz que / segundo ele|ela|eles|elas / vou deixar / vocês me contam / alguma coisa / e pouco|\
               poucos|pouca",
        ),
        (
            1.2,
            "por exemplo / tipo assim / uma vez / teve um|uma / ano passado / naquela época / na época / ele|\
             ela falou|disse|respondeu|perguntou / eu falei|disse|respondi|perguntei",
        ),
    ],
    cries: "que coisa|lindo|linda|lindos|lindas|legal|massa|bacana|maravilha|delícia|beleza|saudade|raiva|\
            ódio|isso|susto|sorte|azar|vergonha|pena|horror / olha isso|só|ali|lá|que|ele|ela / deu erro|\
            certo|ruim|bom|errado|ruído / funcionou / é isso|assim / aí sim / vamos lá|embora|ver|nessa / \
            bora / eita / caramba / meu deus / nossa / socorro / tá vendo / viu só / para com / não acredito \
            / tá bom / calma / silêncio / já volto|sei / falou / valeu / até mais|logo|a|amanhã / um abraço|\
            beijo / fica|fiquem com / boa sorte / parabéns / graças a / muito bom|bem|obrigado|obrigada|\
            legal|massa / demais / olha a|o|que / qualquer dúvida / me chama|chamem|manda|mandem no|pelo|\
            uma|um whatsapp|whats|zap|mensagem|oi / vamos|bora pro|pra|para|ao|à próximo|próxima|seguinte / \
            vou|vamos te|lhe|já? mostrar|contar|explicar|ensinar / vou ali|lá|pegar|buscar / guarda|guardem|\
            guarde|anota|anotem|anote|decora|decorem|grava|gravem isso|isto|esse|essa|este|esta / corta|\
            corte|cortem|cortar isso|aí|aqui / corta|corte|cortem|cortar|tira|tirem|tirar|apaga|apagar|edita|\
            edite|editar essa|esse|esta|este parte|pedaço|pedacinho|trecho|take|gravação|fala|começo|final",
    summary: "resumindo / resumindo|resumo a|da ópera / em resumo / recapitulando / concluindo / então é \
              isso / pra|para fechar|resumir|recapitular|terminar / mais uma vez / só recapitulando / \
              repetindo / então? fica|ficou assim / o resumo é / juntando tudo",
    contrasts: &[
        (
            "não|nunca|nem é|era|são|eram|foi|fui",
            "é|era|são|eram|foi / mas sim / e? sim",
        ),
        (
            "não|nunca|nem está|tá|estava|tava|estão|tão",
            "está|tá|estava|tava|estão|tão / mas sim / e? sim",
        ),
        ("não|nunca|nem tem|há", "tem|há / mas sim / e? sim"),
    ],
    turns: "não|nunca|jamais|nem|ninguém|nenhum|nenhuma|nada|sem|mito|mitos|mentira|mentiras|falso|falsa|\
            errado|evite|evitem|evitar|evita|proibido|proibida|proibidos|proibidas|pare|parem|acha|acham|\
            achava|achavam|achei|pensa|pensam|pensava|pensavam|pensei|dizem|diziam|imagina|imaginam|parece|\
            finge|fingem|quase",
    drops: "esqueça|esqueçam|esquece|corte|cortem|corta|tire|tirem|tira|elimine|eliminem|elimina|largue|\
            larguem|larga|fuja|fujam|foge|abandone|abandonem|remova|removam|retire|retirem|dispense|\
            dispensem|ignore|ignorem|exclua",
    denies: "é? claro|óbvio|lógico|só que? não / desculpa|desculpe|perdão é|são|foi|foram mais|menos / que \
             nada / eu? errei / eu? me? enganei|confundi / falei errado|besteira|bobagem / erro|engano meu / \
             nem sempre|tanto / eu? acho|creio / talvez / eu? não sei|lembro / errado / mentira / mito / \
             falso / falsa / balela / nada disso / nada a ver / não é bem? verdade|assim|nada? / não mesmo / \
             dizem|diziam / supostamente / aham / sei / pelo menos eu? achava|pensava / eu achava|pensava / \
             era assim antes / só|apenas de|como um? exemplo / só|apenas um exemplo / só|apenas pra dar um \
             exemplo|uma ideia / isso|que? é mentira|mito|falso|balela|errado / mas|só|porém que? isso? não \
             é verdade|assim? / mas|porém isso? é mentira|mito|falso|balela|lenda / é? brincadeira / eu? tô|\
             tou|estou brincando|zoando / zoeira / até parece / quem dera / conversa fiada / eu? nem|não sei \
             se isso? é verdade|assim|mesmo|real / eu? nem|não sei se isso? procede / será mesmo? / eu? não \
             tenho certeza / eu? não sei de|da onde saiu|veio|tiraram / mas nunca|não é|foi|são|era|acontece",
    corrects: "quer dizer / quero dizer / ou melhor / aliás / perdão / digo / desculpa|desculpe|desculpem / \
               minto / melhor dizendo / corrigindo / ops / opa / não não? / não peraí|pera|espera",
    unless: "a não ser / a menos que|se / exceto / salvo / menos se|quando|que|o|a|os|as|um|uma|esse|essa|\
             pra|para|pro|no|na|nos|nas / mas não o|a|os|as|um|uma / antes que / até que",
    given: "se|caso / só|somente|apenas se|quando / pra|para|por cada",
    limited: "mas|porém|só que? isso? é|foi|são|vale|funciona? só|somente|apenas / só que isso? é|na|no|nas|\
              nos|em|pra|para|com|se|depende / mas na verdade|prática / mas? isso? depende / isso? sem|fora \
              contar|incluir|o|a|os|as / tirando / mas? isso? não conta|inclui|vale / mas? isso|esse|ele|\
              ela? valor|preço? varia|variam / mas atenção|cuidado|olha|calma|aí / depois voltou / desde|\
              contanto que / mas não pra|para|no|na|nos|nas|em|com|aos|às|se|quando / mais #",
    refutes: "ninguém sabe de|da / tá|está|tão mentindo / isso|esse|essa? é|era|são um|uma? golpe|mito|\
              mentira|balela|lenda|furada|cilada|besteira|bobagem|lorota|falso|falsa / diz|dizem|dizia|\
              diziam|falam|falou|falaram|disse|disseram o|a|os|as|no|na|nos|nas|ele|ela|eles|elas|meu|minha|\
              um|uma / é|era o que .. fala|falam|falaram|diz|dizem|disseram|pergunta|perguntam|promete|\
              prometem|pensa|pensam|acha|acham|vendem / segundo ele|ela|eles|elas|o|a|os|as|aquele|aquela / \
              eu? li|vi isso? não sei onde / eu? li|vi isso? em algum lugar / eu? li|vi isso? na internet / \
              não tem|é nada de verdade / esse tipo de anúncio|propaganda|promessa / conforme ele|ela|eles|\
              elas / se eu? não me engano|falha / até onde eu sei / conta outra / eu? nunca medi|contei|\
              testei|conferi / eu? ainda? vou|preciso confirmar|conferir / depois eu? confirmo / eu? \
              discordo / isso|isto é? no|na|em papel|teoria",
    supposes: "imagina|imagine|imaginem|suponha|suponham|suponhamos|supondo|digamos / vamos|vamo supor|\
               imaginar / faz|fazer de conta / ah tá|claro / nossa? que novidade",
    lies: "mito|mitos|mentira|mentiras|falso|falsa|balela|lenda / não é bem? verdade|certo / acha|acham|\
           achava|achavam|achei|pensa|pensam|pensava|pensavam|pensei|dizem|diziam|imagina|imaginam|imagine|\
           parece|finge|fingem / todo mundo .. fala|falam|diz / muita|tem gente .. fala|falam|diz|dizem / \
           me|nos disseram|falaram|contaram|juraram|prometeram|garantiram|garantiu|prometeu / em|na teoria",
    tells: "fala|falam|falou|falaram|falava|falavam|diz|dizem|dizia|diziam|disse|disseram|conta|contou|\
            contaram|jura|juram|jurou|acha|acham|achava|achavam|acredita|acreditam|pensa|pensam|anuncia|\
            anunciam|anunciou|promete|prometem|prometeu|garante|garantem|garantiu que / boato|promessa|\
            lenda|papo|história|discurso é|era que",
    others:
        "segundo|conforme o|a|os|as|ele|ela|eles|elas|esse|essa|esses|essas|um|uma|meu|minha / de acordo \
             com / pra|para ele|ela|eles|elas / na cabeça|opinião|visão de|do|da|dos|das|dele|dela|deles|\
             delas / em|na teoria",
    granted: "verdade|óbvio|claro|lógico|certo|fato|sério|evidente|normal|assim|possível|pena",
    not: "não|nunca|nem",
    me: "me|te|se|lhe|nos|vai|vou|tá|vão",
    says: "dizendo|falando|digo|falo|disse|falei|diz|fala|sei|acho|lembro|quero|queria|quis|dizer|falar",
    past: "foi|fui|era|eram|foram|estava|tava|estavam",
    he: "ele|ela|eles|elas|isso|isto|aquilo|você|vocês|a|gente|cê",
    which: "essa|esse|essas|esses|isso|isto|esta|este|estas|estes|aquela|aquele|aquelas|aqueles|aquilo",
    this: "essa|esse|isso|isto|esta|este|aqui|aquela|aquele|aquilo|assim|seguinte|o|a|só|é|ó|aí|ela|ele",
    inside: "no|na|nos|nas|em|num|numa|dentro|lá|aí|ali",
    keep: "guarda|guardem|guarde|lembra|lembrem|lembre|anota|anotem|anote|leva|levem|fica|fiquem|grava|\
           gravem aí? com|de? isso|isto|essa|esse|disso|nisso / que? seja isso|essa|esse|esta|este",
    hails: "ô|ei|oi|fala|valeu|obrigado|obrigada",
    looks: "aqui|ali em cima|baixo / aqui|ali embaixo|encima|acima|abaixo / aqui|ali do lado / aqui|ali no \
            canto|topo / aqui|ali na esquerda|direita|lateral / nessa|nesse|nesta|neste tela|aba|botão|\
            janela|menu|coluna|linha|gráfico|planilha|página|slide|campo / como vocês|você podem|pode ver / \
            tá|tão vendo aqui|ali|esse|essa / olha|olhem|repara|reparem aqui|ali|nesse|nessa",
    listed: "coisas|passos|dicas|motivos|razões|erros|partes|etapas|abas|regras|formas|tipos|pontos|jeitos|\
             opções|vantagens|benefícios|perguntas|maneiras|fases|itens|elementos|pilares|ferramentas|\
             requisitos|princípios|níveis|cuidados|problemas|detalhes|segredos|truques|hábitos|caminhos|\
             modos|turnos|horários|períodos|filtros|matérias|movimentos|bônus|cores|tamanhos|tons|pacotes|\
             exercícios|camadas|números|versões|formatos|sabores|planos|categorias|estilos|critérios|\
             objetivos|metas|módulos|capítulos|tópicos|temas|assuntos|fatores|causas|consequências|sintomas|\
             sinais|indicadores|métricas|dados|informações|campos|colunas|ingredientes|limites|condições|\
             conselhos|recados|ideias|soluções|saídas|escolhas|alternativas|cenários|estratégias|técnicas|\
             métodos|funções|lições|valores|medidas",
    order: "a ordem|sequência|receita|conta|fórmula|continha é|fica essa|esta|assim|sempre? aqui? / o passo \
            a passo é esse|este|assim? aqui? / o caminho é esse|este|assim? aqui? / funciona assim / guarda|\
            guardem|anota|anotem|decora|decorem essa|esta|a conta|continha|sequência|ordem|regra|regrinha|\
            fórmula|lista|receita",
    known: "as|os|nas|nos|das|dos|essas|esses|estas|estes|todas|todos",
    asks: "o que|quê / quem / quando / onde / como / quanto|quantos|quantas / por quê|que / em|de|com|pra|\
           para que|quem / a que",
    ordinals: &[
        "primeiro|primeira",
        "segundo|segunda",
        "terceiro|terceira",
        "quarto|quarta",
        "quinto|quinta",
        "sexto|sexta",
    ],
    first: "primeiro|primeira|primeiramente / em primeiro lugar / antes de tudo|mais nada?",
    next: "e? aí|daí? só? depois disso? / e? aí|daí|então sim? / e? em seguida / e? por fim|último / e? \
           no fim|final / e? finalmente",
    subjects: "você|vocês|cê|tu|eu|nós / a gente",
    step: "passo|etapa|dica|regra|erro|motivo|número|coisa|ponto|parte|razão|detalhe|cuidado|segredo|\
           problema",
    and: "e",
    or: "ou",
    from: "de|dos|das|do|da",
    to: "pra|para|pro",
    changes: "foi|foram|passou|passaram|passa|saiu|saíram|sai|saí|caiu|caíram|cai|subiu|subiram|sobe|\
              aumentou|aumenta|diminuiu|diminui|reduziu|reduz|reduzimos|baixou|baixamos|cresceu|pulou|\
              passei|passamos|fui|fomos|mudou|saltou|vai|vão",
    rises: "subiu|subiram|sobe|subi|subimos|aumentou|aumentaram|aumenta|cresceu|cresceram|cresce|pulou|\
            saltou",
    falls: "caiu|caíram|cai|diminuiu|diminui|reduziu|reduz|reduzimos|baixou|baixaram|baixa|baixamos",
    becomes: "virou|viraram|vira|viram|virar",
    would: "ia|iam|iria|iriam|poderia|deveria|devia|seria",
    then: "era|eram|custava|custavam|gastava|gastavam|pagava|pagavam|levava|levavam|demorava|demoravam|tava|\
           estava|tinha|tinham|ganhava|vendia|vendiam|fazia|faziam|perdia|antes|cobrava|cobravam|usava|\
           usavam|acabou|acabaram",
    was: &["ava", "avam", "ia", "iam", "aram", "eram", "iram"],
    within: "em|cada|por|durante|depois|dentro",
    now: "agora|hoje|atualmente|virou|viraram|passou|ficou|fizeram|fechou|fechei|fechamos",
    against: "contra|versus|vs|comparado",
    about: "uns|umas|tipo|como|quase|cerca|torno|aproximadamente",
    limits: "no máximo|mínimo / máximo|mínimo de? / pelo menos / até / só|apenas até",
    bounds: "mais ou menos / bem|muito? menos|mais de|que / menos|mais / nem / quase / não? chega|passa|\
             chegou|passou a|de|dos|das / não? acima|abaixo de|dos|das / perto|cerca de / só|não mais|menos \
             de|que / sem / a? cada",
    more: "a? menos|mais / de menos|mais / atrás|abaixo|acima|negativo|negativos|negativa|positivos|extra|\
           extras",
    added: "mais|menos|outros|outras|outro|outra|extra|extras",
    wanted: "falta|faltam|faltou|faltavam|faltando|preciso|precisa|precisam|precisamos|quero|quer|queremos|\
             queriam|quis|meta|objetivo|limite|máximo|mínimo",
    pays: "pag|cust|gast|cobr|investi",
    earns: "ganh|fatur|vend|receb|lucr|sobr",
    owes: "devia|devíamos|devo|devemos|perdia|perdíamos|perdi|perdemos|perco",
    between: "entre|de",
    through: "a|e|até",
    out_of: "de|em|a cada",
    worth: "dá|soma|somando|somar|diferença|resultado|risco|só|apenas|preço|total|economia|economizar|\
            economizei|economizou|economiza|lucro|prejuízo|ganha|ganhar|ganhou|perde|perder|perdeu|custa|\
            custou|sobrou|sobrava|sobra|deixou|cobrou|gastava|gasta|gastou|dobro|triplo|metade|nunca|\
            reduziu|aumentou|cresceu|precisa|leva|levou|demora|demorou|vale|máximo|mínimo|nenhum|nenhuma|\
            recorde|garantia|obrigatório|gratuito|erra|erram|aprova|aprovados",
    money: "reais|real|centavos|centavo|dólares|dólar|euros|euro|pesos|libras",
    costs: "custa|custou|custava|custam|custar|cobra|cobrou|cobrava|cobram|cobro",
    currency: "R$",
    cents: "centavos|centavo",
    times: "vezes",
    time: "milissegundos|segundos|segundo|minutos|minuto|horas|hora|dias|dia|semanas|semana|meses|mês|anos|\
           ano|noites",
    months: "janeiro|fevereiro|março|abril|maio|junho|julho|agosto|setembro|outubro|novembro|dezembro",
    numbered: "versão|página|sala|linha|coluna|porta|número|capítulo|aula|questão|exercício|artigo|lei|às|\
               as|dia|dias|apartamento|rua|ano|em|desde|fonte|slide|lista|unidade|módulo|nível|turma|\
               computador|área|anos|canal|passo|etapa|semana|parte|figura|tabela|anexo|item|zoom|tamanho|\
               aro|grupo|série|bloco|loja|quarto|lote",
    units: &[
        ("dois|duas", 2),
        ("três", 3),
        ("quatro", 4),
        ("cinco", 5),
        ("seis", 6),
        ("sete", 7),
        ("oito", 8),
        ("nove", 9),
        ("dez", 10),
        ("onze", 11),
        ("doze", 12),
        ("treze", 13),
        ("quatorze|catorze", 14),
        ("quinze", 15),
        ("dezesseis", 16),
        ("dezessete", 17),
        ("dezoito", 18),
        ("dezenove", 19),
        ("vinte", 20),
        ("trinta", 30),
        ("quarenta", 40),
        ("cinquenta", 50),
        ("sessenta", 60),
        ("setenta", 70),
        ("oitenta", 80),
        ("noventa", 90),
        ("cem|cento", 100),
        ("duzentos|duzentas", 200),
        ("trezentos|trezentas", 300),
        ("quatrocentos|quatrocentas", 400),
        ("quinhentos|quinhentas", 500),
        ("seiscentos|seiscentas", 600),
        ("setecentos|setecentas", 700),
        ("oitocentos|oitocentas", 800),
        ("novecentos|novecentas", 900),
    ],
    one: "um|uma",
    zero: "zero",
    point: "vírgula|ponto",
    half: "meio|meia",
    some: "pouco|poucos|pouca|poucas|tanto|tantos|tantas|alguns|algumas|lá|tal",
    minus: "menos",
};

// ------------------------------------------------------------------------------------------- English

static EN: Lang = Lang {
    code: "en",
    decimal_comma: false,
    fillers: "um|uh|er|hmm|huh",
    apart: "okay|ok|so|well|right|like|you|know|i|mean|guys|folks|everyone|everybody|yeah|yes|no|look|\
            listen|see|oh|ah|alright|actually|basically|honestly|literally|anyway|now|and|but|because|then|\
            trust|me|seriously|of|course|hey|sure|kind|sort|just|really|say|friends|again|there|that|is",
    leads: "and|but|so|then|because|cause|that|well|now|okay|ok|oh|right|also|anyway|actually|basically|or|\
         yeah|like|just|therefore|however|alright",
    weak: "a|an|the|of|in|on|at|by|for|to|with|without|and|or|that|if|but|as|when|where|because|so|than|\
           then|very|more|less|most|i|you|he|she|it|we|they|me|him|her|us|them|my|your|his|its|our|their|\
           this|these|those|is|are|was|were|be|been|am|do|does|did|have|has|had|will|would|can|could|should|\
           may|might|must|not|no|into|from|about|over|under|up|out|off|every|each|all|any|some|which|who|\
           what|how|while|just|only|even|still|also|too|here|there|youre|its|im|dont|cant|isnt|thats|theres|\
           were|theyre|ive|youll|ill|got|get|go|going|or|per|ago|later|after|before|between|through|during|\
           until|other|others|another|such|else|already|almost|goes",
    joints:
        "that|because|so|to|when|if|and|but|with|without|while|where|before|after|until|for|or|which|unless",
    cues: &[
        cue(
            4.5,
            "The most important thing",
            "star",
            Rest,
            "the single|one|only? most important|crucial thing|part|point|step|detail|rule|tip|piece|\
             lesson? .. is|are|was that|to?",
        ),
        cue(
            4.0,
            "What matters",
            "star",
            Rest,
            "what really|actually? matters|counts|matter most|here|is? .. is that?",
        ),
        cue(
            4.0,
            "What makes the difference",
            "sparkles",
            Rest,
            "what makes|made the|all|a big|real? difference is|was that?",
        ),
        cue(
            3.5,
            "What works",
            "circle-check",
            Rest,
            "what works|worked|helps for? me|us? is|was that?",
        ),
        cue(
            3.5,
            "What helped",
            "circle-check",
            Rest,
            "what helped|saved me|us? the? most? is|was that?",
        ),
        cue(
            4.5,
            "The secret",
            "key-round",
            Rest,
            "the real|big|whole? secret|trick is that|to? / the real|\
             big|whole? secret|trick here|to|of|with|behind .. is that|to?",
        ),
        cue(
            4.0,
            "Tip",
            "lightbulb",
            Rest,
            "my|a|one|the|another|quick|pro best|quick|pro|big|biggest|only? \
             tip|advice is|here|would .. is|be? that|to? / heres|here is? a|my|the quick|pro|big? tip",
        ),
        cue(
            3.6,
            "The problem",
            "triangle-alert",
            Rest,
            "the real|big|biggest|main|only|actual? problem .. is|was that?",
        ),
        cue(
            3.6,
            "The danger",
            "triangle-alert",
            Rest,
            "the real|big|biggest? danger|risk here? is that?",
        ),
        cue(
            3.5,
            "The truth",
            "quote",
            Rest,
            "the hard|simple|honest? truth|reality is that? / the thing is that?",
        ),
        cue(
            3.5,
            "Good news",
            "thumbs-up",
            Rest,
            "the good|great|best news is that?",
        ),
        cue(
            3.4,
            "The goal",
            "target",
            Rest,
            "the|our|my|your whole|main|only? goal|objective|point here? is|was to|that?",
        ),
        cue(
            2.8,
            "The idea",
            "lightbulb",
            Rest,
            "the whole|big|basic? idea here? is that?",
        ),
        cue(
            3.5,
            "The advantage",
            "thumbs-up",
            Rest,
            "the main|big|biggest|real? advantage|benefit|upside \
             here? is that?",
        ),
        cue(
            3.5,
            "The difference",
            "scale",
            Rest,
            "the main|big|biggest|only|real? difference here? is that?",
        ),
        cue(
            3.0,
            "The result",
            "trending-up",
            Rest,
            "the end|final? result is|was that?",
        ),
        cue(
            3.6,
            "The rule",
            "scale",
            Rest,
            "the|my|one golden|only|first|basic|number? rule of|here|one? thumb? is that?",
        ),
        cue(4.5, "The formula", "calculator", Rest, "the formula is|goes"),
        cue(
            4.4,
            "The most common mistake",
            "circle-x",
            Rest,
            "the|one|a most common mistake .. is|was that|to?",
        ),
        cue(
            4.4,
            "The biggest mistake",
            "circle-x",
            Rest,
            "the|one|a|my biggest|big|worst|main|number|classic one? mistake .. is|was that|to?",
        ),
        cue(
            4.4,
            "The mistake",
            "circle-x",
            Rest,
            "the mistake that|people|everybody|everyone|i|most .. is \
             that|to?",
        ),
        cue(
            3.4,
            "The best part",
            "sparkles",
            Rest,
            "the best|nice|cool|beautiful|neat part|thing .. is that?",
        ),
        cue(
            4.0,
            "The key",
            "key-round",
            Rest,
            "the key|main|big|real thing|point|takeaway|lesson? here|to? \
             is that|to? / the key .. is that|to?",
        ),
        cue(
            4.4,
            "Remember this",
            "star",
            Next,
            "if .. forget|skip|ignore everything|all|the else|rest?",
        ),
        cue(
            4.4,
            "Just one thing",
            "star",
            Next,
            "if .. one|1|single thing today|only|this|from? week|this|\
             today? video|course|lesson?",
        ),
        cue(
            4.2,
            "What nobody tells you",
            "megaphone",
            Rest,
            "what nobody|people|no|they one|dont? tells|\
             tell|says|say|mentions|talks|talk .. is that?",
        ),
        cue(
            4.2,
            "What few people know",
            "megaphone",
            Rest,
            "what few|hardly people|anyone|anybody know|\
                                                             knows|realize|realizes|realise .. is that? / \
                                                             what most people dont know|realize|realise .. \
                                                             is that? / what nobody|no one? knows|realizes \
                                                             .. is that?",
        ),
        cue(
            3.6,
            "Don't forget",
            "info",
            Rest,
            "dont|never|do not? forget that|to?",
        ),
        cue(
            3.2,
            "Remember",
            "brain",
            Rest,
            "remember|remembering that|to? / keep in mind that?",
        ),
        cue(
            3.4,
            "Make sure",
            "circle-check",
            Rest,
            "always? make sure that|to?",
        ),
        cue(
            3.6,
            "Careful",
            "triangle-alert",
            Rest,
            "be? careful with|of? / watch out for? / beware of?",
        ),
        cue(
            3.0,
            "",
            "megaphone",
            Rest,
            "listen to this|me? / write|note this down / pay attention to? this? \
             / this is the|a part .. is",
        ),
        cue(
            3.7,
            "",
            "",
            Rest,
            "the thing that|about|with .. is that / the point is that? / heres the thing",
        ),
        cue(
            3.0,
            "",
            "scale",
            All,
            ".. beats|outperforms / .. is|are better|worse|more|less|faster|cheaper \
             .. than / .. is|are worth more than",
        ),
        cue(
            3.4,
            "",
            "gift",
            All,
            ".. is|its|are completely|totally|absolutely|all? free",
        ),
        cue(3.8, "", "scale", All, ".. is not|isnt the same as|thing"),
        cue(
            4.0,
            "",
            "trending-down",
            All,
            ".. fell|dropped|decreased|went|is|are down? by half",
        ),
        cue(3.8, "", "trending-up", All, ".. doubled|tripled|quadrupled"),
        cue(
            3.4,
            "",
            "calendar",
            All,
            ".. deadline is .. # / .. have until .. # / .. due by|on .. #",
        ),
        cue(
            2.2,
            "",
            "",
            All,
            "what you|we|nobody|everyone|makes|separates|kills|breaks|changes|people .. is|was",
        ),
        cue(2.2, "", "", All, "the whole|entire .. is|are|runs|depends"),
        cue(1.8, "", "", All, "it|we|you|they|i|he|she? never"),
        cue(1.2, "", "", All, "always"),
        cue(
            3.0,
            "In short",
            "quote",
            Rest,
            "to sum|wrap it|this|things? up / in short|summary|conclusion / \
             long story short / the? bottom line is? that? / at the end of the day",
        ),
        cue(
            3.0,
            "It is called",
            "tag",
            Name,
            "its|this|thats|thing|theyre|is|are? called a|an|the?",
        ),
    ],
    doubts: &[
        (
            4.0,
            "let me / lemme / sorry / hold on / hang on / wait / oops / whoops / subscribe / subscribed / \
             like button / comments / comment below / this|my channel / this|next|last|another|previous \
             video / the|my|a link|links / link|links in|is|are|below|down|here / next|last week|time|month \
             / thank you / thanks / good morning|evening|afternoon / bye / my email|number|phone|phones|\
             laptop|battery|house|address / sponsor|sponsors / is this on / before i forget",
        ),
        (
            3.0,
            "my husband|wife|son|daughter|kid|kids|brother|sister|mom|dad|mother|father|neighbor|neighbour|\
             dog|cat|girlfriend|boyfriend|uncle|aunt|cousin|boss|roommate|cofounder / just kidding|joking / \
             joke / another story / dont ask / ignore that|this|the",
        ),
        (
            2.0,
            "i forgot / a guess / guessing / made|making it|that|this up / i think / i guess / i believe / \
             not sure / dont know / dont remember / cant remember / maybe / or so / something like / lets \
             say / suppose / roughly / more or less / give or take / i forget / or something / or whatever \
             / im going to skip / i wont / dont really|actually|even know / they say / according to him|her|\
             them / apparently / i was going to say",
        ),
        (
            1.2,
            "for example / for instance / kind|sort of / one time / once / last year / back then / he|she|\
             they|i said|told|asked|answered|was|were like?",
        ),
    ],
    cries: "thats it|all|great|nice|cool|right|fine|them / there|here we|it|you go|is|goes / look at|here / \
            lets go|see|do|have|get / how cool|nice|beautiful|great|about / what a / oh my|no|dear|well / \
            come on / no way / it works|worked|did / boom / perfect / awesome / amazing / beautiful / lovely \
            / brilliant / wow / whoa / bless / trust me / i know / you know / never mind / good luck|job|\
            boy|girl|question / see you|ya / take care / cheers / hello / hi / hey / okay / nice one / so \
            good|cool|nice / love it|this|that / stop it|that / shut up / be quiet / write|note this|that / \
            cut|edit it|that|this out / cut|edit|trim that|this part|bit|section|piece / \
            lets move|keep|start|begin|continue|jump|dive|get / ill|let me? tell|show|explain|walk you|it|\
            that",
    summary:
        "to sum|wrap it|this|things? up / in short|summary|conclusion / to|a|so|quick recap / quick recap / \
         one more|last time / once more / putting|put it|this|that|everything all? together",
    contrasts: &[
        (
            "isnt|arent|wasnt|werent / is|are|was|were|its|thats|theyre|this|im|youre not",
            "its|is|are|was|were|thats|theyre|youre|im / but",
        ),
        (
            "theres not|no / there isnt|arent|is|are not?",
            "theres|there is|are?",
        ),
        ("dont|doesnt|didnt", "but"),
    ],
    turns: "not|no|never|nobody|none|nothing|neither|nor|without|cannot|hardly|barely|rarely|seldom|dont|\
            doesnt|didnt|isnt|arent|wasnt|werent|cant|couldnt|wont|wouldnt|shouldnt|havent|hasnt|hadnt|aint|\
            mustnt|myth|myths|lie|lies|false|wrong|untrue|avoid|avoids|stop|thinks|thought|believe|believes|\
            claim|claims|supposedly|almost|nearly",
    drops: "forget|cut|drop|skip|remove|quit|ditch|ignore|eliminate|lose",
    denies: "wrong / false / nope / sorry its|it is? more|less|fewer / my mistake|bad / i was wrong / i \
             misspoke / not really|true|quite|exactly|always|anymore|necessarily / i think|guess|believe|\
             suppose / maybe / perhaps / i dont know / not at all / im? just|only? kidding|joking / thats|\
             its|it|this|which is? not|isnt|wrong|false|untrue true|right|so|correct? / thats|its|which is? \
             a lie|myth|joke / except|but thats|its|it|that is? not|isnt|doesnt|wrong|false true|so|right|\
             work? / as if / yeah right / a total|complete? lie|myth / they say|said / i heard / supposedly \
             / allegedly / i|we|they|it|you used to / at least i|we thought / just|only? an example / just \
             as an example / i? dont know|sure if|whether thats|its|it|this is? even? true|right|real / im? \
             not sure if|whether|about? thats|its|it|this? is? even? true|right|real|that? / but it|they|he|\
             she never is|was|are|do|does|did",
    corrects: "i mean / sorry / no wait? / wait / or? rather / actually / correction / oops / make that / \
               scratch that / no sorry / excuse me",
    unless: "unless / until / except / minus / but? not the|my|your|our|this|these|those",
    given: "if / only if|when / for every|each",
    limited: "but? it|that|this|its? price? varies|vary / but|although its|it|thats|that|this|is|was|works|\
              counts? only|just|for|if|depends / only on|for|if|in|with|at|when / it depends / not counting|\
              including / excluding / plus|before tax|taxes|fees|shipping / without the / but in practice|\
              reality / but then|careful|wait / as long as / provided|providing / just not / but? heads up \
              / that doesnt apply|count|include / but not on|for|in|with|at|if|when / plus #",
    refutes: "nobody|noone knows where|if / no one knows where|if / or so they|he|she say|says|claim|claims \
              / at least thats what / thats what they|he|she|people|some|everybody|everyone .. say|says|said|\
              claim|claims / thats what the|my|your box|ad|ads|label|website|site|manual|guy|seller|salesman|\
              brochure|package|packaging|company|guru|gurus|boss|brother|dad|mom|neighbor|internet|\
              commercial .. says|say|said|claims|claim / thats the|their pitch|promise|claim|theory / its? \
              garbage|nonsense|crap|rubbish|bogus / i say that|this every / says|said|claims the|he|she|they|\
              my|some|a / thats|its|this|that|which is? a|just? scam|myth|lie|hoax|joke / according to / if \
              im not mistaken|wrong / as far as i know / i never measured|checked|counted|tested / i still \
              need to check|confirm / i disagree / i dont agree|buy / thats|that|this is? on|in paper|theory",
    supposes: "imagine|suppose|supposing|pretend / lets say|imagine|pretend|suppose / picture this|it / oh \
               great|sure|right / yeah sure",
    lies: "myth|myths|lie|lies|false|untrue|supposedly|allegedly|imagine / not|isnt|aint true|right|correct \
           / think|thinks|thought|believe|believes|believed|assume|assumes|claim|claims|pretend|pretends / \
           they|people|everybody|everyone|some .. say|says / told|promised|assured|guaranteed me|us / in \
           theory",
    tells: "says|say|said|thinks|think|thought|believes|believe|believed|claims|claim|claimed|swears|swore|\
            told|tells|promises|promised|advertises|advertise me|us? that? / rumor|promise|myth|story|\
            legend|pitch is|was that?",
    others: "according to / for him|her|them / in his|her|their mind|head|opinion|view / in theory",
    granted: "true|right|obvious|obviously|sure|fine|fair|okay|ok|correct|clear|possible|shame|pity",
    not: "dont|doesnt|didnt|not|never|cant|wont",
    me: "really|even|just|actually",
    says: "saying|say|says|said|talking|telling|think|know|sure|remember|care|mean|want|wanna|worry|going|\
         gonna",
    past: "was|were|wasnt|werent",
    he: "it|its|he|she|they|that|this|you|we|the|i|hes|shes",
    which: "this|that|these|those|it",
    this: "this|that|these|those|here|it|one|thing|following|the|simple|very|is|like|just|a",
    inside: "in|at|on|inside|there|where|during",
    keep: "remember|keep|take|do|make|let this|that|it be? this|that?",
    hails: "hey|hi|hello|thanks",
    looks: "up|down|over here / here|there on|at|in the? left|right|top|bottom|corner|side / in|on this|\
            that tab|screen|window|menu|column|row|chart|sheet|page|button|slide|field / as|like you can \
            see / you can see here|that|this / look|see at? this|that|these|those|here",
    listed: "things|steps|tips|reasons|mistakes|parts|stages|tabs|rules|ways|types|kinds|points|options|\
             benefits|advantages|questions|phases|items|elements|pillars|tools|requirements|principles|\
             levels|problems|pieces|habits|tricks|secrets|ingredients|details|modes|shifts|filters|subjects|\
             movements|moves|colors|colours|sizes|shades|packages|exercises|layers|numbers|versions|formats|\
             flavors|flavours|plans|categories|styles|criteria|goals|modules|chapters|topics|themes|factors|\
             causes|signs|symptoms|metrics|fields|columns|choices|lessons|ideas|solutions|alternatives|\
             scenarios|strategies|techniques|methods|features|settings|conditions|limits|facts|sections",
    known: "the|both|these|those|all|my|your",
    asks: "what / who / when / where / why / how much|many? / which",
    order: "the order|sequence|recipe|workflow|formula is|goes this|like|simple|always? this? / here|heres \
            is? the order|sequence|workflow / it goes like|this this? / it works like this",
    ordinals: &[
        "first|firstly",
        "second|secondly",
        "third|thirdly",
        "fourth",
        "fifth",
        "sixth",
    ],
    first: "first of? all? / firstly",
    next: "and? then / and? after that / and? at|in the end / and? next up|one? / and? finally / and? last|\
           lastly / and? last but not least",
    subjects: "you|i|we",
    step: "step|tip|rule|mistake|reason|number|stage|part|thing|one|point|problem|secret|trick",
    and: "and",
    or: "or",
    from: "from",
    to: "to",
    changes: "went|dropped|drops|drop|fell|falls|grew|grows|grow|jumped|jumps|rose|increased|increases|\
              decreased|decreases|reduced|reduces|cut|cuts|moved|came|improved|gone|going|down|up|slashed|\
              brought",
    rises: "grew|grows|grow|jumped|jumps|rose|increased|increases|improved|up|raised",
    falls: "dropped|drops|drop|fell|falls|decreased|decreases|reduced|reduces|cut|cuts|down|slashed",
    becomes: "became|becomes|become|turned|turns|turn",
    would: "would|could|should|might|may",
    then: "was|were|had|used|before|took|cost|paid|spent|started",
    was: &[],
    within: "in|every|each|per|within|during|after",
    now: "now|today|became|nowadays|currently",
    against: "against|versus|vs|compared",
    about: "about|around|like|maybe|roughly|some|nearly|almost|approximately|something",
    limits: "at least|most / no|not more|less than / a? maximum|minimum of? / up to",
    bounds:
        "more or less / more|less|fewer|over|under|above|below than? / not even / not|no more|less|fewer \
         than? / almost|nearly / without / plus / every",
    more: "less|more|fewer|off|extra|below|above|under|over|down|up|behind|ahead",
    added: "more|another|other|extra|additional|less|fewer",
    wanted: "left|remaining|need|needs|needed|want|wants|wanted|wish|goal|target|limit|maximum|minimum|\
             would|should|could|might|may",
    pays: "pay|paid|cost|spen|charg|invest",
    earns: "make|making|made|earn|sell|sold|receiv|profit",
    owes: "owe|owed|owing|lose|losing|lost",
    between: "between|from",
    through: "to|and|through",
    out_of: "out of every|each? / of|for|in every|each",
    worth: "adds|equals|difference|average|risk|chance|only|just|price|prices|total|save|saves|saved|saving|\
            lose|loses|lost|losing|cost|costs|earn|earned|earns|spend|spent|spends|half|double|twice|triple|\
            never|reduced|increased|grew|need|needs|takes|took|worth|maximum|minimum|thousand|million|\
            billion|record|guarantee|required|free|profit|loss|every|percent",
    money: "dollars|dollar|bucks|cents|cent|euros|euro|pounds|pound|pesos",
    costs: "",
    currency: "",
    cents: "cents|cent",
    times: "times",
    time: "milliseconds|seconds|second|minutes|minute|hours|hour|days|day|weeks|week|months|month|years|\
           year|nights",
    months: "january|february|march|april|may|june|july|august|september|october|november|december",
    numbered: "version|page|room|line|column|port|number|chapter|lesson|question|exercise|article|at|day|\
               apartment|street|in|since|slide|list|unit|module|level|class|computer|area|channel|step|part|\
               figure|table|appendix|item|zoom|size|group|row|cell|size|route|by|around",
    units: &[
        ("two", 2),
        ("three", 3),
        ("four", 4),
        ("five", 5),
        ("six", 6),
        ("seven", 7),
        ("eight", 8),
        ("nine", 9),
        ("ten", 10),
        ("eleven", 11),
        ("twelve", 12),
        ("thirteen", 13),
        ("fourteen", 14),
        ("fifteen", 15),
        ("sixteen", 16),
        ("seventeen", 17),
        ("eighteen", 18),
        ("nineteen", 19),
        ("twenty", 20),
        ("thirty", 30),
        ("forty", 40),
        ("fifty", 50),
        ("sixty", 60),
        ("seventy", 70),
        ("eighty", 80),
        ("ninety", 90),
        ("hundred", 100),
    ],
    one: "one|a|an",
    zero: "zero|oh",
    point: "point",
    half: "half",
    some: "some|something|odd|change",
    minus: "minus|negative",
};

// ------------------------------------------------------------------------------------------- Spanish

static ES: Lang = Lang {
    code: "es",
    decimal_comma: true,
    fillers: "eh|ehm|em|mmm",
    apart: "no|sí|vale|este|bueno|pues|mira|miren|mirad|oye|oigan|entonces|ok|claro|verdad|o|sea|saben|\
            sabes|gente|chicos|chicas|amigos|amigas|ahora|a|ver|y|pero|porque|que|así|bien|listo|en|serio|\
            la|tío|hombre|mujer|ya|eso|sabéis|fíjate|fíjense|híjole|ay|ah|oh|venga|órale|ándale|digo|es|\
            decir",
    leads: "y|pero|entonces|que|porque|pues|bueno|ahora|mira|ah|también|o|así|además|luego|vale|solo|sólo|\
            ok|bien|es",
    weak: "a|al|el|la|los|las|un|una|unos|unas|de|del|en|por|para|con|sin|y|e|o|u|que|si|pero|como|cuando|\
           donde|porque|pues|ni|ya|solo|sólo|muy|más|menos|tan|yo|tú|usted|ustedes|él|ella|ellos|ellas|\
           nosotros|me|te|se|le|les|lo|nos|os|su|sus|mi|mis|tu|tus|nuestro|nuestra|ese|esa|eso|este|esta|\
           esto|aquel|aquella|aquello|aquellos|aquellas|esos|esas|estos|estas|es|son|fue|era|ser|está|están|\
           estar|hay|ha|han|he|va|van|voy|puede|también|todavía|aún|ahí|allí|allá|aquí|cada|todo|toda|todos|\
           todas|cual|cuál|cuanto|quien|sobre|entre|desde|hasta|entonces|así|bien|no|sí|antes|después|casi|\
           juntos|juntas|atrás|otro|otra|algún|alguna|tiene|tienen",
    joints: "que|porque|para|cuando|si|y|pero|con|sin|mientras|donde|como|antes|después|hasta|por|o",
    cues: &[
        cue(
            4.5,
            "Lo más importante",
            "star",
            Rest,
            "lo|el|la punto|parte|detalle|consejo|paso|regla? más \
             importante de|aquí? todo|todos|todas|esto? es|son|fue que?",
        ),
        cue(
            4.0,
            "Lo que importa",
            "star",
            Rest,
            "lo que más|de? verdad? importa|cuenta más|aquí? es que?",
        ),
        cue(
            4.0,
            "Lo que marca la diferencia",
            "sparkles",
            Rest,
            "lo que hace|marca|hizo la|toda diferencia es|fue que?",
        ),
        cue(
            3.5,
            "Lo que funciona",
            "circle-check",
            Rest,
            "lo que a? mí? me? funciona|funcionó|resolvió|\
             ayuda .. es|fue que?",
        ),
        cue(
            3.5,
            "Lo que ayudó",
            "circle-check",
            Rest,
            "lo que más? a? mí? más? me|nos? más? ayudó|salvó .. \
             es|fue que?",
        ),
        cue(
            4.5,
            "El secreto",
            "key-round",
            Rest,
            "el gran|mayor|verdadero? secreto|truco .. es|está|son en? \
             que?",
        ),
        cue(
            4.0,
            "Consejo",
            "lightbulb",
            Rest,
            "el|un|mi|otro|primer gran|último|buen|mejor? consejo|tip \
             que|de? .. es|sería que?",
        ),
        cue(
            3.6,
            "El problema",
            "triangle-alert",
            Rest,
            "el gran|mayor|verdadero|único? problema .. es|era|está en? que?",
        ),
        cue(
            3.6,
            "El peligro",
            "triangle-alert",
            Rest,
            "el gran|mayor|verdadero? peligro|riesgo aquí? es|está en? que?",
        ),
        cue(
            3.5,
            "La verdad",
            "quote",
            Rest,
            "la pura|gran? verdad|realidad es que",
        ),
        cue(
            3.5,
            "Buena noticia",
            "thumbs-up",
            Rest,
            "la buena|gran noticia es que?",
        ),
        cue(
            3.4,
            "El objetivo",
            "target",
            Rest,
            "el gran|principal? objetivo aquí? es que?",
        ),
        cue(
            2.8,
            "La idea",
            "lightbulb",
            Rest,
            "la gran|principal? idea es que?",
        ),
        cue(
            3.5,
            "La ventaja",
            "thumbs-up",
            Rest,
            "la gran|mayor|principal? ventaja es|está que?",
        ),
        cue(
            3.5,
            "La diferencia",
            "scale",
            Rest,
            "la gran|mayor|principal|única? diferencia es|está en? que?",
        ),
        cue(
            3.0,
            "El resultado",
            "trending-up",
            Rest,
            "el resultado final? es|fue que?",
        ),
        cue(
            3.6,
            "La regla",
            "scale",
            Rest,
            "la regla de? oro|general|básica? es que?",
        ),
        cue(4.5, "La fórmula", "calculator", Rest, "la fórmula es|queda"),
        cue(
            4.4,
            "El error más común",
            "circle-x",
            Rest,
            "el error más común|frecuente|típico .. es|son que?",
        ),
        cue(
            4.4,
            "El mayor error",
            "circle-x",
            Rest,
            "el gran|mayor|peor|principal error .. es|fue que?",
        ),
        cue(4.4, "El error", "circle-x", Rest, "el error que .. es|son que?"),
        cue(4.4, "El fallo", "circle-x", Rest, "el fallo que .. es|son que?"),
        cue(
            3.4,
            "La mejor parte",
            "sparkles",
            Rest,
            "la mejor parte es que? / lo mejor de? todo|esto? es que?",
        ),
        cue(4.0, "La clave", "key-round", Rest, "la clave .. es|está en? que?"),
        cue(3.6, "Moraleja", "quote", Rest, "moraleja es? que?"),
        cue(
            4.4,
            "Quédate con esto",
            "star",
            Next,
            "si .. olvidan|olvidas|olvida|olvidáis todo|resto / si .. \
             solo|sólo? quedan|quedas|queda|llevan|llevas|lleva .. con|de algo|esto|una",
        ),
        cue(
            4.4,
            "Una sola cosa",
            "star",
            Next,
            "si .. una sola? cosa sola|hoy|nada|de? más|este|esta? \
             video|vídeo|clase|curso?",
        ),
        cue(
            4.2,
            "Lo que nadie cuenta",
            "megaphone",
            Rest,
            "lo que nadie te|les|os? dice|cuenta|explica .. \
             es que",
        ),
        cue(
            4.2,
            "Lo que poca gente sabe",
            "megaphone",
            Rest,
            "lo que poca|casi gente|nadie te|les|os? sabe|\
                                                               conoce|dice|cuenta|explica .. es que / lo \
                                                               que nadie sabe .. es que",
        ),
        cue(
            3.6,
            "No olvides",
            "info",
            Rest,
            "no se|te|os? olviden|olvides|olvide|olvidéis de|que? / que no \
             se te|les|os olvide que?",
        ),
        cue(
            3.2,
            "Recuerda",
            "brain",
            Rest,
            "recuerda|recuerden|recuerde|recordad|acuérdate|acuérdense \
             siempre? de|que? que?",
        ),
        cue(
            3.6,
            "Cuidado",
            "triangle-alert",
            Rest,
            "cuidado con|de? / tengan|ten|tened|mucho cuidado con|de?",
        ),
        cue(
            3.0,
            "Atención",
            "megaphone",
            Rest,
            "atención|ojo con|a|que? / .. pónganme|presten|presta|\
             pongan|pon|prestad|poned mucha? atención a|en|con? esto? / apunten|apunta|anoten|anota|apuntad \
             bien? esto|eso|ahí?",
        ),
        cue(3.6, "", "triangle-alert", All, "por favor|dios no"),
        cue(
            2.6,
            "",
            "scale",
            All,
            ".. es igual que|a / .. es lo mismo que / .. es como si|un|una",
        ),
        cue(
            3.0,
            "",
            "scale",
            All,
            ".. vale más|menos que / .. es mejor|peor|mayor|menor|más .. que / .. le gana a",
        ),
        cue(
            3.4,
            "",
            "gift",
            All,
            ".. es|son|sale|está gratis|gratuito|gratuita",
        ),
        cue(3.8, "", "scale", All, ".. no es lo mismo que"),
        cue(
            4.0,
            "",
            "trending-down",
            All,
            ".. bajó|bajaron|cayó|cayeron|redujo|redujeron a la mitad",
        ),
        cue(
            3.8,
            "",
            "trending-up",
            All,
            ".. se duplicó|duplicaron|triplicó|triplicaron|cuadruplicó",
        ),
        cue(
            3.4,
            "",
            "calendar",
            All,
            ".. hasta el día? # / .. plazo es|termina|acaba .. #",
        ),
        cue(
            2.2,
            "",
            "",
            All,
            "lo que tú|usted|ustedes|sí|nadie|todos|hace|separa|cambia|mata|arruina|más .. es|son",
        ),
        cue(1.8, "", "", All, "nunca|jamás"),
        cue(1.2, "", "", All, "siempre"),
        cue(
            3.0,
            "En resumen",
            "quote",
            Rest,
            "en resumen|resumidas|conclusión cuentas? / resumiendo / al \
             final|fin del|de día|cuentas",
        ),
        cue(
            3.0,
            "Se llama",
            "tag",
            Name,
            "esto|eso|él|ella? se llama|llaman / el nombre de esto|eso es / le \
             llamamos|llaman|dicen",
        ),
    ],
    doubts: &[
        (
            4.0,
            "déjame|déjenme|dejadme|deja|dejen / perdón|perdonen|perdona|disculpen / espera|esperen|esperad|\
             espérate / ay|uy|ups / suscríbete|suscríbanse|suscribiros|suscríbanse / like / comentarios|\
             comentario|comenten / este|mi canal / este|próximo|otro|último|anterior video|vídeo / próxima|\
             otra|última clase / semana que viene|pasada / mi número|teléfono|correo|casa|dirección / \
             gracias / buenos|buenas días|tardes|noches / adiós|chao / el|mi|un enlace|link / enlace|link \
             en|está|abajo|aquí / patrocinador / antes de que se me olvide",
        ),
        (
            3.0,
            "mi marido|esposo|esposa|mujer|hijo|hija|hermano|hermana|mamá|papá|madre|padre|vecino|vecina|\
             cuñado|cuñada|primo|prima|suegra|suegro|perro|perra|gato|gata|novio|novia|abuela|abuelo|tía|\
             tío|niño|niña|comadre / broma|bromeando|chiste / olvida|olviden eso|el|la|lo / otra historia",
        ),
        (
            2.0,
            "se me olvidó / ni sé / a ojo / me lo inventé|invento / creo que / yo creo / no sé / no me \
             acuerdo / no recuerdo / más o menos / algo así / supongamos / digamos / por ahí / si no me \
             equivoco / iba a decir / ni voy / no voy a decir / parece que / dicen que / según él|ella|\
             ellos|ellas / me parece / o algo / y pico / a lo mejor / quizá|quizás",
        ),
        (
            1.2,
            "por ejemplo / una vez / hubo un|una / año pasado / en aquella época / él|ella|me|yo dijo|dije|\
             preguntó|contestó|decía",
        ),
    ],
    cries: "qué cosa|cosas|rico|rica|lindo|linda|bonito|bonita|padre|bueno|buena|maravilla|belleza|hermoso|\
            hermosa|susto|pena|suerte|miedo|bien|horror / miren|mira|mirad nomás|qué|nada|eso|esto / ahí \
            está|va|vamos / eso es|sí / listo / vamos a|allá / órale / no manches|inventes / ay dios|no|qué \
            / dios mío / ya está|estuvo|casi / salió bien|mal / funcionó / no puede|puedo / qué tal / buen|\
            buena provecho|suerte / cuídense / hasta luego|pronto|la|mañana / un abrazo|beso / muchas \
            gracias / muy bien|bueno / perfecto / increíble / silencio / cállate / dale|denle|dadle a? me? \
            gusta|like / voy a por|mostrar|mostrarte|enseñar|enseñarte|explicar|explicarte|contar|contarte / \
            te|les|os voy a mostrar|enseñar|explicar|contar / ya vuelvo / vamos con|a lo|la siguiente / \
            cualquier duda / guarda|guarden|anota|anoten|apunta|apunten esto|eso|este|esta|ese|esa / \
            corta|corte|corten|cortar eso|esto|aquí / corta|corte|corten|cortar|quita|quiten|quitar|edita|\
            editen|editar esa|ese|esta|este parte|pedazo|trozo|toma",
    summary: "en resumen|resumidas|conclusión cuentas? / resumiendo / recapitulando / entonces? queda|quedó \
              así / para que lo|la|los? apunten|recuerden|anoten|tengan / para terminar|cerrar|resumir / \
              otra vez / una vez más / juntando|juntándolo todo",
    contrasts: &[
        ("no|nunca es|era|son|eran|fue", "es|era|son|eran|fue / sino que?"),
        (
            "no está|están|estaba|estás|estáis",
            "está|están|estaba|estás|estáis / sino que?",
        ),
        ("no hay", "hay / sino que?"),
    ],
    turns: "no|nunca|jamás|ni|nadie|ningún|ninguno|ninguna|nada|sin|mito|mitos|mentira|mentiras|falso|falsa|\
            eviten|evita|evite|evitar|prohibido|prohibida|prohibidos|prohibidas|paren|cree|creen|creía|\
            creían|piensa|piensan|pensaba|pensaban|dicen|decían|parece|imagina|casi",
    drops: "olviden|olvida|olvide|olviden|corten|corta|corte|quiten|quita|quite|eliminen|elimina|elimine|\
            dejen|deja|deje|ignoren|ignora|ignore|abandonen|abandona|saquen|saca",
    denies: "claro|obvio que? no / perdón|disculpa es|son|fue|fueron más|menos / me equivoqué|confundí / \
             error mío / dije mal / no siempre|tanto / yo? creo / quizá|quizás / tal vez / no sé / para nada \
             / según? dicen / supuestamente / eso|así pensábamos|pensaba|creía|creíamos|creían|pensaban \
             todos? / al menos eso? creía|pensaba|creíamos|pensábamos / solo|sólo un|como|de ejemplo / solo|\
             sólo para dar un ejemplo / falso / falsa / mentira / mito / error / incorrecto / no es? cierto|\
             verdad|así / no tanto / es? broma / estoy bromeando|jugando / qué va / nada de eso / pero eso? \
             no es? cierto|verdad|así? / pero? eso? es mentira|falso|mito|broma / yo? no|ni sé si eso? es \
             cierto|verdad|así / no sé de dónde sale|salió|sacaron / será cierto|verdad? / pero nunca|no es|\
             fue|son|era|pasa",
    corrects: "quiero|quise decir / digo / perdón / perdona|perdonen|disculpa|disculpen / mejor dicho / o \
               mejor / o sea / no no? / corrijo / miento / ups",
    unless:
        "a menos que / a no ser / salvo / excepto / menos si|cuando|el|la|los|las|mi|tu|su|para|en|con / \
         pero no el|la|los|las|un|una / antes de? que / hasta que",
    given: "si / solo|sólo si|cuando / para|por cada",
    limited: "pero? eso|esto? precio? varía|varían / pero eso? es|fue|son|vale|funciona? solo|sólo|depende \
              / solo|sólo en|para|con|si|cuando / depende / eso? sin contar|incluir|el|la|los|las / aparte \
              el|la|los|las / pero en la práctica|realidad / pero ojo|cuidado|atención|después|luego / \
              siempre que / siempre y cuando / pero no en|para|con|los|las|si|cuando / más #",
    refutes:
        "nadie sabe de|si / o? al? menos? eso dicen|dice / dice|dicen|dijo|dijeron|decía|decían|promete|\
         prometía|anuncia|anunciaba el|la|los|las|él|ella|ellos|mi|un|una / eso? es lo que .. dicen|dice|\
         pregunta|preguntan|venden|vende|piensa|piensan|creen|prometen / eso? es un|una? estafa|mito|mentira|\
         cuento|engaño|falso|tontería|basura|disparate|estupidez / según él|ella|ellos|el|la|los|las / si no \
         me equivoco|falla / hasta donde sé / luego|después lo confirmo / nunca lo medí|conté|probé / no \
         estoy de acuerdo / eso|esto es? en el? papel|teoría",
    supposes: "imagina|imagínate|imaginen|imagine|supongamos|supón|digamos|pongamos / vamos a suponer|\
               imaginar / ah claro / qué novedad",
    lies: "mito|mitos|mentira|mentiras|falso|falsa / no es? verdad|cierto / cree|creen|creía|creían|piensa|\
           piensan|pensaba|pensaban|dicen|decían|imagina|imaginen|parece / todo el mundo dice / mucha gente \
           .. dice / me|nos dijeron|contaron|juraron|prometieron|aseguraron|garantizaron / en teoría",
    tells: "dice|dicen|dijo|dijeron|decía|decían|cuenta|contó|jura|juran|juró|cree|creen|creía|piensa|\
            piensan|promete|prometen|prometió|anuncia|anuncian|anunció|asegura|aseguró que / rumor|promesa|\
            mito|cuento|leyenda es|era que",
    others: "según el|la|los|las|él|ella|ellos|ellas|este|ese|esta|esa|un|una|mi / de acuerdo con / para él|\
             ella|ellos|ellas / en la cabeza|opinión|visión de|del / en teoría",
    granted: "verdad|obvio|claro|lógico|cierto|serio|evidente|normal|así|posible|pena|lástima",
    not: "no|nunca|ni",
    me: "me|te|se|le|les|nos|lo|la|los|las",
    says: "diciendo|digo|dije|dice|hablando|hablo|sé|creo|acuerdo|recuerdo|quiero|quería|decir|hablar",
    past: "fue|fueron|era|eran|estaba|estaban",
    he: "él|ella|ellos|ellas|eso|esto|usted|ustedes|tú|lo",
    which: "esta|este|esto|estas|estos|esa|ese|eso|esas|esos|aquella|aquel|aquello|ésta|éste|ésa|ése",
    this:
        "esta|este|esto|esa|ese|eso|aquí|aquella|aquel|así|siguiente|el|la|lo|solo|es|una|ésta|éste|ésa|ése",
    inside: "en|dentro|ahí|allí|allá|donde",
    keep: "recuerda|recuerden|quédate|quédense|apunta|apunten|anota|anoten|llévate|llévense con? esto|eso / \
           que? sea esto|esta|este",
    hails: "oye|ey|hola|gracias",
    looks: "aquí|ahí|acá arriba|abajo / aquí|ahí|acá al lado / aquí|ahí|acá a la izquierda|derecha / aquí|\
            ahí|acá en la|el esquina|lateral|parte / en esta|este|esa|ese pantalla|pestaña|ventana|menú|\
            columna|fila|gráfica|gráfico|hoja|página|botón|lámina|campo / como pueden|puedes|podéis ver / \
            miren|mira|mirad|fíjense|fíjate aquí|ahí|acá|esta|este",
    listed: "cosas|pasos|consejos|motivos|razones|errores|partes|etapas|pestañas|reglas|formas|tipos|puntos|\
             opciones|ventajas|beneficios|preguntas|maneras|fases|elementos|herramientas|requisitos|\
             principios|niveles|problemas|trucos|secretos|detalles|ingredientes|hábitos|modos|turnos|\
             horarios|filtros|materias|movimientos|colores|tamaños|tonos|paquetes|ejercicios|capas|números|\
             versiones|formatos|sabores|planes|categorías|estilos|criterios|objetivos|metas|módulos|\
             capítulos|temas|factores|causas|consecuencias|síntomas|señales|indicadores|métricas|datos|\
             campos|columnas|ideas|soluciones|alternativas|escenarios|estrategias|técnicas|métodos|\
             funciones|condiciones|límites|lecciones|salidas|tallas|medidas",
    order: "el orden|secreto es este|esta|así|siempre? / la receta|secuencia|cuenta|fórmula es esta|así? / \
            el paso a paso es este? / funciona así",
    known: "las|los|esas|esos|estas|estos|ambas|ambos|todas|todos",
    asks: "lo? qué / lo que / quién|quien / cuándo|cuando / dónde|donde / cómo|como / cuánto|cuánta|cuántos|\
           cuántas / por qué|que",
    ordinals: &[
        "primero|primera|primer",
        "segundo|segunda",
        "tercero|tercera|tercer",
        "cuarto|cuarta",
        "quinto|quinta",
        "sexto|sexta",
    ],
    first: "primero|primera|primeramente / en primer lugar / antes de|que nada|todo",
    next: "y? luego / y? después / y? después de eso / y? por último|fin / y? al final / y? finalmente / y? \
           entonces|ahí sí? / y? ya",
    subjects: "tú|usted|ustedes|yo|nosotros|uno",
    step:
        "paso|consejo|regla|error|motivo|número|etapa|truco|cosa|punto|parte|razón|detalle|problema|secreto",
    and: "y",
    or: "o|u",
    from: "de|del|desde",
    to: "a|al|hasta",
    changes: "pasó|pasaron|pasa|pasamos|pasé|bajó|bajaron|baja|bajamos|subió|subieron|sube|cayó|cayeron|cae|\
              aumentó|disminuyó|redujo|reduce|creció|saltó|cambió",
    rises: "subió|subieron|sube|subimos|aumentó|aumentaron|creció|crecieron|saltó",
    falls: "bajó|bajaron|baja|bajamos|cayó|cayeron|cae|disminuyó|redujo|reduce",
    becomes: "convierten|convierte|convirtió|convirtieron",
    would: "iba|iban|iría|podría|debería|sería",
    then: "era|eran|costaba|costaban|gastaba|gastaban|pagaba|pagaban|tardaba|tardaban|estaba|tenía|tenían|\
           antes|llevaba|hacía|cobraba|acabó|acabaron",
    was: &["aba", "aban", "ía", "ían", "aron", "ieron"],
    within: "en|cada|por|durante|después|dentro",
    now: "ahora|hoy|actualmente|quedó|quedaron|pasó",
    against: "contra|versus|vs|comparado",
    about: "unos|unas|como|casi|cerca|aproximadamente|tipo",
    limits: "como máximo|mínimo|mucho / máximo|mínimo de? / al|por lo? menos / hasta",
    bounds: "más o menos / menos|más de|del|que / menos|más / ni el? / casi el? / no? llega|pasa|llegó|pasó \
             a|al|de|del / debajo|encima|arriba|abajo|cerca de|del / no más|menos de|del|que / sin / cada",
    more: "menos|más / de menos|más / abajo|arriba|atrás|extra",
    added: "más|menos|otros|otras|otro|otra|extra",
    wanted: "falta|faltan|faltaban|necesito|necesita|necesitamos|necesitan|quiero|quiere|queremos|meta|\
             objetivo|límite|máximo|mínimo",
    pays: "pag|cost|cuest|gast|cobr|invert|inviert",
    earns: "gan|factur|vend|recib|sobr",
    owes: "debía|debíamos|debo|debemos|perdía|perdíamos|perdí|perdimos|pierdo",
    between: "entre|de",
    through: "a|y|hasta",
    out_of: "de|en|por cada",
    worth: "suma|sumando|diferencia|resultado|riesgo|solo|sólo|precio|apenas|total|ahorro|ahorrar|ahorras|\
            ahorran|ahorré|ganancia|pérdida|gana|ganar|ganó|pierde|perder|perdió|cuesta|costó|sobra|sobró|\
            cobró|gastaba|gasta|gastó|doble|triple|mitad|nunca|redujo|aumentó|creció|necesita|necesitas|\
            tarda|tardó|lleva|vale|máximo|mínimo|ningún|ninguno|ninguna|récord|garantía|obligatorio|gratis",
    money: "pesos|peso|dólares|dólar|euros|euro|centavos|céntimos",
    costs: "",
    currency: "",
    cents: "centavos|centavo|céntimos|céntimo",
    times: "veces",
    time: "milisegundos|segundos|segundo|minutos|minuto|horas|hora|días|día|semanas|semana|meses|mes|años|\
           año|noches",
    months: "enero|febrero|marzo|abril|mayo|junio|julio|agosto|septiembre|octubre|noviembre|diciembre",
    numbered: "versión|página|sala|línea|columna|puerta|número|capítulo|clase|pregunta|ejercicio|artículo|\
               ley|las|día|departamento|calle|año|en|desde|diapositiva|lista|unidad|módulo|nivel|grupo|\
               computadora|área|canal|paso|parte|figura|tabla|anexo|zoom|tamaño|fila|celda|piso|ruta",
    units: &[
        ("dos", 2),
        ("tres|trés", 3),
        ("cuatro", 4),
        ("cinco", 5),
        ("seis|séis", 6),
        ("siete", 7),
        ("ocho", 8),
        ("nueve", 9),
        ("diez", 10),
        ("once", 11),
        ("doce", 12),
        ("trece", 13),
        ("catorce", 14),
        ("quince", 15),
        ("dieciséis", 16),
        ("diecisiete", 17),
        ("dieciocho", 18),
        ("diecinueve", 19),
        ("veinte", 20),
        ("treinta", 30),
        ("cuarenta", 40),
        ("cincuenta", 50),
        ("sesenta", 60),
        ("setenta", 70),
        ("ochenta", 80),
        ("noventa", 90),
        ("cien|ciento", 100),
        ("doscientos|doscientas", 200),
        ("trescientos|trescientas", 300),
        ("cuatrocientos|cuatrocientas", 400),
        ("quinientos|quinientas", 500),
        ("seiscientos|seiscientas", 600),
        ("setecientos|setecientas", 700),
        ("ochocientos|ochocientas", 800),
        ("novecientos|novecientas", 900),
    ],
    one: "un|una|uno|ún",
    zero: "cero",
    point: "coma|punto",
    half: "medio|media",
    some: "pico|tantos|tantas|pocos|pocas|algo|algunos",
    minus: "menos",
};
