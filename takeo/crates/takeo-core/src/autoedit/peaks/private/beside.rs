//! What is said beside the name of something that opens: right after it, before it, or put where it goes.

use super::known::{describes, is, is_known, is_small, is_thing, is_verb, FIELDS};
use super::lists::*;
use super::{Number, Of, Said};
use crate::autoedit::peaks::lexicon::takes;
use std::ops::Range;

/// How the words after the name of something that opens are read.
struct Zone {
    /// Right after it comes what it is.
    strict: bool,
    /// Whatever nobody says of a password is taken for it, wherever it comes.
    far: bool,
    /// "The password's dragonfly"
    is_it: bool,
    /// People speak of it for other reasons too: "o código não é arte".
    soft: bool,
    /// Nothing else is said of it: "la clave del portón".
    opens: bool,
    /// Of whoever speaks: "my password is something in the way".
    ours: bool,
    /// "La clave de la puerta", "dile a Juan que la clave es…"
    place: bool,
}
/// What people say between two things, and nobody tells a password with: "digite a senha. Prontinho. Até a
/// próxima aula."
fn is_chat(k: &[&str]) -> bool {
    const ALL: &str =
        "tudo|todo|all|everything|its? pronto|prontinho|perfeito|perfeita|maravilha|beleza|ótimo|lindo|linda|\
         show|legal|incrível|fácil|facinho|rapidinho|carregando|valeu|ufa|pergunta|perguntem|listo|lista|\
         perfecto|genial|facilísimo|cargando|buenísimo|pregunta|pregunten|perfect|great|awesome|beautiful|\
         nice|wonderful|cool|loading|phew demais|mesmo|viu|né|pessoal|gente|right|guys|everyone|chicos? / \
         bem|muito|super|pretty|really|very|muy|so fácil|simples|rápido|rapidinho|importante|legal|simple|\
         easy|quick|important|sencillo / easy peasy / certificado|conexão|conexión válido|válida|seguro|\
         segura / valid|secure certificate|connection / just|só ask|perguntar";
    const BEGINS: &str =
        "até|hasta a|o|à|la|el? próxima|próximo|logo|mais|já|luego|pronto|mañana|amanhã / see you|ya / tchau|\
         chao|bye / obrigado|obrigada|thanks|gracias por|pela|pelo|for / thank you / bemvindo|bemvindos|\
         bemvinda|welcome|bienvenido|bienvenidos / ya? estamos|entramos|were dentro|in|inside / qualquer|any|\
         cualquier dúvida|pergunta|question|questions|duda|pregunta / se inscreve|inscreva|inscrevam / \
         comenta|comentem|comenten aqui|aí|aquí|abajo / deixa|deja|leave o|seu|tu|a|your|un like|comentário|\
         comentario|comment / like and subscribe / suscríbete / subscribe to / sem|sin complicação|mistério|\
         problema|complicaciones|misterio / no big|problem|worries / que|qué|what a? alívio|alivio|relief / \
         good|bom|boa|buenos|buenas morning|night|afternoon|evening|dia|tarde|noite|días|tardes|noches / \
         agora|ahora|now a|la|the parte|part / presta|preste|prestem|pay|mucha|muita atenção|atención|\
         attention";
    takes(ALL, k) == Some(k.len()) || takes(BEGINS, k).is_some()
}

impl Said<'_> {
    pub(super) fn is_other(&self, i: usize) -> bool {
        self.has(i.saturating_sub(1)..(i + 3).min(self.end(i)), OTHER)
    }
    /// "Pra entrar", "clica em entrar": somewhere that not everybody can enter.
    pub(super) fn enters(&self) -> bool {
        let clicks = |i: usize| {
            self.is(i, LOGIN) && self.has(i.saturating_sub(4)..i, CLICKS)
                || self.key(i) == "enter" && (self.has(0..i, PUTS) || self.has(0..i, TYPES))
        };
        let to =
            |i: usize| self.is(i, "entrar|logar|acessar|acceder|enter") && self.before(i, 1, "pra|para|to");
        // "Solo pones luna llena y entras"
        let in_it = |i: usize| {
            self.is(i, ENTERS) && self.stops(i) && self.has(i.saturating_sub(2).max(self.start(i))..i, AND)
        };
        // "Para recuperar la cuenta"
        let back = |i: usize| {
            self.is(i, "recuperar|recover")
                && self.has(i..i + 4, "conta|cuenta|account|wallet|carteira|billetera")
        };
        (0..self.len()).any(|i| clicks(i) || to(i) || in_it(i) || back(i) || self.is_entrance(i))
    }
    /// "Log in", "inicio sesión", "la red de invitados", "the wifi": where only who knows something comes in.
    pub(super) fn is_entrance(&self, i: usize) -> bool {
        let logs = self.is(i, "log|logs|logged|logging|sign|signs|signed|signing") && self.is(i + 1, "in")
            || self.key(i) == "get"
                && self.is(i + 1, "in")
                && self.before(i, 1, "to")
                && (self.stops(i + 1) || self.is(i + 2, "you|we|i|just"))
            || self.is(i, "iniciar|inicio|inicias|iniciamos|inicia|inicie") && self.key(i + 1) == "sesión";
        let net = self.is(i, "rede|red|network|internet")
            && !(self.key(i) == "red" && self.english)
            && !self.is(i + 1, "social|sociais|sociales")
            && !self.before(i, 1, "social|sem|without|sin|no")
            && !(self.key(i) == "internet" && self.before(i, 1, "de|for"));
        logs || net
    }
    /// Whether word `i` is something that opens what is said beside it: "o código do portão", "minha chave".
    pub(super) fn is_open(&self, i: usize) -> bool {
        let (from, to) = (i.saturating_sub(2).max(self.start(i)), self.end(i));
        const BEFORE: &str =
            "door|gate|room|gym|wifi|network|entry|access|alarm|garage|building|house|apartment|elevator|\
             lock|bike|locker";
        const WHICH: &str =
            "secret|private|master|api|product|access|license|licence|encryption|recovery|activation|\
             security|pix|client|shared";

        let doors = || {
            self.has(i + 1..to, DOORS)
                || self.has(i + 1..to, DEVICES)
                || self.has(from..i, DEVICES)
                || self.before(i, 1, BEFORE)
        };
        let whose = || self.before(i, 1, "mi|nuestra|minha|nossa|my|our");
        let asked = || {
            let near = i.saturating_sub(4).max(self.start(i))..i;
            self.has(from..i, TYPES)
                || self.has(near.clone(), ENTERS)
                || self.has(near, PUTS)
                || self.has(self.start(i)..i, TELL)
        };
        let named = || {
            self.before(i, 1, WHICH) && !self.is(i + 1, "to|of|for|para|do|da|de|del")
                || self.is(i + 1, "secreta|privada|maestra|mestra|pix|api")
        };
        let key = self.key(i);
        match () {
            _ if self.is_other(i) => false,
            _ if key == "safe" => self.before(i, 1, "the|my|our|wall|home|hotel|a"),
            _ if key == "fuerte" => self.before(i, 1, "caja"),
            _ if is(key, "segredo|secreto|secret|macete|truco") => {
                doors() || self.before(i, 1, "client|app|api|shared")
            }
            _ if is(key, KEYS) => doors() || whose() || asked() || named(),
            _ if is(key, "gate|garage|garagem|garaje|reja|webhook|serial") => true,
            _ if self.is_offered() => false,
            _ => is(key, CODES) && (doors() || asked()),
        }
    }
    /// Any of them, and not one that somebody has: "uma senha", "senhas", "every password".
    fn is_any(&self, i: usize) -> bool {
        let from = self.start(i);
        let mut j = i;
        while j > from && describes(self.key(j - 1)) {
            j -= 1;
        }
        let k = if j > from { self.key(j - 1) } else { "" };
        if self.is_several(i) {
            // "We've got two passwords: summer rain and winter sun"
            let counted = j > from && self.number(j - 1).is_some() && self.w[self.end(i) - 1].colon;
            return !(is(k, THESE) || counted);
        }
        // "A password", but "a senha" is that one.
        let one = k == "a"
            && self.is(
                i,
                "password|passcode|passphrase|pin|login|key|code|token|user|username",
            );
        one || is(k, ANY) && !(j > from && self.is_there(j - 1))
    }
    /// "Conecta aí no wifi": where, and not that there is none.
    fn is_there(&self, i: usize) -> bool {
        let near = i.saturating_sub(5).max(self.start(i))..i;
        self.key(i) == "no" && [ENTERS, PUTS, TYPES].iter().any(|l| self.has(near.clone(), l))
    }
    pub(super) fn is_several(&self, i: usize) -> bool {
        self.key(i).ends_with('s') && !self.w[i].text.contains(['\'', '’'])
    }
    /// The first word after the name of something that opens at word `i`, and after where: "a senha | do wifi
    /// da minha sogra".
    fn after_name(&self, i: usize) -> usize {
        const OF: &str = "de|do|da|dos|das|del|of|for|on|at|no|na|nos|nas|en|in|al|ao|pro|pra|para|to";
        let mut end = i;
        while !self.stops(end) && self.is(end + 1, OF) {
            let mut j = end + 1;
            while !self.stops(j) && (self.is(j + 1, ARTICLES) || self.is(j + 1, WHOSE)) {
                j += 1;
            }
            // "A senha pra entrar", "a senha pra girassol"
            let bare = j == end + 1 && self.is(j, "pra|para|to|al|a");
            if self.stops(j) || bare || self.is(j + 1, IS) {
                break;
            }
            end = j + 1;
            // "La clave del segundo router"
            if self.is(end, ORDER) && !self.stops(end) {
                end += 1;
            }
            while !self.stops(end) && end + 1 < self.len() && self.capital(end + 1) && self.capital(end) {
                end += 1;
            }
        }
        end + 1
    }
    /// Whether word `i` is the name of a password or of something that opens, and what may be it comes after.
    pub(super) fn is_said_after(&self, i: usize) -> bool {
        // "Our wifi password"
        let whose = (self.start(i)..i)
            .rev()
            .find(|k| !(describes(self.key(*k)) || self.is(*k, DEVICES) || self.is(*k, DOORS)));
        let ours = whose.is_some_and(|k| self.is(k, "minha|nossa|my|our|mi|nuestra"));
        let password = self.is(i, PASSWORD)
            || self.is_short_for_it(i)
            || self.is(i, "clave|key|chave") && ours && !self.is(i + 1, "de|del|da|do|para|pra|to|of|for");
        let mine = self.is(i, "minha|meu|mía|mío|nossa") && self.is(i + 1, IS) && self.before(i, 1, ARTICLES)
            || self.is(i, "mine|ours") && self.is(i + 1, IS);
        let soft = self.is(i, CODES) && !self.is_other(i) && !self.is_offered();
        // "El secreto es el nombre de mi perro", but not "o segredo é como um bom casamento".
        let personal = || {
            let r = i + 2..self.end(i);
            let whose = |k: usize| {
                self.is(k, OWN) && !self.is(k, PERSONAL) || self.is(k, WHOSE) && !self.is(k, YOURS)
            };
            self.has(r.start..(r.start + 5).min(r.end), PERSONAL) && r.into_iter().any(whose)
        };
        if self.is(i, KEYS) && !self.stops(i) && self.is(i + 1, IS) && personal() {
            return true;
        }
        let opens = password || mine || soft || self.is(i, CLAVE) || self.is(i, LOCKS) || self.is_open(i);
        let compound = !self.stops(i) && self.is(i + 1, COMPOUND);
        if !opens || compound {
            return false;
        }
        let from = self.start(i);
        let name = i + 1..self.after_name(i);
        let near = i.saturating_sub(4).max(from)..i;
        // "La clave del portón", "the gate code", but not "la clave de un buen candado".
        let one = |k: usize| {
            self.is(k, DEVICES) && !self.has(i..k, "un|una|um|uma|an|good|buen|buena|bom|boa|great")
        };
        let device = !soft && name.clone().any(one) || self.has(i.saturating_sub(2).max(from)..i, DEVICES);
        // "La clave del éxito es la constancia"
        const TODAY: &str = "día|semana|mes|hoy|mañana|clase|sala|reunión|siempre|week|day|today|month";
        let other = |k: usize| self.is(k, DOORS) || self.is(k, TODAY);
        // "Me anotaron la clave en un papelito, dice girasol azul"
        let there = self.is(i + 1, "en|em|no|na|in|on|at");
        if self.is(i, KEYS) && !device && name.len() > 1 && !there && !name.clone().any(other) {
            return (name.end..self.end(i)).any(|k| self.is(k, IS) && self.is_own(k + 1));
        }
        // "Entras con la clave luna llena"
        let cued = [TYPES, ENTERS, PUTS, KEEP, WITH]
            .iter()
            .any(|l| self.has(near.clone(), l));
        let cued = cued && !self.is_any(i) && !self.is_denied(i);
        let who = self.is(i, WHO) && !self.before(i, 1, ARTICLES) && !self.before(i, 1, "de|of|do|cada");
        let yours = self.before(i, 1, YOURS);
        let definite = password && !self.is_any(i) || device && !self.is_several(i);
        // "O maior erro na senha é usar a data de nascimento": it says what the mistake is.
        let about = (from + 1..i).any(|j| {
            let noun = |k: usize| is_thing(self.key(k)) || self.strange(k) || describes(self.key(k));
            self.is(
                j,
                "de|do|da|das|na|no|nas|em|com|of|on|in|with|del|en|con|sobre|about|para|pra|for",
            ) && noun(j - 1)
        });
        let short = self.w[i].text.contains(['\'', '’']);
        let zone = Zone {
            strict: definite
                || cued && name.is_empty() && !self.is(i, LOCKS)
                || who
                || short
                || self.key(i) == "alias" && !self.is(i + 1, "de|del|do"),
            far: definite && !about && !yours,
            is_it: short,
            soft: self.is(
                i,
                "código|códigos|codigo|code|codes|acesso|access|gate|safe|teclado|license|licencia",
            ) && !device
                && !self.is_open(i),
            opens: password || device || mine,
            ours: self.is(i, PASSWORD) && ours,
            place: name.clone().any(|k| self.is(k, PLACES)) || self.has(from..i, TELL),
        };
        let told = definite && !yours || cued || self.is(i, WHO) && (who || self.stops(i));
        let told = told || password && !self.is_several(i) && !yours;
        self.is_its_piece(i, zone) || self.is_in_a_later_piece(i, told, definite && !about, device)
    }
    /// "Nunca escreva a senha", but not "não esquece a senha".
    fn is_denied(&self, i: usize) -> bool {
        let from = i.saturating_sub(4).max(self.start(i));
        (from..i).any(|j| self.is(j, NOT) && !self.has(j + 1..(j + 3).min(i), FORGET) && !self.is_there(j))
    }

    /// In the words after the name, up to a comma: "a senha do wifi é girassol", "the password tiger lily".
    fn is_its_piece(&self, i: usize, z: Zone) -> bool {
        let end = self.end(i);
        let mut j = self.after_name(i);
        let (mut strict, mut is_it) = (z.strict && !self.is(j.wrapping_sub(1), IS), z.is_it);
        let far = z.far;
        let rule = (i..end).any(|k| {
            self.is(k, NOT) && self.is(k + 1, MAY)
                || self.is(k, "cannot|cant|shouldnt|mustnt|nunca|never|jamais")
        });
        // "La clave que me dieron es…", "la clave para entrar es…": only what it is counts.
        let mut waits = false;
        while j < end {
            let key = self.key(j);
            let no = is_it && self.has(j.saturating_sub(3)..j, NOT);
            if let Some(n) = self.number(j).filter(|n| n.at.start == j) {
                // "A senha é três porquinhos", "a senha 4821"
                let noun = n.of == Of::Things
                    && !z.soft
                    && n.at.end < end
                    && !is_known(self.key(n.at.end))
                    && n.digits.len() < 3;
                // "The door code is 4,482"
                let plain =
                    n.grouped || n.plain && is_it && self.counted(&self.numbers, n.at.end) == Of::Nothing;
                let told = matches!(n.of, Of::Nothing | Of::Unknown) || noun || n.of == Of::Amount && plain;
                // "A senha é 10k", but not "a senha é 10x mais forte"
                let unit =
                    key.ends_with(char::is_alphabetic) && key.starts_with(|c: char| c.is_ascii_digit());
                let told = told || unit && is_it && self.stops(j) || self.is_a_row(n);
                let long = n.digits.len() > 1 || is_it;
                if strict && told && !waits && (noun || long && !self.is(j, ALONE)) {
                    return true;
                }
                let counts = n.of == Of::Things && !self.stops(n.at.end - 1);
                j = n.at.end + usize::from(counts);
                strict = false;
                continue;
            }
            let turned = self.is(j, INTO) && self.has(j.saturating_sub(8).max(self.start(i))..j, TURNED);
            if is(key, IS) || is(key, BECOMES) || turned && (z.opens || !is_verb(self.key(j + 1))) {
                // "La clave que uso es", but not "la senha mudou e o problema é".
                (strict, is_it, waits) = (true, true, false);
            } else if is(key, "va|vai|vamos|vão|will|to")
                && (self.is(j + 1, "ser|be") || self.is(j + 2, "ser"))
            {
                // "Tu contraseña va a ser tortuga verde"
                j += if self.is(j + 1, "ser|be") { 2 } else { 3 };
                (strict, is_it, waits) = (true, true, false);
                continue;
            } else if is(key, BUT) && !(key == "se" && self.is_spanish(j)) || is(key, AND) && !self.goes_on(j)
            {
                return false;
            } else if is(key, "pra|para|to|que|that|which|where|onde|donde") && !is_it && self.verb_follows(j)
            {
                (waits, strict) = (true, false);
            } else if waits || strict && is(key, STILL) {
            } else if strict {
                if z.ours && is_it && !self.says_how(j) {
                    return true;
                }
                let known = is_small(key) || describes(key) || is_verb(key);
                // "Your password on a sticky note", "a senha não é segurança", "the code is reviewed"
                let known = known || (no || !is_it && j > i + 1) && is_known(key);
                let known = known
                    || z.soft
                        && (no
                            || ["ed", "ado", "ada", "ido", "ida"]
                                .iter()
                                .any(|e| key.ends_with(e)));
                if !known && !(rule && is(key, FIELDS)) && !self.depends(i, j) && key != self.key(i) {
                    return true;
                }
                if z.place
                    && is_it
                    && (is(key, ARTICLES) || self.is(j, ALONE))
                    && self.is_odd(j + 1)
                    && !self.is_an_act(j + 1)
                    && !self.stops(j)
                {
                    return true;
                }
                let own = is_it && self.is(i, CLAVE) || z.opens;
                if own && (is(key, ARTICLES) || is(key, WHOSE)) && self.is_own(j + 1) && !rule {
                    return true;
                }
                strict = false;
            } else if far && !is_known(key) && !is(key, PASSWORD) && !(rule && is(key, FIELDS)) {
                return true;
            }
            j += 1;
        }
        false
    }
    /// Whether the "se" at word `j` is the one of a Spanish verb, and not an "if" in Portuguese.
    fn is_spanish(&self, j: usize) -> bool {
        j > 0
            && !self.stops(j - 1)
            && !self.is(j + 1, "você|vc|eu|ele|ela|a|o|as|os|for|não|um|uma|alguém|der")
    }
    /// Whether the words from `j` on say how the password is, and not what: "muito fácil de adivinhar",
    /// "trocada todo mês", "on a sticky note", "a mesma de sempre".
    fn says_how(&self, j: usize) -> bool {
        const MORE: &str =
            "muito|muita|muy|very|so|too|bem|bien|super|mais|more|más|tão|tan|bastante|pretty|quite|meio|\
             less|menos|a|o|la|el|the|um|uma|un|una|an|pelo|al|as";
        const WHERE: &str = "in|on|at|em|en|na|nos|nas|com|con|with|without|sem|sin|for|para|pra|de|from|by|\
                             por|than|que|como|like|under|inside|dentro|debajo|debaixo|embaixo|atrás|and|e|y|\
                             or|ou|but|mas|pero|enough|demais|there|here|aqui|aí|aquí|ahí|again|anymore|now|\
                             agora|ahora|too|everywhere|todo|toda|cada|every|because|porque";
        let end = self.end(j);
        let k = (j..end).find(|k| !self.is(*k, MORE)).unwrap_or(end);
        if k == end || self.is(j, WHERE) || self.is(k, "mesma|misma|same|mesmo|mismo") {
            return true;
        }
        let last = self.stops(k) || self.is(k + 1, WHERE);
        let how = |k: usize| describes(self.key(k)) || is_verb(self.key(k));
        how(k) && (last || how(k + 1) || describes(self.key(k)) && self.is(k + 1, ALL_OF))
            || k > j && is_thing(self.key(k)) && last
            || self.is(k, "something|algo") && how(k + 1)
    }
    /// "La clave es el cumpleaños de mi mamá": somebody's own. But not "el nombre del archivo".
    fn is_own(&self, j: usize) -> bool {
        let personal = (j..(j + 4).min(self.end(j))).find(|k| self.is(*k, PERSONAL));
        personal.is_some_and(|k| {
            self.stops(k)
                || self.is(k + 1, IS)
                || self.has(k..self.end(k), OWN)
                || self.has(k..self.end(k), WHOSE)
                // "El cumpleaños de Lucía"
                || self.is(k + 1, "de|da|do|of") && k + 2 < self.len() && self.capital(k + 2)
        })
    }
    /// "A senha é forte e fácil", "a senha do wifi e do portão"
    pub(super) fn goes_on(&self, j: usize) -> bool {
        describes(self.key(j + 1)) || self.is(j + 1, "do|da|del|of|de")
    }
    fn verb_follows(&self, j: usize) -> bool {
        (j + 1..(j + 4).min(self.end(j))).any(|k| is_verb(self.key(k)))
    }
    /// After a comma, or a silence: "digita a senha, girassol azul", "a senha do wifi, | agora é tapioca".
    fn is_in_a_later_piece(&self, i: usize, told: bool, definite: bool, device: bool) -> bool {
        let sentence = (i..self.len())
            .find(|j| self.w[*j].stop.ends())
            .map_or(self.len(), |j| j + 1);
        let mut colon = self.end(i) > 0 && self.w[self.end(i) - 1].colon;
        let mut j = self.end(i);
        while j < sentence {
            let p = j..self.end(j);
            // "São três regras de senha: …", but not "a senha nova, anota aí: …".
            let listed = self.w[j - 1].colon && {
                let before = self.start(j - 1)..j;
                let counted = self.numbers.iter().any(|n| before.contains(&n.at.start));
                counted && !(definite && before.contains(&i))
            };
            if listed {
                return false;
            }
            let lead = p
                .clone()
                .find(|k| !(self.is(*k, ASIDE) || self.is(*k, STILL)) || self.is(*k, IS));
            let is_it = lead.is_some_and(|k| self.is(k, IS) && !self.is(k, "its|thats"));
            let not = self.is(j, NOT) || is_it && lead.is_some_and(|k| k > j && self.is(k - 1, NOT));
            // "O wifi agora é | tapioca com queijo", "la clave en un papelito, dice girasol azul"
            let is_it = is_it
                || j > 0 && (self.is(j - 1, IS) || self.is(j - 1, BECOMES))
                || self.is(j, "dice|diz|says");
            // "La clave | es la constancia"
            let depends = |k: usize| self.is(k + 1, ARTICLES) || self.depends(i, k + 1);
            let not = not || is_it && !device && self.is(i, KEYS) && lead.is_some_and(depends);
            let something =
                definite || p.clone().any(|k| self.is_odd(k)) || self.bare(p.clone()).next().is_some();
            if (told || is_it) && !not && something && self.is_loose(p.clone(), colon && definite) {
                return true;
            }
            // "No vean mi contraseña, es el gato negro", "mi contraseña es fácil, el nombre del perro"
            let first = lead.map_or(p.end, |k| k + usize::from(self.is(k, IS)));
            let what = (first..p.end).find(|k| !self.is(*k, ARTICLES)).unwrap_or(p.end);
            if definite && !not && (self.is_own(first) || is_it && self.is_odd(what)) {
                return true;
            }
            // "A senha, gente, é casa", but not "não é senha, é preguiça"
            let said = |k: usize| !(is_small(self.key(k)) || describes(self.key(k)) || is_verb(self.key(k)));
            let the = self.before(i, 1, ARTICLES) || self.before(i, 1, WHOSE);
            let direct = the && first > j && first < p.end && self.is(first - 1, IS);
            if definite && !not && direct && self.number(first).is_none() && said(first) {
                return true;
            }
            // "O pin é | 7391 dias depois eu troco"
            let long = |n: &Number| n.digits.len() > 2 && n.plain && n.of == Of::Things;
            if definite && !not && is_it && self.number(first).is_some_and(long) {
                return true;
            }
            // "A senha, 1.234", "a senha, gente, vai ser 1.234", but not "a senha chega por email, o curso custa
            // 1.200".
            let other = |k: usize, n: &Number| {
                const IT: &str = "número|number|ser|estar|ficar|quedar";
                let it = [PASSWORD, CODES, KEYS, IT].iter().any(|l| self.is(k + 1, l));
                self.is(k, ARTICLES) && k + 1 < n.at.start && !it
            };
            let of_it = |n: &Number| n.at.start <= first || !(p.start..n.at.start).any(|k| other(k, n));
            let told = |n: &Number| !n.is_year() && (n.of == Of::Nothing || of_it(n));
            if definite && !not && self.bare(p.clone()).any(told) {
                return true;
            }
            colon = false;
            j = p.end;
        }
        false
    }
    /// "La contra del wifi", "user marina, pass tiger lily"
    pub(super) fn is_short_for_it(&self, i: usize) -> bool {
        match self.key(i) {
            "contra" => {
                self.before(i, 1, "la|mi|nuestra|tu|su")
                    && (self.is(i + 1, IS) || self.is(i + 1, BECOMES) || self.is(i + 1, "del|de"))
            }
            "pass" => {
                self.has(0..i, "user|usuario|usuário|username|login")
                    || self.before(i, 1, "the|my|our|your|mi|la|el|su")
                        && (self.is(i + 1, IS) || self.stops(i))
            }
            "seed" | "semilla" | "semente" => self.before(i, 1, "mi|my|our|minha|nossa|nuestra|la|the"),
            "answer" | "resposta" | "respuesta" => {
                // "The answer isn't Buster, it's Rex"
                let name = |k: usize| k < self.len() && self.is_odd(k) && self.capital(k);
                self.has(
                    i.saturating_sub(1)..i + 4,
                    "security|segurança|seguridad|secret|secreta",
                ) || !self.stops(i) && self.is(i + 1, IS) && name(i + 2)
            }
            "phrase" | "frase" | "word" | "palavra" | "palabra" | "palavras" | "words" => {
                let near = i.saturating_sub(2)..(i + 5).min(self.len());
                self.has(
                    near,
                    "secreta|secret|seed|semilla|recovery|recuperação|recuperación|safe|carteira|wallet|\
                     wallets|cancelar|pass",
                )
            }
            _ => false,
        }
    }
    /// "La clave es la constancia", "la clave de Instagram es publicar todos los días": what everything
    /// depends on, said from word `j` on.
    fn depends(&self, i: usize, j: usize) -> bool {
        if !self.is(i, KEYS) {
            return false;
        }
        let key = self.key(j);
        let piece = j..self.end(j);
        let (acts, virtue) = (self.is_an_act(j), is_abstract(key));
        let named = self.capital(j) || self.bare(piece.clone()).next().is_some();
        let site = self.has(i..j, DOORS) || self.has(i..j, DEVICES);
        (acts && !(site && piece.len() < 2) || virtue && !self.has(i..j, DEVICES)) && !named
    }

    /// Whether the words `r` may be a secret that is said by itself: few, and one of them is not of what
    /// people say of passwords. "Jabuticaba azul", "agora é lua cheia 22". `asked`: somebody asked for it.
    pub(super) fn is_loose(&self, r: Range<usize>, asked: bool) -> bool {
        const MOST: usize = 6;
        let leads = |i: &usize| {
            let lists = [ASIDE, IS, PUTS, TYPES, STILL, BUT];
            lists.iter().any(|l| self.is(*i, l)) && self.number(*i).is_none()
        };
        let start = r.start + r.clone().take_while(leads).count();
        // "Mas agora é girassol", "mas no cofre é girassol", but not "a senha pode ser simples, mas nunca óbvia".
        let denies = |i: usize| self.is(i, NOT) && !(self.is(i, "no") && self.is(r.start, "mas"));
        if self.is(r.start, "mas|but|pero") && (r.start..start).any(denies) {
            return false;
        }
        let start = start + usize::from(asked && start + 1 < r.end && self.is(start, WITH));
        let cut = |i: &usize| self.is(*i, BUT) || self.is(*i, AND) && *i > start && !self.strange(*i + 1);
        let end = (start..r.end).find(cut).unwrap_or(r.end);
        if start >= end {
            return false;
        }
        // "Nunca passe a sua senha pra ninguém, nem pro gerente do banco"
        if self.is(r.start, "nem|ni|nor") || self.key(r.start) == "not" && self.key(r.start + 1) == "even" {
            return false;
        }
        let r = start..end;
        if !asked && is_chat(&r.clone().map(|i| self.key(i)).collect::<Vec<_>>()) {
            return false;
        }
        if asked {
            let first = r
                .clone()
                .find(|i| !self.is(*i, ARTICLES) && !self.is(*i, WHOSE))
                .unwrap_or(start);
            let counts = self
                .number(first)
                .is_some_and(|n| n.of != Of::Nothing && is_known(self.key(n.at.end)));
            return self.strange(first) || self.is_own(start) || self.number(first).is_some() && !counts;
        }
        let does = |i: usize| {
            (is_verb(self.key(i)) || self.is(i, IS)) && !describes(self.key(i)) && !is_small(self.key(i))
        };
        let article = |i: usize| self.is(i, ARTICLES) && !self.is(i, "a|o");
        let counted = r.clone().any(|i| {
            self.number(i)
                .is_some_and(|n| matches!(n.of, Of::Amount | Of::Things))
        });
        r.len() <= MOST
            && !self.is(start, ARTICLES)
            && !counted
            && !r.clone().any(|i| does(i) || article(i))
            && (r.clone().any(|i| self.strange(i)) || self.bare(r).next().is_some())
    }
    /// "Girassol é a senha", "full moon 22, that's the wifi password", "a data do casamento é a senha do
    /// cofre".
    pub(super) fn is_said_before(&self, i: usize) -> bool {
        const THAT: &str =
            "essa|esse|esta|este|isso|that|thats|this|it|its|esa|ese|eso|aí|así|assim|que|which|e|and|y";
        let password = self.is(i, PASSWORD) || self.is_short_for_it(i);
        let clave = self.is(i, CLAVE);
        if !password
            && !clave
            && !(self.is(i, CODES) && self.is_open(i))
            && !(self.is(i, LOCKS) && self.is(i, "login"))
        {
            return false;
        }
        let from = self.start(i);
        let between = |k: usize| {
            let key = self.key(k);
            let named = [WHOSE, ARTICLES, LOCKS, CODES, DOORS, DEVICES]
                .iter()
                .any(|l| is(key, l));
            (is_small(key) || describes(key) || named) && !is(key, "que|that")
        };
        let is_at = (from..i)
            .rev()
            .find(|k| self.is(*k, IS) || self.is(*k, "virou|became|ficou|quedó|llama|chama"));
        let Some(is_at) = is_at.filter(|k| (*k + 1..i).all(between)) else {
            return false;
        };
        // But "tiger lily isn't my password anymore" tells the old one.
        const LONGER: &str = "anymore|longer|mais|más|ya";
        const SOME: &str = "uma|um|una|un|an|good|boa|buena|strong|forte|fuerte|safe|segura";
        let any = (is_at + 1..i).any(|k| self.is(k, SOME) || self.english && self.is(k, "a"));
        let old = !any && self.has(from..self.w.len().min(i + 6), LONGER);
        if !old && (self.before(is_at, 1, NOT) || self.is(is_at, "isnt|arent|wasnt")) {
            return false;
        }
        // "Lua cheia, 22, essa é a senha"
        let that = (from..is_at).all(|k| self.is(k, THAT) || self.is(k, ASIDE));
        let mut subject = from..is_at;
        if that {
            let mut start = from;
            for _ in 0..3 {
                if start > 0 && !self.w[start - 1].stop.ends() {
                    start = self.start(start - 1);
                }
            }
            subject = start..from;
        }
        // "Aí você vai na portaria e fala a palavra girassol, que é a senha"
        if subject.len() > 9 && self.before(is_at, 1, "que|which") {
            subject.start = subject.end - 5;
        }
        if subject.is_empty() || subject.len() > 9 {
            return false;
        }
        // "Futebol é a senha mais comum do Brasil", "o que todo hacker procura é a senha": it speaks of any.
        let general = self.is(i + 1, "mais|más") && !self.is(i + 2, "fácil|nova|nueva|recente")
            || self.has(is_at..i, "most")
            || self.has(
                subject.start..subject.start + 2,
                "que|what|who|quem|quien|cada|todo|toda|every|each",
            );
        let own = subject.clone().any(|k| self.is_own(k));
        let strange = |k: usize| self.strange(k) && !(clave && self.is_a_virtue(k));
        // "Casa é a senha", but not "o problema é a senha"
        let key = self.key(subject.start);
        let word = subject.len() == 1 && !(is_small(key) || describes(key) || is_verb(key));
        self.bare(subject.clone()).next().is_some()
            || !general && (own || word && !clave || subject.clone().any(strange))
    }
    pub(super) fn is_a_virtue(&self, k: usize) -> bool {
        let key = self.key(k);
        is_abstract(key) || self.is_an_act(k) || is_verb(key) || self.before(k, 1, ARTICLES)
    }
    /// Whether something is put where the secret at word `i` goes: "usa girassol como senha", "jabuticaba
    /// azul na senha", "type full moon 22 in the password field".
    pub(super) fn is_put(&self, i: usize) -> bool {
        const LINKS: &str = "como|as|no|na|in|en|into|pra|para|for|de|virou|became";
        const FIELD: &str =
            "campo|field|box|lugar|de|da|do|del|la|the|a|my|minha|mi|sua|your|tu|su|nossa|our|wifi|final|fim|\
             end|al|of";
        if !self.is(i, PASSWORD) && !self.is(i, CLAVE) && !self.is(i, WHO) {
            return false;
        }
        let from = self.start(i);
        // "De contraseña le puse girasol azul"
        if i > from && i - from <= 5 && self.before(i, 1, "de|como|as|for") {
            const HAS: &str = "tiene|tem|has|lleva|es|é|está";
            let v = (i + 1..self.end(i))
                .take(4)
                .find(|j| self.is(*j, PUTS) || self.is(*j, TYPES) || self.is(*j, HAS));
            // "Le pongo de contraseña manzana verde"
            let put = self.has(from..i, PUTS) || self.has(from..i, "pongo|ponemos");
            if v.is_some_and(|v| self.strange(v + 1)) || put && !self.stops(i) && self.is_odd(i + 1) {
                return true;
            }
        }
        let link = (from..i).rev().take(5).find(|j| {
            // "Le puse luna llena a la clave"
            let to_it = self.is(*j, "a") && self.has(from..*j, "puse|pongo|puso|pones|ponle|pusimos|ponemos");
            (self.is(*j, LINKS) || to_it) && (*j + 1..i).all(|k| self.is(k, FIELD))
        });
        // The one that is farther: "no final da senha".
        let link = link.map(|l| {
            let more = |j: &usize| self.is(*j, LINKS) && (*j + 1..l).all(|k| self.is(k, FIELD));
            (from.max(l.saturating_sub(3))..l).find(more).unwrap_or(l)
        });
        let Some(link) = link.filter(|l| *l > from) else {
            return false;
        };
        let bound = |j: &usize| {
            let key = self.key(*j);
            is_verb(key) && !describes(key) && self.number(*j).is_none() || is(key, AND) || is(key, PUTS)
        };
        let start = (from..link).rev().find(bound).map_or(from, |v| v + 1);
        let denied = |j: usize| self.is(j, NOT) && !self.has(j + 1..(j + 3).min(self.len()), FORGET);
        if (start.saturating_sub(4).max(from)..start).any(denied) {
            return false;
        }
        let start = (start..link).find(|k| !self.is(*k, ASIDE)).unwrap_or(link);
        let last = self
            .numbers
            .iter()
            .any(|n| n.at.end == link && n.at.start >= start && (n.of == Of::Nothing || self.is_a_row(n)));
        // "12 de março como senha", "May 5th as the password", but not "it may be as important as your password".
        let digit = |k: usize| self.key(k).starts_with(|c: char| c.is_ascii_digit());
        let date = (start..link).any(|k| {
            let day = (k.saturating_sub(2).max(start)..link.min(k + 3)).any(digit);
            self.is(k, MONTHS) && (day || k + 1 == link)
        });
        link - start <= 6 && start < link && (self.strange(start) || last || date)
    }
}
