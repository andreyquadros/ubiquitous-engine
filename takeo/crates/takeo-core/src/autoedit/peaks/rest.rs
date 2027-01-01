//! What makes a sentence true may be said late: "50% de desconto | só na segunda unidade", "the ferry is 35
//! euros, one way". Then it is shown too, or nothing is.

use super::breath::{does, just_names};
use super::lexicon::{takes, Lang};
use super::words::{acts, keys, Sentence, Stop, Tok};
use crate::time::TimeRange;

pub const THAN: &str = "mais|menos? do que / more|less? than / más|menos? de lo que";
/// "Pra terminar, deixa o like" is said of the video.
pub const CLOSES: &str =
    "terminar|finalizar|encerrar|fechar|concluir|resumir|começar|finish|start|begin|end|close|wrap|sum|\
     conclude|cerrar|empezar|acabar";
/// How a place or a time begins, in any of the languages.
pub const PLACES: &str = "em|no|na|nos|nas|num|numa|neste|nesta|nesse|nessa|en|in|on|at";
/// Whether the words `k` only say where, when or with what: "na primeira compra", "in three years".
pub fn says_where(k: &[&str], lang: &Lang) -> bool {
    let places = match lang.code {
        "pt" => {
            "em|no|na|nos|nas|num|numa|neste|nesta|nesse|nessa|sem|para|pra|pras|pro|pros|por|pelo|pela|\
             até|desde|sobre|entre|contra|durante|com / antes|depois de|do|da|dos|das / só em|no|na|nos|\
             nas|até|com|para|pra|pro|por|hoje"
        }
        "es" => {
            "en|sin|para|por|hasta|desde|sobre|entre|contra|durante|con / antes|después de|del / solo|\
             sólo en|hasta|con|para|por|hoy"
        }
        _ => {
            "in|on|at|without|for|by|from|until|since|about|during|after|before|per|every|within|under|\
             over|with|to / only in|on|at|for|until|with|by|today"
        }
    };
    // "At checkout and save 20 dollars": up to there it is where.
    let and = k.iter().position(|w| lang.is(w, lang.and)).unwrap_or(k.len());
    takes(places, k).is_some()
        && !with(k, lang)
        && !by_itself(k, lang)
        && !(lang.is(k[0], PLACES) && tells(&k[..and], lang))
        && !k[1..].iter().any(|k| does(k, lang))
}
/// Whether the words `k` point at what is on the screen: "isso aqui", "this right here".
pub fn shown_there(k: &[&str]) -> bool {
    const HERE: &str =
        "isso|isto|esse|essa aqui|aí|ó / this|that right? here|there / esto|eso de? aquí|ahí|acá";
    takes(HERE, k) == Some(k.len())
}
/// "Con tu celular alcanza", but "com 40 lojas".
pub fn with(k: &[&str], lang: &Lang) -> bool {
    lang.is(k[0], "com|con|with") && k.len() > 3 && !number(k[1], lang)
}
/// Whether the words `k` begin another sentence, though they begin as the end of one may: "por isso eu faço",
/// "até a próxima".
fn by_itself(k: &[&str], lang: &Lang) -> bool {
    /// "Por isso eu faço", "na verdade", "for example": these begin what comes next.
    const LEADS: &str =
        "isso|exemplo|sinal|favor|verdade|real|realidade|prática|teoria|fundo|entanto|resumo|\
         suma|seguida|geral|certeza|dúvida|fact|short|summary|general|reality|theory|practice|example|\
         instance|sure|now|that|this|be|serio|realidad|resumen|teoría|ejemplo|eso|cierto|supuesto|duda";
    /// "O curso custa 90 reais | até a próxima"
    const APART: &str =
        "até a? próxima|próximo|mais|logo|breve|já / hasta la? próxima|luego|pronto / by the way / sem|sin \
         enrolação|frescura|mentira|brincadeira|exagero|zoeira|dúvida|broma|exagerar|duda / for|no real|joke|\
         kidding / com|con certeza|seguridad / de|en verdade|serio";
    const ALL: &str =
        "todo|toda|todos|todas mundo|eles|elas|isso|ellos / todo el|lo mundo|que / every one|thing|time";
    /// "Fora que a pressão sobe": one more thing.
    const BESIDES: &str =
        "fora|além|aparte|además de? que / sem falar|contar que|em|no|na|nos|nas|nisso / sin contar|hablar \
         que / not to mention";
    /// "Mede a peça | por último chama o cliente"
    const LASTLY: &str = "por último|fim|fin / in the end / at last";
    /// "No fim das contas", but "no fim de semana", "no caso de atraso"
    const AFTER_ALL: &str =
        "no fim das|da contas|conta|história / no fim eu|a|o|foi|deu|ficou / no caso eu|a|o|é / en \
         cualquier|todo caso / in case you / in any case";
    // "Por isso eu continuo", but "carrega em 15 minutos | em teoria" ends there.
    let leads = k.len() > 2 && (lang.is(k[1], LEADS) || takes(AFTER_ALL, k).is_some());
    let closes = k.len() > 1 && lang.is(k[0], "pra|para|to") && lang.is(k[1], CLOSES);
    let more = [ALL, BESIDES, LASTLY].iter().any(|l| takes(l, k).is_some());
    leads || closes || more || takes(APART, k) == Some(k.len())
}
fn number(k: &str, lang: &Lang) -> bool {
    k.contains(|c: char| c.is_ascii_digit()) || lang.counts(k)
}

/// Whether the words `k` only say when, where, for whom or how something is so: "só no primeiro mês", "on
/// weekdays", "los primeros seis meses", "à vista". Nobody does anything in them: "no ano passado a gente
/// cobrava 60" is another sentence.
pub fn narrows(k: &[&str], lang: &Lang) -> bool {
    /// More words than this say something of their own.
    const MOST: usize = 10;
    const ONLY: &str = "mas|but|pero? só|somente|apenas|only|just|solo|sólo|solamente|únicamente";
    /// "Só que", "just like that"
    const SO: &str =
        "que|isso|assim|então|like|kidding|so|saying|because|that|to|eso|así|porque|um|uma|a|un|una";
    /// All that is said there.
    const WAY: &str =
        "one way / round trip / each way / per head|cup|person / cash / gross|net / business|working days / \
         plus tax|taxes|tip|shipping / only? weekdays|weekends / no questions asked / everything included / \
         só? ida / ida e volta / à vista / a|a meia|inteira / meia / úteis|corridos / bruto|líquido / \
         parcelado / por cabeça / ao|por mês|dia|ano / solo|sólo? ida / ida y vuelta / al|de contado / más \
         iva / entre semana / al mes|día|año";
    const EVERY: &str =
        "todo|toda|todos|todas|cada|every|each / o|a|os|as|the|el|la|los|las? dois|duas|três|quatro|cinco|\
         seis|dos|tres|cuatro|cinco|two|three|four|five|six? primeiro|primeira|primeiros|primeiras|first|\
         primer|primera|primeros|primeras|último|última|últimos|últimas|last / daqui|aqui a / de aquí a / \
         los|las lunes|martes|miércoles|jueves|viernes|sábados|domingos|noches|mañanas|tardes|fines / às|\
         aos? segundas|terças|quartas|quintas|sextas|sábados|domingos / on? mondays|tuesdays|wednesdays|\
         thursdays|fridays|saturdays|sundays|weekdays|weekends";
    /// "Mas é em duas peças só"
    const BUT_IT_IS: &str = "mas|but|pero isso|eso|it? é|is|es / but its";
    const LAST: &str = "só|somente|apenas|only|solo|sólo|nomás";
    if let Some(n) = takes(BUT_IT_IS, k).filter(|n| n + 2 < k.len() && lang.is(k[k.len() - 1], LAST)) {
        return narrows(&k[n..k.len() - 1], lang);
    }
    /// "4.300 reais, só de madeira" is what it was for, and "só de manhã" is when.
    const OF: &str = "de|do|da|dos|das";
    const DAYS: &str =
        "manhã|tarde|noite|madrugada|dia|vez|segunda|terça|quarta|quinta|sexta|sábado|domingo|mañana|noche|\
         día|lunes|martes|miércoles|jueves|viernes";
    let only = takes(ONLY, k).unwrap_or(0);
    let k = &k[only..];
    if only > 0 && k.len() > 1 && lang.is(k[0], OF) && !lang.is(k[1], DAYS) {
        return false;
    }
    if k.is_empty() || only + k.len() > MOST || only > 0 && (lang.is(k[0], SO) || number(k[0], lang)) {
        return false;
    }
    // "Só eu sabia", "só eu no Brasil ensino isso", "só vocês da live sabem", but not "solo uno por cliente",
    // "só ele que sabia" nor "só vocês da live".
    const WHICH: &str = "que|quem|quienes|who|that";
    const HERE: &str =
        "guys|aqui|aquí|acá|aí|ahí|allí|here|there|de|da|do|das|dos|del|na|no|nas|nos|en|em|in|on|at|from|\
         with|com|con|los|las|mesmos|mismos|e|y|and";
    let who = takes(lang.subjects, k).filter(|_| !lang.is(k[0], "uno"));
    let who = who.or(lang.is(k[0], WHO).then_some(1));
    const DO: &str = "sabem|têm|vão|podem|conhecem|viram|recebem|ganham|entendem|saben|tienen|van|pueden|\
                      conocen|reciben|ganan|entienden|know|have|can|get|will|see|understand";
    let says_it = |w: &&str| does(w, lang) || lang.is(w, DO);
    let you = lang.is(k[0], "vocês|ustedes|vosotros|you") && !k[1..].iter().any(says_it);
    let says = |w: &&&str| !(lang.is(w, WHICH) || you && lang.is(w, HERE));
    if only > 0 && who.and_then(|n| k.get(n)).filter(says).is_some() {
        return false;
    }
    if takes(WAY, k) == Some(k.len()) {
        return true;
    }
    // Who does something there does it for that to be so: "até você usar mais de 10 gigas", "until you pay",
    // "sem lixar a parede antes".
    let (until, later, places) = match lang.code {
        "pt" => (
            "até|enquanto|sem / antes|depois de|do|da|dos|das|que",
            "até lá|aqui|agora|hoje|então|porque|mesmo|parece|que / sem falar|contar que|em|no|na|nisso / \
             antes|depois de? disso|disto|daquilo|tudo|mais|nada|qualquer",
            "em|no|na|nos|nas|num|numa|neste|nesta|nesse|nessa|naquele|naquela|para|pra|pras|pro|pros|por|\
             pelo|pela|pelos|pelas|desde|durante|com|fora|menos|exceto|salvo|às|aos|ao|entre / a partir|cada \
             / dentro|acima|abaixo|perto|longe de|do|da|dos|das",
        ),
        "es" => (
            "hasta|mientras|sin / antes|después de|del|que",
            "hasta ahora|hoy|aquí|entonces|que / sin embargo|falta|contar|hablar / antes|después de eso|esto|\
             todo|nada",
            "en|para|por|desde|durante|con|excepto|salvo|menos|al|a|entre / dentro|fuera|encima|debajo|cerca \
             de|del",
        ),
        _ => (
            "until|till|while|unless|once|before|after / as long|soon|far as",
            "until|till|before|after|since that|this|then|now|all / once again|more|upon / after all / while \
             were at / as far as i",
            "in|on|at|for|by|from|during|per|within|under|over|with|without|except|excluding|including|plus|\
             between|above|below|outside|inside|since|into|onto|through|around|across|against|behind|along|\
             toward|towards / up|down? to # / starting|beginning in|on|at|from|\
             with|next|monday",
        ),
    };
    if by_itself(k, lang) {
        return false;
    }
    if takes(until, k).is_some() {
        return takes(later, k).is_none();
    }
    // "Levando duas", "pagando à vista", but not "nothing changed"
    let doing = match lang.code {
        "pt" => ["ando", "endo", "indo"].iter().any(|e| k[0].ends_with(e)),
        "es" => ["ando", "iendo", "yendo"].iter().any(|e| k[0].ends_with(e)),
        _ => acts(k[0], lang),
    };
    let doing = doing && k[0].chars().count() > 5;
    let doing = doing && (2..=5).contains(&k.len()) && !lang.is(k[0], lang.leads);
    let begins = |list: &str| takes(list, k).is_some();
    (only > 0 || doing || begins(places) || begins(EVERY)) && !tells(k, lang)
}
const WHO: &str =
    "ele|ela|eles|elas|isso|ninguém|it|its|he|she|they|theyre|theres|there|youre|im|ive|ill|él|ella|ellos|\
     ellas|eso|nadie";
/// Whether who does something at the word `i` of `k` only says which ones: "in cities we serve", "on items you
/// return", "on whatever you buy", "on days it rains". In "in January we stopped", "on Mondays we close", "in
/// other stores you pay" and "for repairs we charge by the hour" somebody tells something else.
fn which_ones(k: &[&str], i: usize, lang: &Lang) -> bool {
    const ANY: &str = "what|whatever|anything|everything|money|stuff";
    const EVERY: &str = "every|any|each";
    /// What ends in the same way, but is a time, a place, or the beginning of what comes.
    const OTHER: &str =
        "mondays|tuesdays|wednesdays|thursdays|fridays|saturdays|sundays|weekdays|weekends|days|weeks|months|\
         years|hours|minutes|seconds|times|holidays|mornings|afternoons|evenings|nights|decades|cases|words|\
         ways|terms|this|us|christmas|business|class|always|perhaps|texas|kansas|arkansas|massachusetts|\
         illinois|paris|dallas|vegas|angeles|orleans|indianapolis|minneapolis|memphis|states|netherlands|\
         philippines|wales|bahamas|athens|brussels";
    const SOME: &str = "other|others|most|some|many|few|several|all";
    /// "In any country you live in", "on items you buy online"
    const MORE: &str =
        "in|from|with|to|at|on|for|already|actually|now|today|online|here|there|currently|still";
    /// "The app is free | for businesses we charge"
    const PAYS: &str = "pay|pays|charge|charges|cost|costs|get|gets|save|saves|win|lose";
    if lang.code != "en" || i < 2 || !lang.is(k[i], "i|you|we|he|she|it|they") {
        return false;
    }
    let ends = match &k[i + 1..] {
        [_] => true,
        [a, b] => lang.is(a, MORE) || lang.is(b, MORE),
        _ => false,
    };
    let of = k[i - 1];
    // "In states we cover", but not "in the States we…"
    let days = i == 2 && lang.is(of, "days|states");
    let every = lang.is(k[1], EVERY) && !lang.is(of, "day|week|month|year|time|case|way");
    let many = of.chars().count() > 3 && of.ends_with('s') && !of.ends_with("ss") && !lang.is(of, OTHER);
    let pays = ends && !lang.is(of, ANY) && lang.is(k[i + 1], PAYS);
    let which = days || every || many || lang.is(of, ANY);
    ends && which && !pays && !k[1..i].iter().any(|w| lang.is(w, SOME))
}
/// Whether somebody does something in the words `k`, before a "que" or a "when": "no carrinho deu 20", "in
/// January they dropped".
pub fn tells(k: &[&str], lang: &Lang) -> bool {
    const WHICH: &str = "que|quem|quando|onde|that|who|when|if|where|which|cuando|si|donde|quien|quienes";
    const DOES: &str =
        "tem|têm|tinha|tá|tava|está|estava|estão|vai|vou|vão|foi|foram|deu|deram|dá|fica|ficou|faz|fez|pode|\
         podem|quer|sai|saiu|vem|veio|chega|chegou|era|eram|sei|acho|tô|estou|sou|somos|volta|esquece|has|\
         had|have|can|cant|will|wont|went|got|gets|came|made|did|didnt|does|doesnt|do|dont|should|would|\
         could|dropped|grew|va|voy|van|fue|fueron|dio|da|queda|quedó|hace|hizo|puede|pueden|sale|viene|llega|\
         llegó|estaba|están|tiene|tienen|hay|soy|estoy|alcanza|basta|sirve|serve|funciona|resolve";
    /// "Nos últimos dias" is not something that anybody does.
    const NAMES: &str = "últimos|próximos|máximos|mínimos|mesmos|extremos";
    let ends: &[&str] = match lang.code {
        "pt" => &[
            "ou", "eu", "iu", "aram", "eram", "iram", "amos", "emos", "imos", "ava", "avam",
        ],
        "es" => &["ó", "aron", "ieron", "amos", "emos", "imos", "aba", "aban"],
        _ => &[],
    };
    let end = k
        .iter()
        .skip(1)
        .position(|w| lang.is(w, WHICH) || lang.code == "pt" && *w == "se")
        .map_or(k.len(), |n| n + 1);
    let end = (2..end).find(|i| which_ones(k, *i, lang)).unwrap_or(end);
    let verb = |i: usize| {
        let w = k[i];
        // "Para eles" is for whom, and "na Bahia ele tem taxa" is another sentence.
        let who = i + 1 < end && lang.is(w, WHO);
        let did = w.chars().count() > 4 && ends.iter().any(|e| w.ends_with(e)) && !lang.is(w, NAMES);
        let changes = [lang.changes, lang.rises, lang.falls]
            .iter()
            .any(|l| lang.is(w, l))
            && !acts(w, lang);
        // "Do" and "da" are "of the" in one language and verbs in the others, and a sale is no verb.
        let of = lang.code == "pt" && matches!(w, "do" | "da") || lang.code == "en" && w == "sale";
        lang.is(w, DOES) && !of || who || does(w, lang) || did || changes
    };
    // "Só nos três primeiros meses do contrato", "só em São Paulo": after these comes the name of something.
    const OF: &str =
        "do|da|dos|das|de|em|no|na|nos|nas|ao|à|aos|às|pelo|pela|the|of|in|at|del|el|la|los|las|en|al|un|una|\
         um|uma|an|my|your|meu|minha|seu|sua|mi|tu|su";
    let name = |i: usize| lang.is(k[i - 1], OF) && !lang.is(k[i], WHO) || k[i - 1..=i] == ["com", "a"];
    let own = |i: usize| takes(lang.subjects, &k[i..end]).is_some_and(|n| i + n < end);
    (1..end).any(|i| verb(i) && !name(i) || own(i))
}

/// What only begins like a condition: "se liga", "if you ask me".
pub const READY: &str =
    "se prepara|prepare|preparem|cuida|cuide|cuidem|liga|ligue|liguem|inscreve|inscreva|inscrevam|segura|\
     segure|segurem|joga|jogue|vira|vire|virem|acalma|acalme / se bem que / se for ver / se você? quer|\
     quiser saber / si gustan|gustas / si quieres|quieren saber|saberlo / si me preguntas / if you ask me / \
     if youre wondering|curious";
/// Whether the words `k` say that something is always so, or never.
fn never(k: &[&str], lang: &Lang) -> bool {
    const ALWAYS: &str = "always|never|nunca|sempre|siempre|jamais|jamás";
    k.iter().take(3).any(|w| lang.is(w, ALWAYS))
}
/// The last word of `s`, when it goes on and nobody ends there: "a prova é com", "cada um põe o seu", "as
/// vendas dobraram em seis". What is shown up to there was cut.
pub fn hangs<'a>(s: &Sentence<'a>, lang: &Lang) -> Option<&'a Tok> {
    const OPENS: &str =
        "que|quem|qual|quando|onde|como|porque|pois|nem|tão|até|sobre|entre|desde|cada|um|uma|uns|umas|todo|\
         toda|seu|sua|seus|suas|com|sem|de|em|por|pra|para|e|ou|o|a|os|as|só|quase|apenas|ter|ser|vai|vou|\
         vão|pode|podem|deve|precisa|quer|é|são|foi|era|está|estão|tá|seja|sejam|vezes|igual|algum|alguma|eu|\
         cê";
    const OPENS_EN: &str =
        "with|before|after|at|by|for|from|of|into|to|as|than|when|where|if|that|which|who|whose|because|and|\
         or|but|the|a|an|my|your|his|its|our|their|every|each|is|are|was|were|be|been|have|has|had|gets|get|\
         can|will|would|should|must|could|may|might|very|nobody|i|we|he|she|they|minus|plus|times|about|\
         during|between|without|within|until|while|whats|thats";
    const OPENS_ES: &str =
        "que|quien|cual|cuando|donde|como|porque|pues|ni|tan|hasta|sobre|entre|desde|cada|un|una|unos|unas|\
         todo|toda|todos|todas|mi|mis|tu|tus|su|sus|con|sin|de|del|en|por|para|y|e|o|u|el|la|los|las|al|a|\
         muy|solo|sólo|casi|ser|va|van|voy|puede|pueden|debe|necesita|quiere|es|son|fue|era|está|están|sea|\
         sean|hay|igual|yo|tú|usted";
    let last = s.words.last().copied().filter(|_| s.halves.1)?;
    let number = |t: &Tok| t.is_number() || lang.counts(&t.key);
    // "Medir duas vezes" is all of it, and "base vezes" is not.
    if lang.is(&last.key, lang.times) && s.words.iter().rev().nth(1).is_some_and(|t| number(t)) {
        return None;
    }
    let opens = match lang.code {
        "pt" => OPENS,
        "es" => OPENS_ES,
        _ => OPENS_EN,
    };
    (lang.is(&last.key, opens) || number(last)).then_some(last)
}
/// Where the last thing that `s` says is, when what `next` begins with limits it, and nobody joined them: "o
/// plano custa 49 reais por mês | só no primeiro mês | depois vai pra 99". It may be of `s` or of what comes
/// after it, and in doubt it is not shown without it.
pub fn unfinished(s: &Sentence, next: &Sentence, lang: &Lang) -> Option<TimeRange> {
    /// "Tem 40% de desconto | mas subiram o preço antes"
    const BUT: &str = "mas|porém|but|pero / só|solo|sólo que / except";
    const OFFERS: &str = "grátis|graça|gratuito|gratuita|desconto|free|off|discount|gratis|descuento";
    /// "Base vezes altura | dividido por dois"
    const MATHS: &str =
        "vezes|mais|menos|soma|fórmula|igual|times|plus|minus|formula|equals|sum|por|más|suma";
    const DIVIDED: &str =
        "dividido|dividida|vezes|multiplicado|multiplicada|elevado|divided|times|multiplied|over|dividida / \
         tudo isso|dividido / all? divided / todo dividido";
    /// "Always use a new blade | when you're cutting vinyl"
    const WHEN: &str = "when|while|if|quando|enquanto|se|cuando|mientras|si";
    let k = next.keys();
    let from = usize::from(k.len() > 1 && lang.is(k[0], lang.and));
    // "As vendas dobraram | em dezembro | em janeiro despencou"
    let first = from..next.clause(from).end.min(next.part(from).end);
    let c = &k[first.clone()];
    let last = next.words[first.end - 1];
    // "Se quiser saber mais, me chama", "em dezembro, a gente fechou a loja": that is of what comes after it.
    let alone = first.end == k.len() || last.stop != Stop::Comma;
    // "…for the first three months | and then it jumps to 29". But "o ingresso é 50 reais | se chover | a
    // gente devolve o dinheiro" is of what comes after it.
    let apart = alone || first.end == next.part(from).end;
    // "O curso tem trinta | e seis aulas, e a primeira é de graça": nobody knows how many.
    let end = s.words.len();
    if s.halves.1 && from == 1 && number(&s.words[end - 1].key, lang) && number(c[0], lang) {
        let at = s.clause(end - 1).start;
        return Some(TimeRange::new(s.words[at].out.start, last.out.end));
    }
    // But not "o curso custa 90 reais por mês | se prepara que vem mais coisa".
    let given = takes(lang.given, c).is_some() && takes(READY, c).is_none();
    let strict = takes(lang.unless, c).is_some()
        || lang.is(c[0], "só|somente|apenas|only|solo|sólo") && narrows(c, lang);
    // "A entrega é grátis. Só em São Paulo."
    if !s.halves.1 && !(strict && from == 0 && k.len() <= 8 && !next.question) {
        return None;
    }
    let mut at = s.clause(end - 1);
    if at.len() <= 3 && at.start > 0 && !at.clone().any(|i| s.words[i].is_number()) {
        at.start = s.clause(at.start - 1).start;
    }
    let said = keys(&s.words[at.clone()]);
    let has = |list: &str| said.iter().any(|k| lang.is(k, list));
    // "8 em cada 10 clientes | …", but not "50% de desconto | …"
    let named = just_names(&said, lang) == Some(true) && just_names(c, lang).is_none();
    // "E sem pressa" is only one more thing.
    let limits = strict
        || takes(lang.limited, c).is_some()
        || from == 0 && alone && (given || never(&said, lang) && takes(WHEN, c).is_some())
        || from == 0 && apart && narrows(c, lang)
        || takes(THAN, c).is_some()
        || takes(BUT, c).is_some() && has(OFFERS)
        || takes(DIVIDED, c).is_some() && has(MATHS)
        || named;
    limits.then(|| TimeRange::new(s.words[at.start].out.start, s.words[end - 1].out.end))
}
