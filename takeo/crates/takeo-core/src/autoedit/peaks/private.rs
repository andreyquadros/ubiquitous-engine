//! What nobody wants in big letters: a password, the code that has just arrived, the number of a card or of a
//! document. Whoever records may not even notice that they said it, and a highlight would hold it in front of
//! everybody. Here a doubt is enough to leave it out: in the captions it goes by, and they can be corrected.

use super::words::{Sentence, Stop, Tok};
use crate::time::TimeRange;
use std::ops::Range;

// All the languages together: people say "o password" and "el login".

/// Opens something, whatever it is made of.
const SECRET: &str =
    "senha|senhas|password|passwords|passcode|passphrase|contraseña|contraseñas|pin|cvv|cvc|login";
/// Followed by a long number, it is the one of somebody.
const NAMES: &str = "cpf|cnpj|rg|cnh|ssn|dni|nie|nif|nit|rfc|curp|cuit|rut|documento|document|passaporte|\
                     passport|pasaporte|license|licence|licencia|habilitação|security|matrícula|matricula|protocolo|cartão|card|tarjeta|conta|\
                     account|cuenta|agência|agencia|iban|pix|chave|key|clave|código|code|codigo|token|otp|\
                     id|identidade|identidad|identity|cédula|cedula|carteira|carnet|carné|cuil|ine|\
                     ramal|telefone|phone|teléfono|celular|móvil|whatsapp|zap|cep|zip|cofre|safe|cadeado|\
                     candado|padlock|alarme|alarma|alarm|combinação|combinación|combination";
const IS: &str = "é|is|es|foi|era|was|fue|será|são|son|are";
const ENDS: &str = "termina|terminam|terminado|terminada|acaba|ends|ending|terminan";
/// "O código mudou de 1234 para 5678", "la clave pasó de 1234 a 5678"
const CHANGED: &str =
    "mudou|mudei|mudaram|mudamos|trocou|troquei|trocaram|trocamos|passou|virou|ficou|changed|\
                       went|became|pasó|cambió|cambié|cambiaron|cambiamos|quedó";
/// From the digits back to what they are: "7 3 9 1, e essa é a senha".
const THAT: &str = "e|and|y|que|which|that|this|it|essa|esse|esta|este|isso|esa|ese|eso|aí|aqui|só";
/// Before a number that is asked for: "digita aí 482190".
const TYPES: &str = "digita|digite|digitem|digitar|type|enter|dial|disca|disque|marca|marque|teclea|teclee|\
                     tecleen|escribe|escriba|escriban|ingresa|ingrese|ingresen";
/// What follows digits that count nothing: "coloca 7391 no campo da senha", "1234 to 5678, the password".
const LINKS: &str =
    "a|o|the|la|el|minha|meu|nossa|nosso|my|our|mi|nuestra|nuestro|que|which|that|this|essa|esse|\
                     esta|este|esa|ese|como|as|in|no|na|en|for|para|pra|to|de|da|do|del|e|and|y|mas|but|pero|ou|\
                     or";
/// Seven digits after one of these are a phone.
const CALLS: &str = "call|text|ring|liga|ligue|liguem|ligar|chama|chame|llama|llame|llamen|llámame|llámanos|\
                     llamar";
/// These open something when it is said what: "la clave del wifi", "o código do portão".
const KEYS: &str = "clave|claves|chave|key|código|codigo|code|combinação|combinación|combination";
const DOORS: &str = "wifi|cuenta|conta|account|correo|email|gmail|red|rede|network|usuario|usuário|user|\
                     acceso|acesso|access|tarjeta|cartão|card|computadora|computador|computer|celular|\
                     servidor|server|router|roteador|modem|cofre|safe|alarme|alarma|alarm|puerta|porta|door|\
                     portão|gate|instagram|facebook";
/// And these too, though there "the code" is what somebody wrote.
const PROGRAMS: &str = "sistema|system|app|aplicativo|banco|bank|programa";
/// What comes after "is" when somebody explains, and not when they spell.
const EXPLAINS: &str =
    "a|o|os|as|the|la|el|los|las|lo|que|to|that|um|uma|un|una|an|não|no|not|muito|muy|very|mais|más|more|de|\
     do|da|del|of|sempre|always|siempre|ter|tener|having|como|how|bem|so|in|em|en";
/// And what is said of one by who does not tell it: "a senha é fraca", "the pin is required".
const DESCRIBES: &str =
    "fraca|fracas|forte|fortes|obrigatória|obrigatório|opcional|segura|seguro|insegura|única|único|secreta|\
     secreto|pessoal|temporária|importante|essencial|longa|curta|igual|iguais|diferente|diferentes|nova|\
     velha|antiga|simples|fácil|difícil|rápido|rápida|sensível|válida|inválida|correta|errada|certa|boa|\
     ruim|sua|seu|minha|meu|só|algo|quem|onde|quando|para|pra|pro|por|porque|se|weak|strong|required|\
     optional|safe|secure|unique|secret|personal|temporary|important|essential|long|short|different|new|old|\
     simple|easy|hard|sensitive|case|valid|invalid|correct|wrong|right|good|bad|your|yours|my|mine|what|\
     where|when|who|something|only|just|too|at|on|for|from|if|because|between|with|débil|fuerte|\
     obligatoria|obligatorio|temporal|esencial|larga|corta|nueva|vieja|sencilla|sencillo|correcta|\
     incorrecta|buena|mala|tu|su|mi|quien|donde|cuando|solo|sólo|si";
const DONE: [&str; 5] = ["ada", "ado", "ida", "ido", "ed"];
/// In Spanish it is also what everything depends on: "la clave es la constancia", "la clave es practicar".
const CLAVE: &str = "clave|claves";
const ABSTRACT: [&str; 14] = [
    "ar", "er", "ir", "arse", "erse", "irse", "cia", "dad", "ción", "sión", "tud", "anza", "ismo", "ina",
];
/// With these three digits are enough.
const CHECKS: &str =
    "segurança|security|seguridad|verificação|verification|verificación|confirmação|confirmation|\
     confirmación|acesso|access|acceso";
/// As many digits as a phone, a card or a document has. A year and an hour have fewer.
const LONG: usize = 8;
/// Between the name of a number and the number.
const SMALL: &str =
    "o|a|the|el|la|número|number|num|n|nº|my|meu|minha|mi|tu|your|seu|sua|su|esse|este|essa|esta|this|aqui|\
     assim|do|da|de|del|of|cliente|sistema";
/// After a number that counts something.
const UNITS: &str = "reais|real|dólares|dólar|dollars|dollar|bucks|euros|euro|pesos|peso|mil|milhão|milhões|\
                     thousand|million|billion|bilhões|bilhão|millón|millones|por|per|horas|hora|hours|hour|\
                     dias|dia|days|day|días|día|semanas|semana|weeks|week|meses|mês|months|month|mes|anos|\
                     ano|years|year|años|año|minutos|minuto|minutes|minute|segundos|segundo|seconds|second|\
                     vezes|times|veces|linhas|lines|líneas|pessoas|people|personas|clientes|customers|\
                     usuários|users|usuarios|caracteres|characters|dígitos|digits|bits|bytes|kb|mb|gb|ms|\
                     pixels|px";
/// After "por", when it counts nothing.
const BY: &str = "favor|mensagem|mensaje|message|sms|email|mail|correo|whatsapp|zap|telefone|teléfono";
/// A number as large as the one of a document, said in one go.
const BIG: &str = "mil|milhão|milhões|thousand|million|millón|millones";
const WORDS: &str =
    "mil|milhão|milhões|thousand|million|millón|millones|e|y|and|um|uno|un|one|dois|dos|two|três|tres|three|\
     quatro|cuatro|four|cinco|five|seis|six|sete|siete|seven|oito|ocho|eight|nove|nueve|nine|dez|diez|ten|\
     onze|once|eleven|doze|doce|twelve|treze|trece|thirteen|catorze|quatorze|catorce|fourteen|quinze|quince|\
     fifteen|dezesseis|dieciséis|sixteen|dezessete|diecisiete|seventeen|dezoito|dieciocho|eighteen|dezenove|\
     diecinueve|nineteen|vinte|veinte|twenty|trinta|treinta|thirty|quarenta|cuarenta|forty|cinquenta|\
     cincuenta|fifty|sessenta|sesenta|sixty|setenta|seventy|oitenta|ochenta|eighty|noventa|ninety|cem|cento|\
     cien|ciento|hundred|duzentos|doscientos|trezentos|trescientos|quatrocentos|cuatrocientos|quinhentos|\
     quinientos|seiscentos|seiscientos|setecentos|setecientos|oitocentos|ochocientos|novecentos|novecientos|\
     veintiuno|veintidós|veintitrés|veinticuatro|veinticinco|veintiséis|veintisiete|veintiocho|veintinueve";
/// How the digits of a number are said one by one.
const DIGITS: &str =
    "zero|cero|oh|um|uno|one|dois|dos|two|três|tres|three|quatro|cuatro|four|cinco|five|seis|six|meia|sete|\
     siete|seven|oito|ocho|eight|nove|nueve|nine";

fn is(word: &str, list: &str) -> bool {
    list.split('|').any(|w| w == word)
}

/// Whether a text tells one of these. In any language that the finder knows.
pub fn tells_a_secret(text: &str) -> bool {
    let words: Vec<Tok> = text.split_whitespace().map(Tok::written).collect();
    told(&words.iter().collect::<Vec<_>>())
}

/// Which of the sentences of a video tell one of these: one may ask for it, and the next one answer.
pub fn tell_secrets(all: &[String]) -> Vec<bool> {
    let words: Vec<Vec<Tok>> = all
        .iter()
        .map(|s| s.split_whitespace().map(Tok::written).collect())
        .collect();
    hidden(&words.iter().map(|w| w.iter().collect()).collect::<Vec<_>>())
}
/// When something that must not be shown is said in the video.
pub fn secrets(all: &[Sentence]) -> Vec<TimeRange> {
    let whole: Vec<Vec<&Tok>> = all.iter().map(|s| s.words.clone()).collect();
    let mut hide = hidden(&whole);
    // "Minha senha é girassol | quarenta e dois": it was all said before the silence, and it is of the whole.
    let of = |(i, s): (usize, &Vec<&'_ Tok>)| vec![i; s.chunk_by(|a, b| a.part == b.part).count()];
    let of = whole.iter().enumerate().flat_map(of);
    let parts = whole.iter().flat_map(|s| s.chunk_by(|a, b| a.part == b.part));
    let parts: Vec<Vec<&Tok>> = parts.map(<[_]>::to_vec).collect();
    for (i, part) in of.zip(hidden(&parts)) {
        hide[i] |= part;
    }
    let time = |s: &Sentence| {
        Some(TimeRange::new(
            s.words.first()?.out.start,
            s.words.last()?.out.end,
        ))
    };
    all.iter()
        .zip(hide)
        .filter(|x| x.1)
        .filter_map(|x| time(x.0))
        .collect()
}

fn hidden(all: &[Vec<&Tok>]) -> Vec<bool> {
    let alone: Vec<bool> = all.iter().map(|w| told(w)).collect();
    let mut hidden = alone.clone();
    for (i, two) in all.windows(2).enumerate() {
        let (s, n) = (&two[0], &two[1]);
        let question = s.last().is_some_and(|t| t.stop == Stop::Question);
        let any = |list: &str| s.iter().any(|t| is(&t.key, list));
        let asked = question && (any(SECRET) || any(KEYS) && any(DOORS));
        // "Qual é a senha? Girassol." and "A senha é essa. 4 8 2 1.", "qual é a senha? Girassol, e o plano…"
        let first = n.iter().position(|t| t.stop.is_some()).unwrap_or(n.len());
        let short = n.len() <= 4 || asked && first < 4;
        let short = short || codes(n).first().is_some_and(|c| c.0.start == 0);
        // "Não esqueçam a senha | girassol azul", but not "digita a senha | e clica em entrar".
        let of = |t: &Tok| [EXPLAINS, DESCRIBES, LINKS].iter().any(|l| is(&t.key, l));
        let goes_on = |t: &&Tok| t.text.starts_with(char::is_lowercase) && !of(t);
        let named = s.last().is_some_and(|t| is(&t.key, SECRET)) && n.first().is_some_and(goes_on);
        let both: Vec<&Tok> = s.iter().chain(n).copied().collect();
        if (alone[i] || asked) && short || named || !alone[i] && !alone[i + 1] && told(&both) {
            (hidden[i], hidden[i + 1]) = (true, true);
        }
    }
    hidden
}

fn told(w: &[&Tok]) -> bool {
    const NEAR: usize = 8;
    let any = |r: Range<usize>, list: &str| w[r].iter().any(|t| is(&t.key, list));
    let same_sentence = |r: Range<usize>| w[r].iter().all(|t| !matches!(t.stop, Stop::End | Stop::Question));
    // "O código que chegou foi o 482 190", "CPF número 123…"
    let named = |at: usize| {
        let first = at.saturating_sub(NEAR);
        let mut i = at;
        // "Meu passaporte é FZ 123456", "mi RFC es GOMA 800101 AB1"
        let letters = |t: &Tok| t.text.chars().count() <= 4 && t.text.chars().all(char::is_uppercase);
        let small = |t: &Tok| is(&t.key, SMALL) || letters(t) && !is(&t.key, NAMES) && !is(&t.key, IS);
        while i > first && at - i < 3 && small(w[i - 1]) {
            i -= 1;
        }
        // "Tem o número FZ 123456", "termina com 4821", "ends in 4821"
        let before = |n: usize, list: &str| i >= n && is(&w[i - n].key, list);
        let ends = before(1, "em|com|en|in|with|con") && before(2, ENDS);
        let verb = before(1, IS) || ends || i < at && before(1, "tem|has|tiene");
        let changed = before(1, CHANGED) || before(1, "from|to|para|pra") && before(2, CHANGED);
        // "O código de verificação 482190"
        let checks = before(1, CHECKS) || changed;
        before(1, NAMES) || verb && any(first..i, NAMES) || checks && any(first..i, KEYS)
    };
    for (at, digits) in codes(w) {
        let before = at.start.saturating_sub(NEAR)..at.start;
        // "A senha é o gato azul 42", "eu uso a senha girassol 42"
        let secret = before.clone().rev().find(|i| is(&w[*i].key, SECRET));
        let last = at.end == w.len() || w[at.end - 1].stop.is_some();
        let spelt = |i: usize| any(i..at.start, IS) || last && at.start - i <= 3;
        let least = if secret.is_some_and(spelt) { 2 } else { 3 };
        if digits >= least && secret.is_some() || long(&w[at.clone()]) {
            return true;
        }
        // "482 190 é o código", "4 5 6 1, que é a senha do cofre"
        let that = w[at.end..].iter().take_while(|t| is(&t.key, THAT)).count().min(3);
        let then = w
            .get(at.end + that)
            .is_some_and(|t| is(&t.key, IS) || is(&t.key, "thats|its"));
        let after = at.end + that..(at.end + that + 4).min(w.len());
        let names = if that == 0 { NAMES } else { KEYS };
        // "Coloca 7391 no campo da senha", but not "em 2019, a senha era a mesma" nor "1500 alunos usam a mesma
        // senha".
        let years = w[at.clone()].iter().all(|t| year(&t.text));
        let links = w.get(at.end).is_some_and(|t| is(&t.key, LINKS)) && !years;
        let mut near = at.end..(at.end + 6).min(w.len());
        let beside = links && near.any(|i| is(&w[i].key, SECRET) && same_sentence(at.end - 1..i));
        let least = if any(before.clone(), CHECKS) { 3 } else { 4 };
        let phone = digits >= 7 && any(before.clone(), CALLS) || digits >= 6 && any(before.clone(), TYPES);
        if digits >= least && named(at.start)
            || phone
            || digits >= 3 && (beside || then && (any(after.clone(), names) || any(after, SECRET)))
        {
            return true;
        }
    }
    // "Mi DNI es treinta y dos millones ciento cuarenta mil…", "o CPF é 123 milhões 456 mil 789"
    let whole = |i: usize| {
        let of = |t: &&&Tok| is(&t.key, WORDS) || t.is_number();
        let n = w[i..].iter().take_while(of).count();
        let big = w[i..i + n].iter().any(|t| is(&t.key, BIG));
        let counts = w
            .get(i + n)
            .is_some_and(|t| is(&t.key, UNITS) || is(&t.key, "de"));
        n > 2 && big && !counts
    };
    if (1..w.len()).any(|i| whole(i) && named(i)) {
        return true;
    }
    // "O código é B7K9X2", "the token ghp12ab34cd"
    let coded = |t: &Tok, least: usize| {
        let digits = t.key.chars().filter(char::is_ascii_digit).count();
        digits >= least && t.key.chars().count() >= 2 * least && t.key.contains(char::is_alphabetic)
    };
    let is_it = |i: usize| i > 0 && is(&w[i - 1].key, IS);
    if (0..w.len()).any(|i| coded(w[i], 2) && named(i) || coded(w[i], 3) && is_it(i)) {
        return true;
    }
    // What comes after the verb `j`, however the sentence goes on: "a senha é girassol e vale pra todo mundo".
    let spelt = |j: usize| {
        let done =
            |x: &str| x.chars().count() > 4 && DONE.iter().any(|e| x.trim_end_matches('s').ends_with(e));
        let of = |x: &str| is(x, EXPLAINS) || is(x, DESCRIBES) || done(x);
        w.get(j + 1).is_some_and(|t| !of(&t.key))
    };
    // "La clave del wifi es girasol azul"
    let opens = |i: usize| {
        let near = i + 1..(i + 6).min(w.len());
        let program = !is(&w[i].key, "código|codigo|code") && any(near.clone(), PROGRAMS);
        let of = is(&w[i].key, KEYS) && (any(near, DOORS) || program);
        let verb = (i + 1..(i + 8).min(w.len())).find(|j| of && is(&w[*j].key, IS) && same_sentence(i..*j));
        verb.is_some_and(|j| {
            let end = (j + 1..w.len())
                .find(|k| w[*k].stop != Stop::None)
                .map_or(w.len(), |k| k + 1);
            spelt(j) || (j + 2..=j + 5).contains(&end) && !is(&w[j + 1].key, EXPLAINS)
        })
    };
    // "La clave es girasol azul"
    let password = |i: usize| {
        let verb = (i + 1..(i + 3).min(w.len())).find(|j| is(&w[*j].key, IS) && same_sentence(i..*j));
        let what = verb.and_then(|j| Some(&w.get(j + 1)?.key));
        what.is_some_and(|x| !is(x, EXPLAINS) && !ABSTRACT.iter().any(|e| x.ends_with(e)))
    };
    if (0..w.len()).any(|i| is(&w[i].key, CLAVE) && password(i)) {
        return true;
    }
    if (0..w.len()).any(opens) {
        return true;
    }
    // "A senha do sistema é girassol", "login: admin"
    (0..w.len()).filter(|i| is(&w[*i].key, SECRET)).any(|i| {
        let mixed = |t: &&Tok| t.is_number() && t.text.contains(char::is_alphabetic);
        if w[i + 1..(i + 1 + NEAR).min(w.len())].iter().any(mixed) {
            return true;
        }
        let verb = (i + 1..(i + 5).min(w.len())).find(|j| is(&w[*j].key, IS) && same_sentence(i..*j));
        let colon = (i..(i + 4).min(w.len())).find(|j| w[*j].colon && same_sentence(i..*j));
        verb.or(colon).is_some_and(|j| {
            let end = (j + 1..w.len())
                .find(|k| w[*k].stop != Stop::None)
                .map_or(w.len(), |k| k + 1);
            let short = (j + 2..=j + 4).contains(&end);
            verb.is_some_and(spelt) || short && (verb.is_some() || !is(&w[j + 1].key, EXPLAINS))
        })
    })
}

fn year(t: &str) -> bool {
    let t = t.trim_end_matches([',', '.']);
    t.len() == 4 && (t.starts_with("19") || t.starts_with("20"))
}
/// Whether digits in a row can only be the number of something, whatever is said around them: a phone, a card, a
/// document. Not a date, some years or a large amount.
fn long(run: &[&Tok]) -> bool {
    let date = |t: &str| {
        let parts: Vec<usize> = t.split(['/', '-', '.']).map(str::len).collect();
        matches!(parts[..], [1 | 2, 1 | 2, 2 | 4] | [4, 1 | 2, 1 | 2])
    };
    let amount = |t: &str| {
        let mut parts = t.split(['.', ',']);
        let first = parts.next().map_or(0, str::len);
        t.ends_with("000")
            || t.contains(['.', ',']) && (1..=3).contains(&first) && parts.all(|p| p.len() == 3)
    };
    let digits = |t: &Tok| match t.text.chars().filter(char::is_ascii_digit).count() {
        0 => 1,
        n => n,
    };
    run.split_inclusive(|t| t.stop.is_some()).any(|part| {
        let counts = part
            .iter()
            .all(|t| year(&t.text) || date(&t.text) || amount(&t.text));
        !counts && part.iter().map(|t| digits(t)).sum::<usize>() >= LONG
    })
}
/// Digits that are read one after the other and count nothing, and how many of them there are.
fn codes(w: &[&Tok]) -> Vec<(Range<usize>, usize)> {
    let digits = |t: &Tok| {
        let plain = t
            .text
            .chars()
            .all(|c| c.is_ascii_digit() || "+.-/,()".contains(c));
        let n = t.text.chars().filter(char::is_ascii_digit).count();
        if n > 0 {
            plain.then_some(n)
        } else {
            is(&t.key, DIGITS).then_some(1)
        }
    };
    let mut v = vec![];
    let mut i = 0;
    while i < w.len() {
        let Some(mut n) = digits(w[i]) else {
            i += 1;
            continue;
        };
        let start = i;
        i += 1;
        while w[i - 1].stop != Stop::End {
            // "7, 3, 9 e 1"
            let one = |i: usize| w.get(i).is_some_and(|t| digits(t) == Some(1));
            let and = one(i - 1) && one(i + 1) && is(&w[i].key, "e|and|y");
            let Some(more) = w.get(i + usize::from(and)).and_then(|t| digits(t)) else {
                break;
            };
            n += more;
            i += 1 + usize::from(and);
        }
        // Not "482 190 por favor", "482190 por mensagem" nor "12345678 dias".
        let by = w.get(i + 1).is_some_and(|t| is(&t.key, BY));
        let of = |t: &&&Tok| w[i - 1].stop == Stop::None && is(&t.key, UNITS) && !by;
        if w.get(i).filter(of).is_none() || long(&w[start..i]) {
            v.push((start..i, n));
        }
    }
    v
}
