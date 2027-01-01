//! What is said part by part: "três coisas", "a ordem é essa", "resumindo", "primeiro… segundo…".

use super::find::hearsay;
use super::lexicon::{takes, Lang};
use super::rest::narrows;
use super::words::{
    acts, depends, excerpt, has_content, keys, letters, means, one_sentence, say, splits, turns,
    without_joints, without_leads, Sentence, Stop, Tok,
};
use super::{once, phrase, Draft};
use crate::model::{Highlight, HighlightLook};
use crate::time::{Us, SEC};
use std::collections::BTreeSet;
use std::ops::Range;

/// The most letters and words of a title, which is read in one look.
const TITLE: usize = 60;
const TITLE_WORDS: usize = 11;
/// The same when what is before the number goes with it: "a garantia exclui três coisas".
const WHOLE: usize = 44;
const WHOLE_WORDS: usize = 8;
/// What nobody ticks off.
const WRONG: &str = "erros|problemas|cuidados|mistakes|problems|errores";
/// What says no and is there all the same.
const KEPT: &str = "não podem|pode|deve|devem faltar / não abro|abre|abrimos mão / não vivo|vive|fico sem / \
                    cant|dont live|do|go without / no pueden|puede|deben faltar / no vivo sin / não|nunca|\
                    jamais esqueça|esqueçam|esquece|esqueço|esquecer|pule|pula|pulem|perca|percam|deixe|\
                    deixa|deixem|ignore|ignorem / não|nunca|jamais|ninguém .. sem|além|exceto|senão / nada \
                    mais / dont|never|not forget|skip|miss|ignore|lose / dont|cant|never|nobody|not .. \
                    without|except|but|besides / nothing else|more / no|nunca|jamás te|se|lo|los|las? \
                    olvides|olviden|olvide|olvidar|saltes|salten|pierdas|pierdan|dejes|dejen|ignores / no|\
                    nunca|jamás|nadie .. sin|excepto|salvo / nada más";
/// What says no beside the parts of something, and not of them.
const FINE: &str = "não|nem tem|há|existe segredo|mistério|erro|jeito|desculpa|dificuldade|complicação|como \
                    / não tem|há mais? nada|nenhum|nenhuma|segredo|que|do / não é|são|passa|passam disso|\
                    nada / não é|são|passa|passam mais que|do / no|not more / thats all there / no hay más|\
                    nada / no es|son más que|de / no pasa|pasan de / não|nem precisa|falta de? mais? nada|\
                    ninguém / não precisa|precisam ter|se medo|preocupar / não|nunca se? esquece|esqueça|\
                    esqueçam|esquecer|preocupa|preocupe|preocupem / não é nada? difícil|complicado|\
                    complicada / não falha|falham / nada mais|além / sem segredo|mistério|erro|complicação|\
                    enrolação|frescura|medo|pressa|desculpa / nenhum|nenhuma .. faltar / não confunde|\
                    confunda|confundam / no secret|secrets|magic|tricks|excuses|more|rush|problem|hassle|fuss / no big deal \
                    / nothing else|\
                    more / dont|never|not forget|worry|be|confuse / its|it is? not hard|complicated|\
                    difficult|rocket / its|it isnt hard|complicated|difficult|rocket / you? cant go|miss|\
                    fail / no tiene|hay misterio|secreto|secretos|ciencia|pierde|\
                    más|excusa / no|nunca se|te|lo? olviden|olvides|olvide|preocupes|preocupen|confundas|\
                    confundan / no es nada? difícil|complicado|complicada / nada más / sin misterio|\
                    complicaciones|miedo|prisa|excusas / no falla|fallan / ninguno|ninguna .. faltar / \
                    não demora|demoram|dói|doem|custa|custam|trava|cansa|pesa|complica|tem|leva|levam / \
                    não .. arrepende|arrepender / nada caro|cara|difícil|complicado|complicada|demais|\
                    absurdo|grave / nenhum|nenhuma|nada deles|delas|disso .. caro|cara|difícil|complicado|\
                    complicada|demorado|demorada / it? doesnt|wont|dont take|cost|hurt|bite / you? wont \
                    regret / not bad|hard|difficult|complicated|expensive / never mind|look|looked / you|we|i will? never \
                    go|went back / it? costs|takes nothing / never|not more than / theres|there is? no \
                    easier|better|simpler|faster|other way / you? cant|dont skip|change|mix / none|nothing of \
                    this|that|it|them requires|needs|takes|costs / custa|leva nada / nunca|não mais que|do / \
                    nenhum|nenhuma|nada deles|delas|disso precisa|exige|custa / cuesta nada / nunca|no más \
                    que|de / nada|ninguno|ninguna de eso|ellos|ellas necesita|requiere|cuesta / nothing \
                    expensive|hard|difficult|complicated|fancy|crazy|big|major|serious / none|nothing of \
                    them|these|those|this|that is|are expensive|hard|difficult|complicated / no tarda|tardan|\
                    cuesta|cuestan|duele|duelen|lleva|llevan / no .. arrepentir|arrepentirás|arrepientes / \
                    nada caro|cara|difícil|complicado|complicada|grave / ninguno|ninguna|nada de ellos|ellas|\
                    eso .. caro|cara|difícil|complicado|complicada";
/// What somebody says of a part that is not told now: "a terceira eu conto no final", "uma vocês já sabem".
const LATER: &str = "eu? conto|mostro|falo|digo|explico|revelo depois|daqui|amanhã / eu? conto|mostro|falo|\
                     digo|explico|revelo só|mais? no|na|pro|pra|tarde final|fim|frente|próximo|próxima|outro|\
                     outra / a? gente conta|mostra|fala|explica|revela depois|daqui|amanhã / a? gente conta|\
                     mostra|fala|explica|revela só|mais? no|na|pro|pra|tarde final|fim|frente|próximo|\
                     próxima|outro|outra / vocês|você|\
                     cê já? sabem|sabe / vocês|você|cê já conhecem|conhece|viram|viu / eu? já falei|disse|contei|mostrei|\
                     expliquei / fica|ficou pro|para|pra final|fim|depois|próxima|próximo / vocês|você me \
                     dizem|diz|contam|conta / you already know|knew|saw|heard / ill|we|i|\
                     will|well will? tell|show|save you|it|that? .. end|later|last|moment / ill|we|i|will|well will? \
                     tell|show|save you|it|that? .. next video|part|lesson|one|time|week|episode|class / i \
                     already told|said|mentioned|showed / ya la|lo|las|los|les? dije|conté|saben|sabes|\
                     conocen|conoces|vimos|vieron / la|lo|se|te|les la|lo? cuento|digo|enseño|muestro|\
                     explico .. final|después|luego|rato";
const IS: &str = "é|são|is|are|es|son";
/// Between the name of a step and what it is: "o primeiro passo | foi | abrir a conta".
const BE: &str = "é|foi|era|será|is|was|es|fue|será";
/// What says of the parts that they are bad, gone or not wanted. Under "três coisas" alone the list would say
/// the opposite.
const AGAINST: &str = "livre|livres|exclui|excluem|proibiu|proíbe|proibiram|odeio|odeia|odeiam|detesto|\
                       detesta|faltou|faltam|faltaram|tirei|tirou|parei|parou|deixei|perdi|perdeu|promete|\
                       prometem|evito|evitei|cortei|joga|jogue|free|excludes|exclude|banned|forbids|hate|\
                       hates|missing|stopped|lost|promises|excluye|excluyen|prohibió|odio|odia|faltan|\
                       faltaron|dejé|perdí|prometen|evité|quité|tira|tiren|libre|libres";
/// "Uma pela frente e a outra pelos fundos": which of them it is, when there are two or more of the same.
const MARKS: &str = "o|a|the|el|la? um|uma|one|un|una|uno|outro|outra|other|another|otro|otra one?";
const WHEN: &str = "se|quando|if|when|si|cuando";
const WHICH: &str = "que|quem|who|that|which|quien|quienes";
const OTHER: &str = "o|a|the|el|la? outro|outra|other|another|otro|otra one?";
/// How something that is said right after is announced: "a regra é simples".
pub const EASY: &str =
    "simples|fácil|clara|claro|curta|curto|simple|easy|clear|short|sencilla|sencillo|fácil|corta|corto|essa|\
     esse|esta|este|this|ésta|éste|ésa|ése|assim|así";

/// Words before the name of where, when, how or whose. "No" is one of them in Portuguese and says no in the
/// other two.
fn with(lang: &Lang) -> &'static str {
    match lang.code {
        "pt" => "com|sem|de|do|da|dos|das|em|no|na|nos|nas|pra|pro|para|por|pelo|pela|pelos|pelas|até|às",
        "es" => "con|sin|de|del|al|en|para|por|desde|hasta",
        _ => "with|without|for|in|on|at|from|by|of|about",
    }
}
/// Whether the words `k` begin with what says that there are more: "e por aí vai".
fn so_on(k: &[&str], lang: &Lang) -> Option<usize> {
    const MORE: &str = "etc|etcétera|etcetera / por aí vai|afora / assim por diante / entre outros|outras / \
                        essas|esses|outras coisas / coisas assim / coisas desse|deste tipo / o? \
                        resto|restante / so on|forth / among|and others / all? that|other? stuff / \
                        stuff|things like that / the rest / everything else / entre otros|otras / así? \
                        sucesivamente / esas|otras cosas / cosas así / el? resto / lo demás";
    let and = usize::from(k.first().is_some_and(|w| lang.is(w, lang.and)));
    Some(and + takes(MORE, &k[and..])?)
}
/// Articles, and what is between two names.
fn links(lang: &Lang) -> &'static str {
    match lang.code {
        "pt" => "o|a|os|as|um|uma|uns|umas|de|do|da|dos|das",
        "es" => "el|la|los|las|un|una|unos|unas|de|del",
        _ => "a|an|the|of",
    }
}
/// The parts of a list, in one sentence.
pub fn lists(s: &Sentence, beside: [Option<&Sentence>; 2], lang: &Lang, out: &mut Vec<Draft>) {
    let k = s.keys();
    if s.question {
        return;
    }
    let find = |list: &str| (0..k.len()).find_map(|i| Some(i..i + takes(list, &k[i..])?));
    let order = find(lang.order).map(|x| (x, None));
    let summed = find(lang.summary).filter(|x| s.clause(x.start).start == x.start || x.start < 3);
    // "Então é isso, resumindo, conta separada, …"
    let summed = summed.map(|x| {
        let next = s.clause(x.end - 1).end;
        let more = takes(lang.summary, &k[next..]).filter(|n| s.clause(next).end == next + n);
        more.map_or(x, |n| next..next + n)
    });
    // "Las subo a la plataforma, para que lo tengan. Ahora sí, …": that is what they are for.
    let summed = summed.filter(|x| {
        let end = s.clause(x.end - 1).end;
        end < k.len() || s.words[end - 1].colon || s.clause(x.start).start < 3
    });
    let mut ways = vec![
        summed.map(|x| (x, None)),
        counted(s, lang).map(|(x, n)| (x, Some(n))),
    ];
    // "Pra fechar, três recados: …": how many they are says more than that it ends.
    if let [Some((end, _)), Some((count, _))] = &ways[..] {
        if count.start >= end.end {
            ways.reverse();
        }
    }
    let mut all = std::iter::once(order).chain(ways).flatten();
    if let Some(d) = all.find_map(|(said, n)| announced(s, beside[1], said, n, lang)) {
        out.push(d);
        return;
    }
    // "Primeiro lava a mão, segundo seca bem e terceiro põe a luva"
    if let Some(v) = ordered(s, 0..k.len(), None, lang).filter(|v| v.len() >= 3) {
        let at = v[0].start..v[v.len() - 1].end;
        if done_so(s, at.clone(), beside, lang) {
            out.push(told(4.4, s, &v, at, String::new(), "list-checks", lang));
        }
    }
}
/// A number, and how many words it takes.
fn number(s: &Sentence, i: usize, lang: &Lang) -> Option<(f64, usize)> {
    let digits = || Some((s.words.get(i)?.key.parse::<f64>().ok()?, 1));
    lang.in_words(s.words.get(i..)?).or_else(digits)
}
/// "Três coisas", "duas chaves, ": the first words that say how many there are, whatever comes after them.
pub fn announces(s: &Sentence, lang: &Lang) -> Option<(Range<usize>, usize)> {
    let k = s.keys();
    (0..k.len()).find_map(|i| {
        let (n, taken) = number(s, i, lang)?;
        let after = i + taken;
        let listed = |i: &usize| lang.is(k[*i], lang.listed) || *i == after && s.words[*i].stop.is_some();
        let noun = (after..k.len().min(after + 2)).find(listed)?;
        (n >= 2.0).then_some((i..noun + 1, n as usize))
    })
}
/// "Perdimos dos puntos", "escribes dos puntos y le das enter": those are of a game, or a sign, and nobody
/// tells them one by one. `i`: the word that says how many.
pub fn scored(k: &[&str], i: usize, noun: &str, lang: &Lang) -> bool {
    const POINTS: &str = "pontos|puntos|points";
    const DOES: &str =
        "perdeu|perdemos|perdi|perde|perdem|perder|ganhou|ganhamos|ganhei|ganha|ganham|ganhar|marcou|\
         marcamos|marcar|somou|somar|soma|subiu|subimos|subir|sobe|caiu|caímos|cair|cai|baixou|baixar|baixa|\
         faz|fez|fazer|fizemos|vale|valem|escreve|escrever|digita|digitar|põe|coloca|aperta|vai|vão|tira|\
         tirou|leva|levou|abriu|lose|lost|win|won|score|scored|gain|gained|drop|dropped|earn|earned|worth|\
         type|by|perdimos|perdió|pierde|pierdes|ganamos|ganó|ganar|gana|ganas|sumamos|sumó|sumar|suma|sumas|\
         subió|subes|sube|bajamos|bajó|bajar|baja|bajas|anotó|anotar|marcó|metió|escribes|escribe|escribir|\
         pones|pon|poner|teclea|tecleas|va|van|valen|lleva|llevas|sacó|sacamos";
    lang.is(noun, POINTS) && k[i.saturating_sub(3)..i].iter().any(|w| lang.is(w, DOES))
}
/// "Três coisas", "três grandes coisas", "quatro telas:": the words that say of how many parts, and how many
/// they are.
fn counted(s: &Sentence, lang: &Lang) -> Option<(Range<usize>, usize)> {
    const OF_THEM: &str =
        "das|dos|dessas|desses|destas|destes / de las|los|estas|estos|esas|esos / of the|these|those|my";
    const INSTEAD: &str = "em|ao|en vez|invés de / instead of";
    const BEFORE: &str = "antes|antigamente|used|before";
    const NOW: &str = "agora|hoje|now|today|ahora|hoy";
    /// What may be said before the number when what comes next is just that.
    const THERE: &str = "são|son|are|is|theres|there|its|só|solo|sólo|just|only|apenas|somente";
    const ARE: &str = "são|son|are|eram|eran|were|theres só|somente|apenas|solo|sólo|just|only?";
    /// "Comprei dois modelos, gostei de um e devolvi o outro"
    const REFERS: &str =
        "um|uma|outro|outra|dois|duas|deles|delas|eles|elas|nenhum|nenhuma|one|other|both|them|\
                          none|uno|otro|otra|dos|ellos|ellas|ninguno|ninguna";
    /// What may be said before "são só quatro comandos, …".
    const STARTS: &str = "pra|para começar|iniciar|resumir / pra|para a gente começar / to start|begin / \
                          para empezar|comenzar / no|ao total|todo / in|en total / in all / basicamente / \
                          basically / básicamente / aqui / here / aquí / na verdade / actually";
    /// What comes after these may be what they are. Beside others it is something else: "três cenouras, óleo,
    /// ovo e açúcar", "quatro portas, ar, direção e trava".
    const KINDS: &str =
        "pessoas|sócios|autores|números|telas|contas|cabos|fios|chaves|menus|páginas|pastas|arquivos|\
         documentos|relatórios|planilhas|gráficos|tabelas|listas|palavras|letras|frases|verbos|nomes|cidades|\
         estados|países|bairros|lugares|lojas|marcas|produtos|serviços|cursos|aplicativos|apps|programas|\
         sites|redes|canais|equipamentos|acessórios|materiais|peças|testes|provas|tarefas|atitudes|virtudes|\
         qualidades|defeitos|sentimentos|línguas|idiomas|moedas|bancos|impostos|taxas|despesas|gastos|custos|\
         receitas|grupos|equipes|áreas|setores|alimentos|cargos|cenas|avisos|novidades|notícias|mudanças|\
         melhorias|conceitos|teorias|leis|frutas|legumes|verduras|temperos|bebidas|animais|bichos|livros|\
         filmes|séries|músicas|jogos|esportes|posições|blocos|seções|gavetas|personagens|comandos|botões|\
         modelos|professores|fundadores|vendedores|estações|refeições|riscos|sentidos|perfis|variáveis|\
         ambientes|ramos|unidades|sensores|necessidades|people|partners|authors|numbers|screens|cables|wires|\
         accounts|keys|menus|pages|folders|files|documents|reports|sheets|charts|tables|lists|words|letters|\
         sentences|verbs|names|cities|states|countries|places|stores|shops|brands|products|services|courses|\
         programs|sites|networks|channels|tests|tasks|languages|currencies|banks|taxes|fees|expenses|costs|\
         groups|teams|areas|departments|roles|scenes|announcements|changes|improvements|concepts|theories|\
         laws|foods|fruits|vegetables|spices|drinks|animals|books|movies|songs|games|sports|positions|blocks|\
         drawers|characters|commands|buttons|models|founders|teachers|sellers|seasons|meals|branches|\
         audiences|skills|risks|variables|materials|widgets|environments|tiers|senses|profiles|sensors|needs|\
         personas|socios|números|pantallas|cuentas|llaves|menús|carpetas|archivos|reportes|informes|hojas|\
         gráficas|tablas|palabras|nombres|ciudades|tiendas|productos|servicios|aplicaciones|sitios|canales|\
         equipos|materiales|piezas|pruebas|tareas|virtudes|monedas|impuestos|costos|cambios|mejoras|\
         conceptos|leyes|animales|libros|películas|canciones|juegos|deportes|posiciones|bloques|secciones|\
         cajones|personajes|botones|modelos|profesores|fundadores|vendedores|estaciones|comidas|riesgos|\
         sentidos|perfiles|entornos|ramas|unidades|sensores|necesidades";
    /// "Eram pra ser três coisas, … mas só veio o bolo"
    const MEANT: &str = "era|eram pra|para / was|were supposed|meant to / era|eran para / se suponía|supone";
    /// More words than this are not the name of a part.
    const MOST: usize = 5;
    let k = s.keys();
    for i in 0..k.len() {
        let Some((n, taken)) = number(s, i, lang).filter(|(_, taken)| i + taken < k.len()) else {
            continue;
        };
        let after = i + taken;
        // "Um, liga o forno, dois, | separa os ingredientes": that is only which one it is. But not "os passos
        // são três, super simples: …".
        let c = s.clause(i).start;
        let alone = c == i || c + 1 == i && lang.is(k[c], lang.and);
        if alone && s.words[after - 1].stop == Stop::Comma && !s.words[after - 1].colon {
            continue;
        }
        // "Três coisas", "três grandes coisas"
        let noun = k[after..s.clause(after).end]
            .iter()
            .take(3)
            .position(|w| lang.is(w, lang.listed));
        // "São quatro telas, dados pessoais, endereço, dependentes e documentos"
        let other = || {
            let units = [lang.time, lang.money, lang.times];
            let unit = units.iter().any(|u| lang.is(k[after], u)) || lang.is_weak(k[after]);
            // "Dos cuentas separadas, …"
            let end = s.clause(after).end - 1;
            let fits = end - after <= 1 && !lang.is_weak(k[end]);
            (!unit && fits).then_some(end - after)
        };
        let strict = noun.is_none();
        let Some(noun) = noun.or_else(other) else {
            continue;
        };
        let instead = |j: usize| takes(INSTEAD, &k[j..i]) == Some(i - j);
        if !(2.0..=8.0).contains(&n) || n.fract() != 0.0 || (i.saturating_sub(4)..i).any(instead) {
            continue;
        }
        let said = i..after + noun + 1;
        let next = s.clause(said.end - 1).end;
        if !s.words[next - 1].colon && scored(&k, i, k[said.end - 1], lang) {
            continue;
        }
        let follows = |c: usize| {
            let first = without_leads(&s.words, c..s.clause(c).end, lang);
            !first.is_empty() && number(s, first.start, lang).is_some()
        };
        // "Se você tiver duas dessas três coisas", "das três opções, duas são ruins"
        let some = takes(OF_THEM, &k[after..]).is_some();
        let of_them = i > 0 && lang.is(k[i - 1], "das|dos|las|los|the") && next < k.len() && follows(next);
        // "Antes a gente tinha três planos, bronze, prata e ouro, agora é um só"
        let before = |j: usize| lang.is(k[j], BEFORE) && !lang.is(k[j + 1], "de|que|del|you|i|we");
        let was = (0..i).any(before) && k[said.end..].iter().any(|w| lang.is(w, NOW));
        // "São três passos, quer dizer, quatro", but not "três regras: não correr, …"
        let instead = |n: usize| next + n == s.clause(next).end || number(s, next + n, lang).is_some();
        let wrong = next < k.len() && takes(lang.corrects, &k[next..]).is_some_and(instead);
        // "Duas coisas boas e uma ruim"
        let more = (said.end..next.saturating_sub(1)).any(|j| {
            lang.is(k[j], lang.and)
                && (lang.is(k[j + 1], lang.one) || lang.counts(k[j + 1]) || s.words[j + 1].is_number())
        });
        let meant = (s.clause(i).start..i).any(|j| takes(MEANT, &k[j..i]).is_some());
        if some || of_them || was || wrong || more || meant || hearsay(s, i, lang) {
            return None;
        }
        let whole = n as usize;
        if strict {
            let colon = s.words[next - 1].colon;
            // "Uma foto, duas fontes, três informações" is a list of what is counted, not of fonts.
            let before = s.clause(i).start.checked_sub(1).map(|e| s.clause(e).start);
            let mut beside = [Some(next).filter(|c| *c < k.len()), before]
                .into_iter()
                .flatten();
            if !colon && beside.any(follows) {
                continue;
            }
            // Only when what follows is just that: in "a casa tem três quartos, sala e cozinha" those are not
            // the rooms.
            let lead = without_leads(&s.words, 0..i, lang);
            let last = s.clause(i).start.max(lead.start)..i;
            // "Pra começar são só quatro comandos, …"
            let starts = |j: usize| {
                // "A boa notícia é que | pra começar são só quatro comandos"
                let that = (s.clause(i).start..j).rev().find(|i| lang.is(k[*i], "que|that"));
                let r = without_leads(&s.words, that.map_or(s.clause(i).start, |i| i + 1)..j, lang);
                r.is_empty() || takes(STARTS, &k[r.clone()]) == Some(r.len())
            };
            let are = whole > 2
                && (i.saturating_sub(2)..i).any(|j| takes(ARE, &k[j..i]) == Some(i - j) && starts(j));
            // "São três quartos, uma sala, uma cozinha e um banheiro"
            let one = |i: usize| lang.is(k[i], lang.one) || s.words[i].is_number();
            let first = |i: usize| s.words[i - 1].stop.is_some() || lang.is(k[i - 1], lang.and);
            let kind = k[after..said.end]
                .iter()
                .any(|w| lang.is(w, KINDS) || lang.is(w, DONE));
            let others = !kind || (next..k.len()).any(|i| first(i) && one(i));
            let alone = are
                || match last.is_empty() {
                    // "Quatro telas, dados pessoais, endereço, …", but not "dois ovos, uma xícara de farinha
                    // e uma pitada de sal"
                    true => lead.is_empty() && whole > 2 && !(next..k.len()).any(one),
                    false => k[without_leads(&s.words, last, lang)]
                        .iter()
                        .all(|w| lang.is(w, THERE)),
                };
            // "Tengo dos cuentas, una personal y otra profesional"
            let marked = || {
                let parts = divided(s, &parts(s, next..k.len(), Some(whole), lang), Some(whole), lang)?;
                marks(s, &parts, lang).map(|_| ())
            };
            let counted = || ordered(s, next..k.len(), Some(whole), lang);
            if !colon && (!alone || others) && marked().is_none() && counted().is_none() {
                continue;
            }
            let named = || {
                let parts = items(s, next..k.len(), Some(whole), lang)?;
                // "Os dependentes e os documentos". But "um de 6 e uma de 9" are only two.
                let last = parts[whole - 1].start;
                let since = if whole > 2 {
                    parts[whole - 2].end
                } else {
                    last.saturating_sub(1)
                };
                let and = (since..last).any(|i| lang.is(k[i], lang.and) || lang.is(k[i], lang.or));
                (colon || and && parts.iter().all(|p| p.len() <= MOST)).then_some(())
            };
            if named().is_none() && ordered(s, next..k.len(), Some(whole), lang).is_none() {
                continue;
            }
        } else if next < k.len() && !s.words[next - 1..].iter().any(|t| t.colon) {
            let refers = |p: &Range<usize>| p.len() > 1 && lang.is(k[p.end - 1], REFERS);
            let named = ordered(s, next..k.len(), Some(whole), lang).is_some();
            if !named && items(s, next..k.len(), Some(whole), lang).is_some_and(|v| v.iter().any(refers)) {
                return None;
            }
        }
        return Some((said, whole));
    }
    None
}
/// What somebody is told to do: "open", "abre", "abrir".
fn orders(w: &str, lang: &Lang) -> bool {
    const DO: &str =
        "accept|add|adjust|answer|ask|attach|avoid|bake|boil|breathe|bring|build|buy|call|check|choose|\
         chop|clean|click|close|compare|configure|confirm|connect|convert|cook|copy|create|cut|define|\
         delete|download|drag|draw|drink|drop|eat|edit|enable|enter|exercise|export|fill|find|fix|focus|\
         follow|fry|generate|get|go|hold|import|install|invite|join|keep|launch|leave|listen|look|make|\
         measure|mix|move|open|paint|paste|pay|peel|pick|plan|plug|pour|practice|press|publish|pull|push|\
         put|read|record|remove|repeat|rest|restart|review|run|save|scan|schedule|scroll|search|season|\
         select|send|set|share|sign|sit|sleep|stand|start|stir|stop|stretch|study|swipe|take|talk|tap|\
         tell|test|track|train|try|turn|type|unplug|update|upload|use|wait|walk|wash|watch|wear|write / \
         abra|abre|aceita|aceite|adiciona|adicione|agenda|agende|ajusta|ajuste|anda|ande|anota|anote|\
         apaga|apague|aperta|aperte|arrasta|arraste|assa|asse|assina|assine|ativa|ative|atualiza|\
         atualize|baixa|baixe|bata|bate|beba|bebe|chama|chame|clica|clique|cola|cole|coloca|coloque|coma|\
         come|compara|compare|compra|compre|conecta|conecte|confere|configura|configure|confira|confirma|\
         confirme|converta|converte|convida|convide|copia|copie|corra|corre|corta|corte|cozinha|cozinhe|\
         cria|crie|cuida|cuide|defina|define|descansa|descanse|descasca|descasque|desce|desça|desliga|\
         desligue|desliza|deslize|digita|digite|dorme|durma|encha|enche|entra|entre|envia|envie|escolha|\
         escolhe|escreva|escreve|escuta|escute|espera|espere|estuda|estude|evita|evite|exporta|exporte|\
         faça|faz|fecha|feche|ferva|ferve|frita|frite|gera|gere|grava|grave|guarda|guarde|importa|\
         importe|instala|instale|lava|lave|leia|levanta|levante|lê|liga|ligue|limpa|limpe|manda|mande|\
         marca|marque|meça|mede|mexa|mexe|mistura|misture|olha|olhe|organiza|organize|ouça|ouve|paga|\
         pague|passa|passe|pega|pegue|pergunta|pergunte|pesquisa|pesquise|pica|pinta|pinte|pique|planeja|\
         planeje|ponha|põe|preencha|preenche|prepara|prepare|procura|procure|publica|publique|reinicia|\
         reinicie|respira|respire|revisa|revise|salva|salve|seleciona|selecione|senta|separa|separe|sobe|\
         suba|tempera|tempere|testa|teste|tira|tire|toma|tome|treina|treine|troca|troque|usa|use|vai|\
         volta|volte / acepta|activa|actualiza|agrega|ajusta|anota|apaga|baja|bebe|busca|camina|cierra|\
         cocina|come|compara|compra|conecta|configura|confirma|convierte|corta|crea|descansa|descarga|\
         desliza|duerme|elige|enciende|entra|entrena|envía|escoge|escribe|escucha|espera|estudia|evita|\
         fríe|genera|graba|guarda|haz|hierve|hornea|importa|instala|invita|limpia|llama|llena|manda|\
         mezcla|mide|mira|paga|pega|pela|pinta|planea|pon|pregunta|prepara|prueba|publica|pulsa|quita|\
         reinicia|respira|revisa|sazona|selecciona|sube|toma|usa|ve|vuelve / abres|bajas|buscas|cierras|\
         compartes|compras|confirmas|copias|creas|das|descargas|eliges|entras|envías|escoges|escribes|\
         esperas|guardas|haces|instalas|mandas|pagas|pegas|pones|pruebas|publicas|pulsas|revisas|sales|\
         seleccionas|subes|tocas|usas|vas";
    acts(w, lang) || takes(DO, &[w]).is_some()
}
/// Whether the words `k` begin with something to do: "abrir a conta", "não correr", "ferve a água".
pub fn told_to_do(k: &[&str], lang: &Lang) -> bool {
    /// After a verb comes what it is done to. "A" is also what is said in "três pontos importantes a ver".
    const THE: &str =
        "o|os|as|um|uma|seu|sua|seus|suas|the|an|your|it|them|el|la|los|las|un|una|tu|su|tus|sus";
    let k = &k[usize::from(k.len() > 1 && lang.is(k[0], lang.not))..];
    let verb = |w: &str| !lang.is_weak(w) && !lang.counts(w) && !lang.is(w, lang.listed) && !lang.is(w, EASY);
    match k {
        [w, ..] if orders(w, lang) => true,
        [w, "it" | "them"] => verb(w),
        [w, the, _, ..] => verb(w) && (lang.is(the, THE) || lang.code == "en" && *the == "a"),
        _ => false,
    }
}
/// How simple all of them are, before they are told.
const SIMPLE: &str =
    "muito|super|bem|very|super|really|muy|súper|bien? simples|fáceis|rápidos|rápidas|básicos|\
                      básicas|simple|easy|quick|basic|sencillos|sencillas|fáciles|rápidos|rápidas";
/// What somebody does, one after the other. "São três perguntas, lê com calma e marca a resposta" says what
/// to do with them.
const DONE: &str = "passos|passinhos|etapas|fases|coisas|coisinhas|dicas|regras|jeitos|formas|maneiras|\
                    opções|cuidados|hábitos|segredos|cliques|truques|conselhos|tarefas|atitudes|ações|\
                    comandos|botões|funções|modos|movimentos|estratégias|técnicas|métodos|soluções|saídas|\
                    lições|caminhos|pontos|partes|escolhas|alternativas|erros|motivos|princípios|\
                    recomendações|sugestões|metas|objetivos|prioridades|práticas|mandamentos|compromissos|\
                    pilares|steps|stages|phases|things|tips|rules|ways|options|habits|secrets|\
                    tricks|clicks|tasks|commands|buttons|functions|modes|moves|movements|strategies|\
                    techniques|methods|solutions|lessons|points|parts|choices|alternatives|mistakes|reasons|\
                    principles|suggestions|recommendations|goals|priorities|practices|\
                    commitments|pasos|pasitos|cosas|consejos|reglas|maneras|opciones|secretos|trucos|clics|\
                    tareas|botones|funciones|movimientos|estrategias|técnicas|soluciones|lecciones|puntos|\
                    salidas|errores|principios|recomendaciones|sugerencias|metas|\
                    objetivos|prioridades|prácticas";
/// What somebody says that things are like, and that is none of them: "os três passos são fáceis, …".
const LIKE: &str =
    "simples|fácil|fáceis|rápido|rápidos|rápida|rápidas|básicos|básicas|difíceis|importantes|obrigatórios|\
     obrigatórias|pagos|pagas|gratuitos|gratuitas|grátis|iguais|parecidos|parecidas|diferentes|bons|boas|\
     ruins|ótimos|ótimas|curto|curtos|curtas|longos|longas|mensais|anuais|novos|novas|caros|caras|baratos|\
     baratas|pequenos|pequenas|grandes|comuns|claros|claras|essenciais|fundamentais|opcionais|presenciais|\
     gravados|gravadas|online|easy|hard|simple|quick|fast|important|mandatory|required|paid|free|similar|\
     different|good|bad|great|short|long|monthly|yearly|annual|new|expensive|cheap|small|big|common|clear|\
     essential|optional|live|recorded|sencillo|sencillos|sencilla|sencillas|fáciles|difíciles|importantes|\
     obligatorios|obligatorias|gratis|iguales|parecidos|buenos|buenas|malos|malas|cortos|cortas|largos|\
     largas|mensuales|anuales|nuevos|nuevas|pequeños|pequeñas|comunes|esenciales|opcionales";
const VERY: &str = "muito|bem|super|very|really|muy|súper|todos|todas|all|os|the|los|las";
/// What is said in passing before the parts of something.
const BEFORE: &str = "anota|anotem|anote aí|isso? / olha só? / presta|prestem atenção / não tem segredo|\
                      mistério|erro|jeito / no secret / write this|it down / no tiene misterio|secreto|\
                      ciencia / e? é? nessa|nesta ordem / and? in that|this order / y? en este|ese orden / \
                      por incrível que pareça / sinceramente / na minha opinião / honestly";
/// The same, when they are told right after it.
const TASKS: &str =
    "exercícios|desafios|orientações|instruções|exercises|challenges|instructions|ejercicios|\
                     desafíos|instrucciones";
/// Where the first of some things to do begins, when that is `at`: "três passos | simples: | primeiro você
/// abre a conta".
pub fn begins_to_tell(k: &[&str], at: usize, lang: &Lang) -> Option<usize> {
    let skip = |at: usize, list: &str| at + takes(list, k.get(at..).unwrap_or_default()).unwrap_or(0);
    let begins = skip(skip(at, SIMPLE), BEFORE);
    let does = skip(begins, lang.first);
    let who = skip(does, lang.subjects);
    [does, who]
        .iter()
        .any(|i| k.get(*i..).is_some_and(|k| told_to_do(k, lang)))
        .then_some(begins)
}
/// The list that is announced with the words `said`, of `n` parts when it was said how many.
fn announced(
    s: &Sentence,
    next: Option<&Sentence>,
    said: Range<usize>,
    n: Option<usize>,
    lang: &Lang,
) -> Option<Draft> {
    /// Further than this a colon is of something else.
    const FAR: usize = 14;
    const OPENS: &str =
        "só? tem|temos|há|existem|existe|são só? / there are|is / theres|its really? just|only? / solo? hay|\
         son solo?";
    /// Right before the number: that there are so many is all that was said until there.
    const THERE: &str = "são|tem|temos|têm|há|existem|só|apenas|are|have|just|only|hay|son|solo|sólo";
    const STEPS: &str = "passos|etapas|steps|stages|pasos|etapas";
    /// What somebody chooses from. "Marca a segunda e clica em continuar" is not one of them.
    const CHOICES: &str =
        "opções|abas|planos|filtros|campos|colunas|versões|formatos|tamanhos|saídas|modos|cores|tons|pacotes|\
         categorias|tipos|sabores|temas|estilos|escolhas|alternativas|caminhos|níveis|cenários|options|tabs|\
         plans|filters|fields|columns|versions|formats|sizes|modes|colors|colours|packages|categories|types|\
         kinds|flavors|themes|styles|choices|alternatives|levels|scenarios|opciones|pestañas|planes|filtros|\
         campos|columnas|versiones|tamaños|colores|paquetes|categorías|estilos|alternativas|salidas|niveles|\
         escenarios";
    const PICKS: &str =
        "escolhe|escolha|marca|marque|seleciona|selecione|clica|clique|aperta|aperte|pega|pegue|vai|vá|\
         entra|entre|choose|pick|select|click|tap|press|elige|elija|escoge|escoja|selecciona|marca|haz|\
         pulsa|toca|toma";
    /// "The three steps are | simple | open the app, …"
    const SUCH: &str = "os|as|the|los|las seguintes|following|siguientes";
    const THEIRS: &str =
        "meus|minhas|seus|suas|nossos|nossas|our|his|her|their|its|mis|tus|sus|nuestros|nuestras";
    let k = s.keys();
    let end = s.clause(said.end - 1).end;
    // "Três tipos de pessoas"
    let goes_on = n.is_some()
        && said.end < end
        && end - said.end <= 4
        && lang.is(k[said.end], "de|da|do|of|para|pra|for|to");
    let mut title = said.start..if goes_on { end } else { said.end };
    // "Três coisas que eu parei de fazer", and "a garantia exclui três coisas" with what is before them.
    let fits = |r: &Range<usize>, most: usize, words: usize| {
        r.len() <= words && letters(&s.words[r.clone()]) <= most
    };
    let first = without_leads(&s.words, s.clause(said.start).start..said.start, lang).start;
    let first = first + takes(OPENS, &k[first..end]).unwrap_or(0);
    let first = first.min(said.start);
    let about = n.is_some() && has_content(&s.words[first..said.start], lang);
    // "Pra quatro pessoas: arroz, feijão, …"
    let only = n.is_some() && said.start == first + 1 && lang.is(k[first], with(lang));
    if only || about && fits(&(first..title.end), WHOLE, WHOLE_WORDS) {
        title.start = first;
    }
    // "When you escalate there are | three things they need"
    let whose = n.is_some() && said.end < end && lang.is(k[said.end], "que|that|you|we|they|i|he|she|people");
    if about && whose && !fits(&(title.start..end), WHOLE, TITLE_WORDS) {
        title.start = said.start;
    }
    let most = if title.start < said.start { WHOLE } else { TITLE };
    if n.is_some() && fits(&(title.start..end), most, TITLE_WORDS) {
        title.end = end;
    }
    // "Nunca, em hipótese alguma, | misture estas três coisas"
    if s.begins(said.start, lang) < s.clause(said.start).start {
        return None;
    }
    // Without all of it the list says the opposite.
    if title != (first..end) && k[first..end].iter().any(|w| lang.is(w, AGAINST)) {
        return None;
    }
    // Where the parts begin, what is over them, and how far that goes. After a colon, whatever is said before
    // it: "três passos, anota aí: baixa, instala e configura".
    let mut ways: Vec<(usize, Range<usize>, usize)> = vec![];
    let colon = (said.end - 1..k.len().min(said.end + FAR)).find(|i| s.words[*i].colon);
    if let Some(at) = colon.map(|i| i + 1) {
        // "Tem quatro cores, mas a amarela acabou: azul, verde, amarela e preta"
        if (end..at).any(|i| s.words[i - 1].stop.is_some() && lang.is(k[i], "mas|but|pero|porém")) {
            return None;
        }
        ways.push((at, title.clone(), end));
    }
    // "Os três erros mais comuns são | não medir, não anotar e não revisar"
    // But not "si tienen dos ideas pues son dos láminas".
    // Nor "the three things that are | most important".
    let which = k
        .get(said.end..end)
        .is_some_and(|k| !k.is_empty() && lang.is(k[0], "que|that|which|who"));
    let most_words = if which { 9 } else { 4 };
    let are = (said.end + usize::from(which && said.end + 1 < end && lang.is(k[said.end + 1], IS))
        ..end.min(said.end + most_words))
        .find(|i| lang.is(k[*i], "são|are|son") && !(which && *i == said.end + 1));
    let are = are.filter(|i| !k[s.clause(said.start).start..*i].iter().any(|w| lang.is(w, WHEN)));
    // Where nothing says that they begin, but that each one is something to do.
    let mut doing: Vec<usize> = vec![];
    if let Some(i) = are.filter(|_| n.is_some() && colon.is_none()) {
        // "There are three plans | and they are free, pro and team"
        let over = (said.end..i).find(|j| lang.is(k[*j], lang.and)).unwrap_or(i);
        let over = if fits(&(title.start..over), TITLE, TITLE_WORDS) {
            over
        } else {
            said.end
        };
        let such = i + 1 + takes(SUCH, &k[i + 1..end]).unwrap_or(0);
        if let Some(at) = begins_to_tell(&k[..end], such, lang).filter(|at| *at > i + 1) {
            doing.push(at);
            ways.push((at, title.start..over, i));
        }
        ways.push((such, title.start..over, i));
    }
    // "A sequência é | agachamento, afundo e descanso"
    let verb = n.is_none() && said.end < end && lang.is(k[said.end - 1], "é|fica|is|goes|es|queda");
    if verb && !lang.is(k[said.end], EASY) && !lang.is(k[said.end], "que|that") {
        ways.push((said.end, title.clone(), said.end));
    }
    // "There are three steps | open the report, choose the period and check the numbers": what is written of
    // what was said has no mark there. But "the two plans start at ten dollars and go up to fifty" says what
    // both do, and so may "three things make a good video".
    let before = |list: &str| said.start > 0 && lang.is(k[said.start - 1], list);
    let there = before(THERE) || lang.is(k[said.end - 1], STEPS) || lang.code != "en";
    let choices = lang.is(k[said.end - 1], CHOICES);
    let tells = n.is_some() && colon.is_none() && there && !choices && !before(lang.known) && !before(THEIRS);
    // "Três coisas | mudaram o meu negócio, …": that is what they did.
    let they = |i: &usize| match lang.code {
        "pt" => ["am", "em", "ão", "êm"].iter().any(|e| k[*i].ends_with(e)),
        "es" => ["an", "en", "on"].iter().any(|e| k[*i].ends_with(e)),
        _ => false,
    };
    let tells =
        begins_to_tell(&k[..end], said.end, lang).filter(|i| tells && (lang.is_weak(k[*i]) || !they(i)));
    if let Some(at) = tells {
        doing.push(at);
        ways.push((at, title.start..said.end, said.end));
    }
    // Then the first of them is not a part of the title, unless it is "there are three things | you take on a
    // trip".
    let whose = |at: usize| lang.code == "en" && takes(lang.subjects, &k[at..]).is_some();
    if tells.is_none_or(whose) {
        // "Os três passos | são simples, abrir a conta, …"
        let simple = are.filter(|i| i + 1 < end && takes(SIMPLE, &k[i + 1..end]) == Some(end - i - 1));
        title.end = simple.unwrap_or(title.end).max(title.start + 1);
        ways.push((end, title, end));
    }
    let noun = k[said.end - 1];
    // "As duas coisas" were told before.
    let known = said.start > 0
        && lang.is(k[said.start - 1], lang.known)
        && !k.get(said.end).is_some_and(|w| lang.is(w, "que|that|you|i"));
    // "Os três passos são | fáceis, abre o app e escolhe a foto": that is what they are like.
    let like = |of: &Sentence, v: &[Range<usize>]| {
        let k = of.keys();
        let is = |i: &Range<usize>| {
            let very = takes(VERY, &k[i.clone()]).unwrap_or(0);
            i.start + very + 1 == i.end && lang.is(k[i.end - 1], LIKE)
        };
        // "Os três planos são simples, completo e premium"
        let names = v.iter().all(|i| i.len() == 1);
        let first = k[v[0].end - 1];
        let agrees = lang.code != "en" && first.ends_with('s') && !lang.is(first, "simples|grátis|gratis");
        // "Mensais, trimestrais e anuais com desconto" are the plans.
        let alike = v.iter().all(|i| k[i.start].ends_with('s'));
        let told = v[1..]
            .iter()
            .all(|i| begins_to_tell(&k[i.clone()], 0, lang).is_some());
        // "Simples, o sistema abre a tela", "monthly, no contract and no setup fee"
        let more = |i: &Range<usize>| {
            let first = k[i.start];
            lang.is(first, links(lang)) || lang.is(first, "no|not|sem|sin|without|zero")
        };
        let told = told || v[1..].iter().any(more);
        // But "três tipos de juros, | simples, compostos e o do cartão"
        let are = (v[0].start.saturating_sub(2)..v[0].start).any(|i| lang.is(k[i], IS));
        are && is(&v[0]) && !v.iter().all(is) && (told && !names || agrees && (told || !alike))
    };
    let link = |w: &str| lang.is(w, links(lang));
    // "São três perguntas, | lê com calma e marca a resposta": that is what to do with them.
    let to_them = |of: &Sentence, v: &[Range<usize>]| {
        let k = of.keys();
        let does = |i: &Range<usize>| {
            let from = without_joints(&of.words, i.clone(), lang).start;
            let from = from + usize::from(from + 1 < i.end && lang.is(k[from], lang.not));
            orders(k[from], lang) && !acts(k[from], lang) && !link(k[from])
        };
        let done: Vec<_> = v.iter().filter(|i| does(i)).collect();
        let told = v[0].start > 0 && of.words[v[0].start - 1].colon;
        let some = done.len() > 1 && done.iter().any(|i| i.len() > 1);
        // But "três exercícios. Pega o caderno, …"
        let here = std::ptr::eq(of, s) && lang.is(noun, TASKS);
        does(&v[0]) && some && !told && !here && !lang.is(noun, DONE)
    };
    let parts = |of: &Sentence, r: Range<usize>| {
        let many = |v: &Vec<Range<usize>>| v.len() == n.unwrap_or(v.len().max(3));
        ordered(of, r.clone(), n, lang)
            .or_else(|| in_turn(of, r.clone(), lang).map(|x| x.1).filter(many))
            .or_else(|| items(of, r, n, lang).filter(|v| !of_the_first(of, v, lang)))
            // "Aparecem duas opções, marca a segunda e clica em continuar"
            .filter(|v| !(choices && lang.is(&of.words[v[0].start].key, PICKS)))
            .filter(|v| !like(of, v) && !(n.is_some() && to_them(of, v)))
            .filter(|v| !(n.is_some() && said_next(s, first, of, v, noun, lang)))
    };
    // They come after that: in this sentence, or they are the next one.
    let (of, items, mut title, reach) = ways.into_iter().find_map(|(from, title, reach)| {
        let done = |v: &Vec<Range<usize>>| {
            !doing.contains(&from) || v.iter().all(|i| told_to_do(&k[i.clone()], lang))
        };
        if let Some(v) = parts(s, from..k.len()).filter(done) {
            return Some((s, v, title, reach));
        }
        let x = next.filter(|n| from == k.len() && !known && !n.question)?;
        Some((x, parts(x, 0..x.words.len())?, title, reach))
    })?;
    // "Resumindo, três coisas: …", when nobody could tell which.
    if n.is_none()
        && number(of, items[0].start, lang).is_some_and(|(_, taken)| {
            let more = keys(&of.words[items[0].clone()]);
            more.iter().skip(taken).any(|w| lang.is(w, lang.listed)) || of.words[items[0].end - 1].colon
        })
    {
        return None;
    }
    let beside = next.filter(|_| std::ptr::eq(of, s));
    if undone(of, &items, n, beside, lang) {
        return None;
    }
    title = without_leads(&s.words, title, lang);
    // "Três coisas só"
    while title.len() > 2 && lang.is(k[title.end - 1], "só|somente|apenas|only|solo|sólo") {
        title.end -= 1;
    }
    // "Nunca misture estas três coisas", "corte três alimentos": without all of it the list says the
    // opposite.
    let clause = s.clause(said.start).start..reach;
    let denies = |w: &&str| lang.is(w, lang.turns) || lang.is(w, lang.drops);
    let never = k[clause.clone()].iter().any(denies);
    let kept = clause.clone().any(|i| takes(KEPT, &k[i..clause.end]).is_some());
    if never {
        title = first..reach;
        if !fits(&title, TITLE, TITLE_WORDS) {
            return None;
        }
    }
    let wrong = k[said.clone()].iter().any(|w| lang.is(w, WRONG));
    // "A ordem é essa" is what the numbers of the lines already say, and "então é isso" says nothing.
    let empty = !never && takes(lang.order, &k[said.start..]).is_some()
        || !has_content(&s.words[title.clone()], lang);
    let kicker = if empty {
        String::new()
    } else {
        say(&s.words[title])
    };
    let icon = match (never && !kept, wrong) {
        (true, _) => "circle-x",
        (_, true) => "triangle-alert",
        _ => "list-checks",
    };
    let at = items[0].start..items[items.len() - 1].end;
    let score = if n.is_some() { 4.4 } else { 4.8 };
    Some(told(score, of, &items, at, kicker, icon, lang))
}
/// Whether the parts `v` of the sentence `of` are what is done then, and not the ones that were announced in
/// `s` with the word `noun`: "misturei duas cores | azul com amarelo | e deu esse verde", "divide a massa em
/// duas partes | abre com o rolo | e coloca na forma", "there are two ways to do it. Grab a pen and write
/// this down." `first`: where that sentence begins to say it.
fn said_next(s: &Sentence, first: usize, of: &Sentence, v: &[Range<usize>], noun: &str, lang: &Lang) -> bool {
    /// What somebody does, or did, one by one.
    const ACTS: &str =
        "coisa|coisas|coisinhas|passos|passinhos|etapas|fases|erros|mudanças|tarefas|ações|atitudes|dicas|\
         regras|cuidados|hábitos|conselhos|movimentos|exercícios|lições|motivos|razões|things|steps|stages|\
         phases|mistakes|changes|tasks|actions|tips|rules|habits|moves|lessons|reasons|cosas|pasos|errores|\
         cambios|tareas|acciones|consejos|reglas|hábitos|lecciones|motivos|razones";
    const HOW: &str = "jeitos|formas|maneiras|tipos|ways|kinds|types|maneras|cosas|things|coisas";
    const ME: &str = "i|we|ill|well|im|lets|eu|vou|vamos|yo|voy / a gente";
    // The past of somebody, or of something.
    let did = |w: &str| {
        let ends: &[&str] = match lang.code {
            "pt" => &["ei", "eu", "ou"],
            "es" => &["é", "ó", "í"],
            _ => &[],
        };
        let short = w.chars().count() < 4 || lang.is(w, "meu|seu|teu|ou|café|té|bebé|sofá");
        lang.is(w, "deu|fiz|fez|dio|hice|hizo") || !short && ends.iter().any(|e| w.ends_with(e))
    };
    let k = of.keys();
    let begins = |i: &Range<usize>| without_joints(&of.words, i.clone(), lang).start;
    let word = |i: &Range<usize>| k[begins(i)];
    let does = |i: &Range<usize>| orders(word(i), lang) && !acts(word(i), lang);
    let or = v
        .iter()
        .any(|i| i.start > 0 && lang.is(k[i.start - 1], lang.or) || lang.is(k[i.start], lang.or));
    // "Três regrinhas: chegou, assinou, entrou", "três orçamentos, um deu 13.800, o outro deu 11.500"
    let alike = v.iter().all(|i| begins(i) + 1 == i.end) || v.iter().all(|i| word(i) == word(&v[0]));
    if !lang.is(noun, ACTS) && !alike && v.iter().any(|i| did(word(i))) {
        return true;
    }
    let sk = s.keys();
    let told = !lang.is(noun, ACTS) && first < sk.len() && orders(sk[first], lang);
    if told && !or && v.iter().skip(1).all(does) {
        return true;
    }
    // In a sentence of its own.
    let next = !std::ptr::eq(s, of);
    let mine = |i: &Range<usize>| {
        let w = word(i);
        // "Abro el navegador y entro en mi cuenta"
        let i_do = lang.code == "es"
            && w.chars().count() > 3
            && w.ends_with('o')
            && orders(&(w[..w.len() - 1].to_string() + "a"), lang);
        i_do || takes(ME, &k[begins(i)..i.end]).is_some()
    };
    next && v.len() == 2 && lang.is(noun, HOW) && !or && (mine(&v[0]) || does(&v[0]) && does(&v[1]))
}
/// Whether what is said after the parts `v` of a sentence takes them back: "…, não garantem nada", "…, aliás,
/// quatro", "…, mas o azul acabou". `next`: the sentence after it.
fn undone(s: &Sentence, v: &[Range<usize>], n: Option<usize>, next: Option<&Sentence>, lang: &Lang) -> bool {
    const GONE: &str =
        "acabou|acabaram|esgotou|esgotaram|falta|gone|sold|longer|anymore|acabó|acabaron|agotó|agotaron";
    const BAD: &str = "inútil|inúteis|bobagem|besteira|furada|useless|waste|nonsense|inútiles|tonterías";
    /// What may be said before the word that says no.
    const THEY: &str =
        "eu|você|vocês|cê|ele|ela|eles|elas|isso|nós / a gente / i|you|he|she|it|they|we|that|this / \
                        yo|tú|él|ella|ellos|ellas|usted|ustedes|nosotros|eso";
    const ARE: &str =
        "é|são|foi|foram|está|estão|tá|tão|vai|vão|is|are|was|were|will|would|can|could|do|does|\
                       did|may|might|es|son|fue|fueron|está|están|va|van";
    const NOT_ONE: &str = "nenhum|nenhuma|none|neither|ninguno|ninguna";
    /// "…, que ninguém mais oferece" does not take them back.
    const NOBODY: &str = "ninguém|nobody|nadie";
    const THEM: &str = "isso|nenhum|nenhuma|eles|elas|them|those|these|that|any|eso|ellos|ellas";
    /// What may be between the word that says no and its verb.
    const BETWEEN: &str = "me|te|se|lhe|nos|vos|mais|le|les|lo|la|los|las|más|ya|really|even|ever";
    /// Before another number, said on its own: "aliás, quatro".
    const OOPS: &str =
        "aliás|ops|opa|não|digo|bom|bueno|no|perdón|actually|sorry|wait|well|oops / ou melhor / \
                        quer dizer / na verdade / mejor dicho / en realidad / i mean / make that";
    const NONE: &str = "nenhum|nenhuma|nada deles|delas|disso|desses|dessas / none|nothing|neither of them|\
                        these|those|that|this / ninguno|ninguna|nada de ellos|ellas|eso|esto|estos|estas";
    let no = match lang.code {
        "pt" => "não|nunca|jamais|nem|ninguém|nenhum|nenhuma|nada",
        "es" => "no|nunca|jamás|ni|nadie|ningún|ninguno|ninguna|nada|tampoco",
        _ => {
            "not|no|never|nobody|none|nothing|neither|cannot|hardly|barely|dont|doesnt|didnt|isnt|arent|\
             wasnt|werent|cant|couldnt|wont|wouldnt|shouldnt|havent|hasnt|aint"
        }
    };
    // In English it has to be the verb: "no credit card required" says nothing of them.
    let says_no = match lang.code {
        "en" => {
            "not|never|cannot|hardly|barely|dont|didnt|arent|werent|cant|couldnt|wont|wouldnt|shouldnt|havent|aint"
        }
        _ => no,
    };
    let there = |k: &[&str]| takes(FINE, k).is_some() || (0..k.len()).any(|i| takes(KEPT, &k[i..]).is_some());
    let k = s.keys();
    let named = |w: &&str| !lang.is_weak(w) && v.iter().any(|i| k[i.clone()].contains(w));
    let between = v[0].start + 1..v[v.len() - 1].start;
    let each = between
        .into_iter()
        .any(|i| s.words[i - 1].stop.is_some() && lang.is(k[i], WHICH));
    let mut at = s.clause(v[v.len() - 1].end - 1).end;
    // Further than this it is of something else.
    let mut near = 2;
    while at < k.len() {
        let c = at..s.clause(at).end;
        at = c.end;
        let from = without_leads(&s.words, c.clone(), lang).start;
        let said = &k[from..c.end];
        // "Aliás, | quatro", but not "o profissional, que é 59"
        let alone = c.start + takes(OOPS, &k[c.clone()]).filter(|n| *n < c.len()).unwrap_or(0);
        let count = number(s, alone, lang).filter(|(x, taken)| alone + taken == c.end && *x <= 10.0);
        let count = count.is_some_and(|(x, _)| n.is_some_and(|n| x != n as f64));
        // "Não, | quatro", but not "não precisa de mais nada" or "no contracts"
        let corrects = |k: &[&str]| {
            let whole = |n: usize| n == k.len() || !lang.is(k[n - 1], lang.not) && k[n - 1] != "no";
            takes(lang.corrects, k).is_some_and(|n| n > 0 && whole(n))
        };
        if count || corrects(&k[c.clone()]) || corrects(said) {
            return true;
        }
        let who = takes(THEY, said).filter(|n| *n < said.len()).unwrap_or(0);
        let told = &said[who..];
        // "Não tem segredo", "isso não é difícil"
        if said.is_empty() || there(said) || takes(FINE, told).is_some() {
            continue;
        }
        let has = |list: &str| said.iter().any(|w| lang.is(w, list));
        let gone = has(GONE) || has("existe|existem|exists|exist|existen") && has(no);
        let then = |list: &str| told.get(1).is_some_and(|w| lang.is(w, list));
        // "Não garantem nada", "a gente não faz", but not "não usei fórmula nenhuma".
        let of_them = || {
            let more = told[1..].iter().skip_while(|w| lang.is(w, BETWEEN)).count();
            let more = &told[told.len() - more..];
            let verb = more.first().filter(|w| **w != "tem");
            let theirs = match lang.code {
                "pt" => verb.is_some_and(|w| w.ends_with('m') || w.ends_with("ão")),
                "es" => verb.is_some_and(|w| w.ends_with('n')),
                // "Don't overthink it" is one more thing to do.
                _ => who == 0 && (told[0] != "dont" || !told_to_do(&k[v[0].clone()], lang)),
            };
            // "Eu não uso", "we don't need them", but not "no contracts"
            let short = more.len() < 2 || more.len() == 2 && lang.is(more[1], THEM);
            let short = short && !(lang.code == "en" && told[0] == "no");
            // "Me gustó la pantalla, pero no el precio"
            let of = [links(lang), with(lang), lang.to];
            let of = |w: &str| of.iter().any(|l| lang.is(w, l));
            let other = told.get(1).is_some_and(|w| of(w) && !lang.is(w, BETWEEN));
            !other && (short || theirs && lang.is(told[0], says_no) || lang.is(told[0], NOT_ONE))
        };
        // "Que você não pode levar", but not "which is you pay the smallest first and don't worry", nor "a
        // fraca, que é um nome, e a forte, que ninguém lembra".
        let of_all = !each && (c.start..=from).any(|i| lang.is(k[i], "que|which|that"));
        // "Guarantee nothing"
        let nobody = of_all && lang.is(told[0], NOBODY);
        let denied = lang.is(told[0], no) && !nobody && of_them()
            || lang.is(told[0], ARE) && (then(no) || then(lang.turns) || then(BAD))
            || (then(NOT_ONE) || then("nada|nothing")) && told.len() < 4;
        let which = of_all && said.iter().take(5).any(|w| lang.is(w, no) && !lang.is(w, NOBODY));
        if gone && said.iter().any(named) || near > 0 && (denied || which) {
            return true;
        }
        near = near.max(1) - 1;
    }
    next.is_some_and(|s| {
        let k = s.keys();
        let k = &k[without_leads(&s.words, 0..k.len(), lang)];
        takes(NONE, k).is_some() && !there(k)
    })
}
/// The parts `v` of a sentence, each one in its line when it is said, and when that is.
fn lines(s: &Sentence, v: &[Range<usize>], kicker: String, icon: &str) -> (Highlight, Vec<Us>) {
    let lines: Vec<String> = v.iter().map(|i| say(&s.words[i.clone()])).collect();
    let what = Highlight {
        look: HighlightLook::List,
        kicker,
        text: lines.join("\n"),
        icon: icon.into(),
        ..Highlight::default()
    };
    (what, v.iter().map(|i| s.words[i.start].at.start).collect())
}
/// `at`: all that is said of them.
fn list(score: f32, s: &Sentence, v: &[Range<usize>], at: Range<usize>, lang: &Lang) -> Draft {
    let (what, beats) = lines(s, v, String::new(), "list-checks");
    Draft::new(score, s, at, what, beats, lang)
}
/// The same, when what is left out between them is only said in passing: "o preço, porque sem preço ninguém
/// compra, o prazo".
fn told(
    score: f32,
    s: &Sentence,
    v: &[Range<usize>],
    at: Range<usize>,
    kicker: String,
    icon: &str,
    lang: &Lang,
) -> Draft {
    let v: Vec<_> = v.iter().map(|i| once(s, i.clone(), lang)).collect();
    let (what, beats) = lines(s, &v, kicker, icon);
    let whole = |i: &Range<usize>| s.clause(i.start).start..s.clause(i.end - 1).end;
    let said: BTreeSet<usize> = v.iter().flat_map(whole).collect();
    let turned = said
        .iter()
        .filter(|i| lang.is(&s.words[**i].key, lang.turns))
        .count();
    let shown = turns(&what.text, lang);
    if turned > shown || depends(&s.words, at.end, lang) {
        return Draft::new(score - 20.0, s, at, what, beats, lang);
    }
    Draft::denying(score, s, at, what, beats)
}
/// How many of the words `r` only say which part comes now: "primeiro", "e depois", "por fim". `None` when
/// what comes after them belongs to them: "depois de medir a parede", "primeiro mês grátis", "next week".
fn turn(s: &Sentence, k: &[&str], r: Range<usize>, said: &str, lang: &Lang) -> Option<usize> {
    const TOP: &str = "de tudo|todos|todas|todo / of all";
    /// What there may be a first or a last one of.
    const NOUNS: &str =
        "mês|semana|dia|aula|vez|ano|parcela|hora|encontro|módulo|fase|semestre|trimestre|bimestre|turno|\
         tempo|andar|lugar|round|gol|filho|filha|emprego|cliente|salário|capítulo|episódio|bloco|month|\
         months|week|weeks|weekend|day|days|lesson|time|year|years|hour|class|minute|night|name|half|\
         quarter|place|floor|impression|aid|person|semester|game|job|kid|coat|trip|episode|chapter|again|\
         mes|día|clase|año|semana|cuota|piso|juego|hijo|hija|episodio";
    /// These say which one of them it is, unless it is said of what: "primeira coisa: …".
    const ONES: &str = "primeira|primera";
    /// So may these: "primeiro semestre", "next Tuesday".
    const EITHER: &str = "primeiro|primero|first|next|last";
    let n = takes(said, k.get(r.clone())?)?;
    let at = r.start + n;
    if at >= r.end || s.words[at - 1].stop.is_some() {
        return Some(n);
    }
    let of = match lang.code {
        // "Depois dessa tela você escolhe a foto"
        "pt" => {
            "de|do|da|dos|das|desse|dessa|desses|dessas|deste|desta|disto|dele|dela|deles|delas|daquele|\
             daquela"
        }
        "es" => "de|del",
        _ => "of",
    };
    let top = takes(TOP, &k[at..]).is_some();
    let of = lang.is(k[at], of) && !top;
    // "Depois que secar você lixa"
    let since = lang.is(k[at - 1], "depois|ya|luego|después") && k[at] == "que";
    let one = lang.is(k[at - 1], ONES) && !lang.is(k[at], lang.step) && !lang.is(k[at], IS);
    let which = lang.is(k[at - 1], EITHER) && !top && !comes_then(&k[at..r.end], lang);
    (!of && !since && !one && !which && !lang.is(k[at], NOUNS)).then_some(n)
}
/// Whether the words `k`, right after "primeiro" or "next", are what comes then: "você abre", "lava a mão",
/// "o preço". Or that is said of them: "primeiro semestre a gente vendeu pouco", "first draft is always bad".
fn comes_then(k: &[&str], lang: &Lang) -> bool {
    const BEING: &str = "é|são|foi|era|foram|is|are|was|were|es|son|fue|fueron";
    // What nobody says that of, and then what may be after a verb.
    let (begins, after) = match lang.code {
        "pt" => (
            "o|a|os|as|um|uma|uns|umas|meu|minha|meus|minhas|seu|sua|seus|suas|nosso|nossa|esse|essa|este|\
             esta|esses|essas|ele|ela|eles|elas|isso|isto|me|te|se|ninguém|todo|toda|todos|todas|cada|quem|\
             tudo|não|nunca|só|bem|muito|quando|enquanto|que|com|sem|em|no|na|nos|nas|num|numa|pra|pro|para|\
             por|pelo|pela|ao|à|porque|é|foi|era|são|vem|veio|vêm|vai|vou|vamos|tem|teve|temos|tinha|\
             precisa|lá|aqui|aí|logo|já",
            "o|a|os|as|um|uma|meu|minha|seu|sua|esse|essa|tudo|isso|ele|ela|bem",
        ),
        "es" => (
            "el|la|los|las|un|una|unos|unas|mi|mis|tu|tus|su|sus|este|esta|ese|esa|él|ella|ellos|ellas|\
             usted|ustedes|yo|tú|nosotros|eso|esto|lo|le|les|me|te|se|nos|nadie|todo|toda|todos|todas|cada|\
             quien|no|nunca|solo|sólo|bien|muy|porque|cuando|si|mientras|que|con|sin|en|para|por|es|fue|era|\
             son|viene|vino|va|voy|vamos|hay|tiene|tienes|tengo|tenemos|ya|a",
            "el|la|los|las|un|una|mi|tu|su|ese|esa|todo|eso|bien",
        ),
        _ => (
            "the|a|an|my|your|our|his|her|their|this|that|these|those|it|its|he|she|they|im|youre|youll|\
             youd|ill|were|well|theyll|theres|there|nobody|everybody|everyone|somebody|someone|not|dont|\
             never|always|just|only|because|if|when|once|while|with|is|was|comes|came|goes|went|lets|let|up|\
             off|all|some|make|do|have|get|go|put|take",
            "the|a|an|it|them|your|my|our|up|out|down|off|everything|all",
        ),
    };
    let ends = |w: &str, list: &[&str]| w.chars().count() > 4 && list.iter().any(|e| w.ends_with(e));
    let Some(first) = k.first() else {
        return true;
    };
    let next = k.get(1).copied().unwrap_or_default();
    // "Primeiro corte é sempre reto", "first try we failed"
    let of_it = lang.is(next, BEING) || k.len() > 1 && takes(lang.subjects, &k[1..]).is_some();
    let verb = match lang.code {
        "pt" => ends(first, &["ei", "amos", "emos", "imos", "ando", "endo", "indo"]),
        "es" => ends(
            first,
            &["é", "amos", "emos", "imos", "aste", "iste", "ando", "endo"],
        ),
        _ => ends(first, &["ed"]),
    };
    let done_to = lang.is(next, after) && !lang.is_weak(first);
    let who = takes(lang.subjects, k).is_some();
    who || lang.is(first, begins)
        || lang.is(first, lang.step)
        || !of_it && (orders(first, lang) || verb || done_to)
}
/// "Clica aqui, clica aqui, clica nesse outro": who only reads it learns nothing. And "duas regras que ninguém,
/// ninguém, segue" says one thing with force.
fn distinct(s: &Sentence, v: &[Range<usize>], lang: &Lang) -> bool {
    const NOBODY: &str = "ninguém|nunca|sempre|nada|tudo|todos|nobody|never|always|nothing|everything|nadie|\
                          siempre|todo";
    let k = s.keys();
    let new = |i: usize| v[..i].iter().all(|p| k[p.clone()] != k[v[i].clone()]);
    let again = |i: usize| {
        let last = if i > 0 { v[i - 1].clone() } else { 0..v[0].start };
        let this = &k[v[i].clone()];
        k[last].ends_with(this) && (this.len() > 1 || this.iter().any(|w| lang.is(w, NOBODY)))
    };
    (0..v.len()).all(|i| new(i) && !again(i))
}
/// Whether all the parts `v` are said of the first one: "three things. The first one is the demo, so do that a
/// year before, not two months before".
fn of_the_first(s: &Sentence, v: &[Range<usize>], lang: &Lang) -> bool {
    let k = s.keys();
    // "A primeira é", "the first one is", but not "don't buy anything the first month".
    let clause = s.clause(v[0].start).start..v[0].end;
    let from = without_leads(&s.words, clause, lang).start;
    let the = lang.is(k[from], "o|a|the|my|el|la") && from + 2 < k.len();
    let first = the && lang.is(k[from + 1], lang.ordinals[0]) && {
        let named = [IS, lang.step].iter().any(|l| lang.is(k[from + 2], l));
        named || s.words[from + 1].stop.is_some()
    };
    let next = |i: usize| {
        let nth = lang.ordinals[1..].iter().any(|o| lang.is(k[i], o));
        nth || takes(lang.next, &k[i..]).is_some() || takes(OTHER, &k[i..]).is_some()
    };
    let begins = |i: &Range<usize>| s.clause(i.start).start..i.end.min(s.clause(i.start).start + 5);
    first && !v[1..].iter().any(|i| begins(i).any(next))
}
/// Where what is told begins, after the "primeiro" before word `at`: "primeiro | de tudo", "a primeira |
/// coisa que eu faço é", "a terceira, | que muita gente pula, é".
fn after_name(s: &Sentence, mut at: usize, lang: &Lang) -> usize {
    const TOP: &str = "de tudo|todos|todas|todo / mais? nada / of all / off / que nada|todo";
    let start = at;
    let k = s.keys();
    let is = |i: usize, list: &str| k.get(i).is_some_and(|w| lang.is(w, list));
    let joined = |i: usize| i > 0 && s.words[i - 1].stop.is_none();
    at += takes(TOP, &k[at.min(k.len())..]).unwrap_or(0);
    let noun = joined(at) && is(at, lang.step);
    at += usize::from(noun);
    // "A primeira coisa que eu faço é", "lo primero que haces es"
    let what = noun || at > 1 && k[at - 2] == "lo";
    if what && joined(at) && is(at, "que|that|you|i|we") {
        let end = s.clause(at).end;
        let after = |i: usize| s.clause(i.min(k.len() - 1)).end;
        let later = [end, after(end)].into_iter().find(|i| is(*i, BE));
        at = (at..end).find(|i| is(*i, BE)).or(later).unwrap_or(at);
    }
    if !joined(at) && is(at, "que|which|that|who") {
        let end = s.clause(at).end;
        at = if is(end, BE) { end } else { at };
    }
    // "O primeiro passo vai ser | vender o carro"
    at += takes("vai|va|vão|van a? ser / will be", k.get(at..).unwrap_or_default())
        .unwrap_or(usize::from(is(at, BE)));
    // "The first step was | to quit my job"
    let to = lang.code == "en" && is(at, "to");
    let does = at > start || k.get(at + 1).is_some_and(|w| orders(w, lang));
    at + usize::from(to && does)
}
/// Whether what is said of a part is that it comes later, or that everybody knows it.
fn later(k: &[&str], lang: &Lang) -> bool {
    // "Um commit que | você sabe que tava bom" says which one it is.
    let which = |i: usize| i > 0 && lang.is(k[i - 1], WHICH);
    // "E a terceira eu esqueci"
    let forgot = k
        .last()
        .is_some_and(|w| lang.is(w, "esqueci|forgot|olvidó|olvidé"));
    forgot || (0..k.len()).any(|i| !which(i) && takes(LATER, &k[i..]).is_some())
}
/// Without who does it: "você manda o currículo", "you want to back everything up". When it is not always the
/// same who does it, that is part of it: "eu gravo, ele edita".
fn done(s: &Sentence, v: &mut [Range<usize>], lang: &Lang) {
    const WANT: &str =
        "you|we|i want|need|have|got to / you|we|i wanna|gotta|should|can / você|vocês|tu|cê|a gente? tem|\
         precisa que|de?";
    const WHO: &str = "ele|ela|eles|elas|he|she|they|it|its|él|ella|ellos|ellas";
    let k = s.keys();
    let who = |i: &Range<usize>| takes(lang.subjects, &k[i.clone()]).map(|n| &k[i.start..i.start + n]);
    let mut all = v.iter().filter_map(who);
    let first = all.next();
    let you = first.is_some_and(|w| lang.is(w[0], "você|vocês|cê|tu|you|tú|usted|ustedes"));
    let same = first.is_none_or(|first| all.all(|x| x == first));
    if !same || !you && v.iter().any(|i| lang.is(k[i.start], WHO)) {
        return;
    }
    for i in v {
        let k = &k[i.clone()];
        let who = takes(WANT, k).max(takes(lang.subjects, k)).unwrap_or(0);
        i.start += if who < i.len() { who } else { 0 };
    }
}
/// "Primeiro, arruma um problema de verdade, segundo, um pouquinho todo dia, e terceiro, mostra o que você
/// fez"
fn ordered(s: &Sentence, r: Range<usize>, n: Option<usize>, lang: &Lang) -> Option<Vec<Range<usize>>> {
    const WORDS: usize = 9;
    /// "Primeira semana a gente planeja": that is when, not which one of them.
    const PERIODS: &str =
        "mês|semana|dia|aula|vez|ano|parcela|hora|encontro|módulo|fase|month|week|day|lesson|time|year|hour|\
         class|mes|día|clase|año";
    const COUNTS: [&str; 5] = [
        "um|uma|one|uno|una",
        "dois|duas|two|dos",
        "três|three|tres",
        "quatro|four|cuatro",
        "cinco|five",
    ];
    const THE: &str = "na|no|nas|nos|o|a|as|os|the|el|la|lo / in the / en el|la|lo";
    let k = s.keys();
    // Where each one begins, where what it says does, and whether that is what it "is".
    let mut starts: Vec<(usize, usize, bool)> = vec![];
    let mut counted = 0;
    let mut at = r.start;
    while at < r.end {
        let clause = at..s.clause(at).end.min(r.end);
        at = clause.end;
        // "A segunda é o prazo e a terceira é a garantia"
        let ands = (clause.start + 1..clause.end).filter(|i| lang.is(k[*i], lang.and));
        for start in std::iter::once(clause.start).chain(ands) {
            let from = without_leads(&s.words, start..clause.end, lang).start;
            let from = from + takes(THE, &k[from.min(k.len())..]).unwrap_or(0);
            // "Number one, mute your mic"
            let from = from + takes("number|número", &k[from.min(k.len())..]).unwrap_or(0);
            if from >= clause.end {
                continue;
            }
            let i = starts.len();
            let nth = lang.ordinals.get(i).is_some_and(|o| lang.is(k[from], o));
            // "Na última conversa com o gestor", "uma, não deixa pra última hora, e duas, …"
            let ends = n.is_some_and(|n| i > 0 && i + 1 == n);
            let last = ends && lang.is(k[from], "último|última|last");
            let count = COUNTS.get(i).is_some_and(|c| lang.is(k[from], c));
            // "One, light, two, sound, three image": is it the third, or are there three of them? But not
            // "first, …, second, add two eggs and three cups of milk", nor "three is ideal, and three, image".
            let more = i > 1 && counted == i && n.is_none_or(|n| i < n);
            let more = more && (start == clause.start || lang.is(k[from - 1], "number|número"));
            let next = k.get(from + 1);
            let many = || next.is_some_and(|w| w.ends_with('s') || lang.is(w, IS) || lang.is(w, "o|ou|or"));
            if count && more && s.words[from].stop.is_none() && !many() {
                return None;
            }
            let count = count && s.words[from].stop.is_some();
            // "First open the report, second choose the period, and finally check the numbers"
            let closing =
                turn(s, &k, from..clause.end, lang.next, lang).filter(|n| ends && from + n < clause.end);
            if let Some(n) = closing.filter(|_| !last) {
                starts.push((start, from + n, false));
            } else if nth || last || count {
                if s.words[from].stop.is_none() && k.get(from + 1).is_some_and(|w| lang.is(w, PERIODS)) {
                    return None;
                }
                let at = after_name(s, from + 1, lang);
                counted += usize::from(count);
                starts.push((start, at, lang.is(k[at - 1], BE)));
            }
        }
    }
    // "Primeiro andar é a recepção, segundo andar é o consultório": those are not the first and the second of
    // what is told.
    let named = |x: &(usize, usize, bool)| k.get(x.1).filter(|_| s.words[x.1 - 1].stop.is_none() && !x.2);
    let floor = starts.first().and_then(named);
    let floor = floor.filter(|w| !lang.is_weak(w) && !told_to_do(&[**w], lang));
    if starts.len() > 1 && floor.is_some() && starts.iter().all(|x| named(x) == floor) {
        return None;
    }
    // "…, três, a cor, é isso"
    let mut end = starts
        .last()
        .map_or(r.end, |x| s.clause(x.1.min(k.len() - 1)).end);
    while end < r.end && !s.closes(&(end..s.clause(end).end)) {
        end = s.clause(end).end;
    }
    let ends = starts.iter().skip(1).map(|x| x.0).chain([end.min(r.end)]);
    let part = |(x, end): (&(usize, usize, bool), usize)| {
        let mut r = x.1..end.max(x.1 + 1).min(k.len());
        let first = s.clause(r.start).end;
        if first < r.end && rates(&k[r.start..first], lang) {
            r.start = first + usize::from(lang.is(k[first], BE));
        }
        // "Turn your camera on"
        let whole = without_leads(&s.words, r.start..s.clause(r.start).end.min(r.end), lang);
        let whole =
            Some(whole).filter(|r| (2..=WORDS).contains(&r.len()) && has_content(&s.words[r.clone()], lang));
        // "Com o arquivo aberto, você clica em exportar"
        let told = |e: &Range<usize>| e.end <= end && (e.end == end || !narrows(&k[e.clone()], lang));
        whole.or_else(|| excerpt(&s.words, r, WORDS, lang)).filter(told)
    };
    let mut v: Vec<_> = starts.iter().zip(ends).map(part).collect::<Option<_>>()?;
    if v.iter().any(|p| later(&k[p.clone()], lang)) {
        return None;
    }
    done(s, &mut v, lang);
    // "O primeiro é caro, o segundo é ruim": of what?
    let bare = v.iter().zip(&starts).all(|(p, x)| p.len() == 1 && x.2);
    (v.len() >= 2 && n.is_none_or(|n| n == v.len()) && !bare && distinct(s, &v, lang)).then_some(v)
}
/// "Quem eu sou, o que aconteceu, o que eu quero e em que tom": the parts of one question.
pub fn asked(s: &Sentence, lang: &Lang, out: &mut Vec<Draft>) {
    const WORDS: usize = 6;
    /// The last ones may be longer, when it is clear that they are questions.
    const LAST: usize = 8;
    const TURNS: &str = "porque|pois|mas|porém|agora|because|cause|but|now|pues|pero|ahora";
    let k = s.keys();
    if s.question {
        return;
    }
    // Where each one begins: after a comma, or after the "and" of the last one.
    let begins = |i: usize| takes(lang.asks, &k[i..]).is_some_and(|n| i + n < k.len() + 1);
    let mut v: Vec<Range<usize>> = vec![];
    let mut at = 0;
    while at < k.len() {
        let clause = at..s.clause(at).end;
        at = clause.end;
        let and = (clause.start + 1..clause.end.saturating_sub(1))
            .find(|i| lang.is(k[*i], lang.and) && begins(i + 1));
        let parts = match and {
            Some(i) => vec![clause.start..i, i + 1..clause.end],
            None => vec![clause],
        };
        for p in parts {
            let from = without_leads(&s.words, p.clone(), lang).start.min(p.end - 1);
            let from = if begins(p.start) { p.start } else { from };
            // "…, porque quanto vendeu todo mundo sabe" is not one more of them.
            if k[p.start..from].iter().any(|w| lang.is(w, TURNS)) {
                v.clear();
                continue;
            }
            // The first one comes after the verb: "eu sempre falo quem eu sou".
            let first = || (p.start..p.end).find(|i| begins(*i)).filter(|_| v.is_empty());
            match Some(from).filter(|i| begins(*i)).or_else(first) {
                Some(i) if p.end - i <= if v.len() < 3 { WORDS } else { LAST } => v.push(i..p.end),
                // One of them that cannot be read is missing.
                Some(_) if v.len() >= 3 => return,
                _ if v.len() >= 3 => at = k.len(),
                _ => v.clear(),
            }
        }
    }
    let fine = |p: &Range<usize>| p.len() >= 2;
    if !(3..=6).contains(&v.len()) || v.iter().filter(|p| fine(p)).count() + 1 < v.len() {
        return;
    }
    // "Quando você clica aqui, o que aparece é isso, como vocês podem ver" is one sentence, and asks nothing.
    const SO: &str = "é|são|foi|era|tá|está|is|are|was|were|es|son|fue";
    const JOINS: &str = "que|quando|onde|that|when|where|cuando|donde";
    const PASSING: &str = "como vocês|você|dá .. ver / como eu? já? falei|disse|mostrei|expliquei|comentei \
                           / como todo|todos|sempre|diz|dizem / which is|was|means / como pueden|puedes|ven \
                           .. ver / como les|te? decía|dije|mostré|expliqué / como a? todos|siempre|dice|\
                           dicen";
    const TIMES: &str = "quando|onde|como|when|where|cuando|donde";
    let told = |p: &Range<usize>| {
        let asks = takes(lang.asks, &k[p.clone()]).unwrap_or(0);
        let is = |i: usize| lang.is(k[i], SO) && !lang.is(k[i - 1], JOINS);
        (p.start + asks + 1..p.end.saturating_sub(1)).any(is) || takes(PASSING, &k[p.clone()]).is_some()
    };
    let last = v[v.len() - 1].start;
    let and = (v[v.len() - 2].end..last).any(|i| lang.is(k[i], lang.and) || lang.is(k[i], lang.or));
    if v.iter().any(told) || !and && lang.is(k[v[0].start], TIMES) {
        return;
    }
    let at = v[0].start..v[v.len() - 1].end;
    out.push(list(4.0, s, &v, at, lang));
}
/// Whether one of them can be read alone: "abre o relatório", "salva", but not "calma".
fn says(s: &Sentence, p: &Range<usize>, lang: &Lang) -> bool {
    has_content(&s.words[p.clone()], lang) && (p.len() >= 2 || told_to_do(&s.keys()[p.clone()], lang))
}
/// Whether the words `r`, beside what is told step by step, say that it is not done so: "nunca faça assim",
/// "muita gente faz errado".
fn amiss(s: &Sentence, r: Range<usize>, lang: &Lang) -> bool {
    const WRONG: &str =
        "errado|errada|errados|erradas|contrário|incorreto|wrong|backwards|incorrecto|mal|revés";
    /// What it is said of.
    const SO: &str =
        "assim|jeito|forma|maneira|modo|ordem|faça|façam|faz|fazer|fazem|like|way|order|do|doing|así|\
                      manera|orden|hagas|hagan|haga|hacer|hace|hacen";
    const WAY: &str = "assim|jeito|forma|maneira|modo|ordem|like|way|order|así|manera|orden";
    const THIS: &str = "é? isso|isto / it|this|that|which / eso|esto";
    const NOT: &str = "não|not|dont|doesnt|didnt|isnt|arent|no";
    /// "Se você não sabe fazer, …", "pra quem nunca fez, …"
    const WHO: &str =
        "quem|who|quien|quienes / pra|para|for quem|quien|quienes|those|people|anyone / se|quando / \
                       if|when / si|cuando";
    let k = s.keys();
    let mut at = r.start;
    while at < r.end {
        let c = at..s.clause(at).end.min(r.end);
        at = c.end;
        let said = &k[without_leads(&s.words, c.clone(), lang)];
        let at = |list: &str| k[c.clone()].iter().position(|w| lang.is(w, list));
        let has = |list: &str| at(list).is_some();
        let who = takes(WHO, said).is_some();
        // "Se não aparecer desse jeito, …", "if you don't do it this way, it breaks"
        if who && has(WAY) && at(NOT).is_some_and(|n| Some(n) < at(WAY)) {
            return false;
        }
        // But "se você fizer assim dá errado"
        let denied = has(lang.turns) && (has(SO) || takes(THIS, said).is_some()) && (has(WAY) || !who);
        let wrong = has(WRONG) && (has(SO) || !who);
        if (wrong || denied) && takes(FINE, said).is_none() {
            return true;
        }
    }
    false
}
/// The steps `r` of a sentence, with what is said before and after them, in it and beside it.
fn done_so(s: &Sentence, r: Range<usize>, beside: [Option<&Sentence>; 2], lang: &Lang) -> bool {
    /// "Quer perder dinheiro? Primeiro, …"
    const HOW: &str = "como|receita|quer|how|want|wanna|cómo|quieres|receta";
    let bad = beside[0].is_some_and(|s| {
        let k = s.keys();
        k.iter().any(|w| lang.is(w, HOW)) && fails(&k, lang)
    });
    !bad && !amiss(s, 0..r.start, lang)
        && !amiss(s, r.end..s.words.len(), lang)
        && !beside
            .into_iter()
            .flatten()
            .any(|s| amiss(s, 0..s.words.len(), lang))
}
/// "Primeiro separa os dados, depois calcula, aí pergunta quantas respostas tem", "first you open the app,
/// then you pick a photo and finally you share it"
pub fn sequence(s: &Sentence, beside: [Option<&Sentence>; 2], lang: &Lang, out: &mut Vec<Draft>) {
    if s.question {
        return;
    }
    if let Some((first, v)) = in_turn(s, 0..s.words.len(), lang) {
        let at = first..v[v.len() - 1].end;
        let fine = (3..=6).contains(&v.len()) && v.iter().all(|p| says(s, p, lang));
        if !fine || !done_so(s, at.clone(), beside, lang) {
            return;
        }
        // "Receita pra perder dinheiro na bolsa: | primeiro compra na alta, …" says why nobody should.
        let over = without_leads(&s.words, 0..first, lang);
        if !fails(&s.keys()[over.clone()], lang) {
            out.push(list(4.2, s, &v, at, lang));
        } else if over.len() <= TITLE_WORDS && letters(&s.words[over.clone()]) <= TITLE {
            let mut d = list(4.2, s, &v, over.start..at.end, lang);
            d.what.kicker = say(&s.words[over]);
            out.push(d);
        }
    }
}
/// Whether what comes after the words `k` is not what somebody should do: "receita pra perder dinheiro", "how
/// to ruin a video", "antigamente era assim". But not "como não perder dinheiro", nor "perder peso".
fn fails(k: &[&str], lang: &Lang) -> bool {
    const BAD: &str =
        "bad|worst|ruim|ruins|pior|piores|malo|malos|mala|malas|peor|peores|mau|maus|acabar|acaba|acabam|\
         antigamente|antes|before|used|antiguamente|perder|perde|perdem|estragar|estraga|estragam|falir|fale|\
         quebrar|quebra|quebram|matar|mata|matam|arruinar|arruína|destruir|destrói|errar|fracassar|queimar|\
         espantar|afastar|piorar|enganar|roubar|endividar|lose|loses|losing|ruin|ruins|ruining|kill|kills|\
         killing|break|breaks|breaking|destroy|destroys|fail|fails|waste|wastes|burn|scare|worse|scam|steal|\
         bankrupt|broke|pierde|pierden|arruinar|arruina|matar|romper|quebrar|destruir|fracasar|quemar|\
         espantar|empeorar|estafar|robar|engañar";
    const GOOD: &str =
        "peso|gordura|barriga|calorias|medo|vergonha|timidez|fome|sede|gelo|recorde|evitar|parar|deixar|\
         weight|fat|belly|calories|fear|ice|record|avoid|stop|without|habit|grasa|miedo|hambre|hielo|dejar";
    let has = |list: &str| k.iter().any(|w| lang.is(w, list));
    has(BAD) && !has(GOOD) && !has(lang.turns)
}
/// "Primeiro, abra o relatório. Depois, escolha o período. Por fim, confira os números.": the same, with a
/// sentence for each one.
pub fn sequences(all: &[Sentence], lang: &Lang, out: &mut Vec<Draft>) {
    const MOST: usize = 6;
    /// "Aí" and "então" begin any sentence.
    const THEN: &str =
        "e? depois disso? / e? em seguida / and? then|next / and? after that / y? luego|después";
    const LAST: &str =
        "e? por fim|último / e? no fim|final / e? finalmente / and? finally|lastly / y? por último|fin / \
                        y? al final / y? finalmente";
    let begins = |s: &Sentence, with: &str| {
        let k = s.keys();
        !s.question && turn(s, &k, 0..k.len(), with, lang).is_some_and(|n| n < k.len())
    };
    let mut at = 0;
    while at < all.len() {
        let first = at;
        at += 1;
        if !begins(&all[first], lang.first) {
            continue;
        }
        at += all[at..]
            .iter()
            .take(MOST - 1)
            .take_while(|s| begins(s, THEN))
            .count();
        if !all.get(at).is_some_and(|s| begins(s, LAST)) {
            continue;
        }
        at += 1;
        let s = together(&all[first..at]);
        let Some((from, v)) = in_turn(&s, 0..s.words.len(), lang) else {
            continue;
        };
        let before = first.checked_sub(1).map(|i| &all[i]);
        let told = from..v[v.len() - 1].end;
        let fine = (3..=MOST).contains(&v.len()) && v.iter().all(|p| says(&s, p, lang));
        if !fine || !done_so(&s, told.clone(), [before, all.get(at)], lang) {
            continue;
        }
        let mut d = list(4.2, &s, &v, told, lang);
        // "São três passos.", but not "essa receita rende três porções."
        let said = before.and_then(|s| Some((s, announces(s, lang)?)));
        let said = said.filter(|(s, (name, n))| {
            let says = |w: &Tok, list: &str| lang.is(&w.key, list);
            *n == v.len() && says(s.words[name.end - 1], DONE) && !s.words.iter().any(|w| says(w, lang.turns))
        });
        if let Some((s, (name, _))) = said {
            d.what.kicker = say(&s.words[name]);
        }
        out.push(d);
    }
}
/// Sentences said one after the other, as one.
fn together<'a>(these: &[Sentence<'a>]) -> Sentence<'a> {
    Sentence {
        words: these.iter().flat_map(|s| &s.words).copied().collect(),
        forces: these.iter().flat_map(|s| &s.forces).copied().collect(),
        doubts: these.iter().flat_map(|s| &s.doubts).copied().collect(),
        looks: these.iter().any(|s| s.looks),
        busy: these.iter().map(|s| s.busy).sum::<f32>() / these.len() as f32,
        ..these[0]
    }
}
/// The parts of `r` that come one after the other, when a word says so of each one, and where the first of
/// those words is.
fn in_turn(s: &Sentence, r: Range<usize>, lang: &Lang) -> Option<(usize, Vec<Range<usize>>)> {
    const LETTERS: usize = 56;
    /// Said while somebody thinks of how to say it.
    const FILLERS: &str = "tipo|assim|like|well|okay|ok|pues|bueno";
    const THE: &str = "o|a|the|el|la|lo";
    /// "O primeiro erro é …, depois …": nobody does those.
    const BAD: &str = "erro|problema|mito|mistake|problem|error|myth";
    let k = s.keys();
    let w = &s.words[..];
    // After a mark, or where "e por fim" is said without one.
    let joined = |i: usize| {
        lang.is(k[i], lang.and)
            && turn(s, &k, i..r.end, lang.next, lang).is_some_and(|n| n > 1 && i + n < r.end)
    };
    let starts: Vec<usize> = (r.clone())
        .filter(|i| *i == r.start || w[i - 1].stop.is_some() || joined(*i))
        .collect();
    let next = |i: usize| starts.iter().copied().find(|x| *x > i).unwrap_or(r.end);
    let begins = |i: usize, with: &str| {
        let after = |i: usize| turn(s, &k, i..r.end, with, lang).map(|n| i + n);
        after(i).or_else(|| after(without_leads(w, i..r.end, lang).start))
    };
    // "O primeiro | passo é abrir o app"
    let named = |i: usize| {
        let step = k.get(i + 2).is_some_and(|w| lang.is(w, lang.step));
        let one = lang.is(k[i], THE) && w[i].stop.is_none() && (step || k[i] == "lo");
        one.then(|| begins(i + 1, lang.first)).flatten()
    };
    let (first, from) = starts
        .iter()
        .find_map(|i| Some((*i, begins(*i, lang.first).or_else(|| named(*i))?)))
        .filter(|x| x.1 < r.end && !lang.is(k[x.1], BAD))?;
    // "E aí | por último você digita a senha", "next | step, choose a photo", "depois | tipo você lixa"
    let past = |mut i: usize| {
        let joined = |i: usize| i < r.end && w[i - 1].stop.is_none();
        while joined(i) {
            let again = turn(s, &k, i..r.end, lang.next, lang).unwrap_or(0);
            let filler = usize::from(i + 1 < r.end && lang.is(k[i], FILLERS));
            match again.max(filler) {
                0 => break,
                n => i += n,
            }
        }
        match joined(i) && lang.is(k[i], lang.step) {
            true => after_name(s, i, lang),
            false => i,
        }
    };
    // "Primeiro que é caro, depois que é longe": only then is that "que" not of "depois que secar, …".
    let because = k[from] == "que";
    let since = |i: usize| {
        let that = (i..r.end.min(i + 3)).find(|i| k[*i] == "que" && lang.is(k[i - 1], "depois|después"));
        that.filter(|_| because).map(|i| i + 1)
    };
    // "Primeiro é o gerente que assina, depois é o cliente": all of them say so.
    let is = lang.is(k[from], IS) || lang.is(k[from], BE);
    let being = is && !k.get(from + 1).is_some_and(|w| acts(w, lang));
    let from = Some(after_name(s, from, lang))
        .filter(|x| !being || *x != from + 1)
        .unwrap_or(from);
    // "A primeira coisa que eu olho, …": and what is it?
    if !because && k.get(from).is_some_and(|w| lang.is(w, "que|that")) {
        return None;
    }
    let from = if k.get(from).is_some_and(|w| lang.is(w, FILLERS)) {
        past(from)
    } else {
        from
    };
    // "Desliga a luz, | o gás e a água", "apaga tudo, | menos a pasta de backup", "vinte, | no máximo trinta
    // minutos"
    let goes_on = |from: usize, end: usize| {
        let more = end < r.end && takes(lang.limits, &k[end..r.end]).is_some();
        let near = from.max(end.saturating_sub(4));
        more || end < r.end && depends(w, end, lang) || splits(w, near, end, r.end, lang)
    };
    // Where the ones begin of which a part did not fit.
    let mut short: Vec<usize> = vec![];
    let mut parts: Vec<Range<usize>> = std::iter::once(from..from).collect();
    for i in starts.iter().filter(|i| **i > first) {
        if s.closes(&(*i..next(*i))) {
            break;
        }
        // "E, | por fim, confere os números" was already read from the "e" on.
        if parts.len() > 1 && parts[parts.len() - 1].start > *i {
            continue;
        }
        if let Some(from) = begins(*i, lang.next).or_else(|| since(*i)) {
            let from = past(from);
            // "…, and then | you're done"
            if from < r.end && s.closes(&(from..next(from))) {
                break;
            }
            // "E só depois, | só depois mesmo, …"
            if from < r.end && w[from - 1].stop.is_some() && begins(from, lang.next).is_some() {
                continue;
            }
            // "Primeiro, calma, depois a gente olha o extrato", without that "calma"
            if parts.len() == 1 && parts[0].start >= *i {
                return None;
            }
            // "E só depois, só depois mesmo, você pensa no anúncio"
            let from = from + usize::from(k.get(from).is_some_and(|w| lang.is(w, "mesmo|mismo")));
            if parts.last().is_some_and(|p| p.is_empty() && parts.len() > 1) {
                parts.pop();
            }
            parts.push(from..from);
        }
        // "…, and while that's going, melt the butter"
        let meanwhile = without_leads(w, *i..r.end, lang).start;
        if k.get(meanwhile)
            .is_some_and(|w| lang.is(w, "while|enquanto|mientras"))
        {
            continue;
        }
        // What is said between two of them belongs to the first one, as far as it can be read.
        if let Some(p) = parts.last_mut() {
            let end = next((*i).max(p.start));
            if p.start == p.end || letters(&w[p.start.min(end)..end]) <= LETTERS {
                p.end = end.max(p.start);
            } else if p.end > s.clause(p.start).end || goes_on(p.start, p.end) {
                short.push(p.start);
            }
        }
    }
    if parts[0].is_empty() {
        parts[0].end = next(from).max(from);
    }
    // "Separa a farinha, o açúcar, o fermento, | o chocolate em pó e os ovos, depois bate tudo"
    if parts[..parts.len() - 1].iter().any(|p| short.contains(&p.start)) {
        return None;
    }
    for p in &mut parts {
        *p = p.start.min(r.end)..p.end.min(r.end);
        // "Primeiro que eu não gosto, depois que é caro"
        p.start += usize::from(p.len() > 2 && lang.is(k[p.start], "que"));
    }
    // After the last one somebody goes on to something else: "clica em salvar, | qualquer dúvida me chama".
    // But not in "se não funcionar, liga pra gente".
    if let Some(p) = parts.last_mut().filter(|p| p.start < p.end) {
        let one = p.start..s.clause(p.start).end.min(p.end);
        let first = k[one.start];
        let open = lang.is(first, WHEN) || lang.is(first, with(lang)) || !says(s, &one, lang);
        if !open {
            let from = p.start;
            p.end = one.end;
            while p.end < r.end && goes_on(from, p.end) {
                p.end = s.clause(p.end).end;
            }
        }
        // "Preenche os dados | e pronto"
        let done = |i: &usize| lang.is(k[*i], lang.and) && s.closes(&(*i..p.end));
        p.end = (p.start + 1..p.end).find(done).unwrap_or(p.end);
    }
    // "Primeiro, se a luz tiver vermelha": and what then?
    let when = match lang.code {
        "pt" => "se|quando|enquanto",
        "es" => "si|cuando|mientras",
        _ => "if|when|once|while",
    };
    let waits = |p: &Range<usize>| {
        let does = |i: usize| {
            let who = takes(lang.subjects, &k[i..p.end]).is_some();
            who || orders(k[i], lang) && !acts(k[i], lang)
        };
        let whole = (p.start + 1..p.end).any(|i| w[i - 1].stop.is_some());
        lang.is(k[p.start], when) && !whole && !(p.start + 2..p.end).any(does)
    };
    if parts
        .iter()
        .any(|p| !p.is_empty() && (waits(p) || later(&k[p.clone()], lang)))
    {
        return None;
    }
    if parts
        .iter()
        .any(|p| p.is_empty() || letters(&w[p.clone()]) > LETTERS)
    {
        return None;
    }
    done(s, &mut parts, lang);
    distinct(s, &parts, lang).then_some((first, parts))
}
/// Where something else begins to be said in the part `r` of a list: "paga depois sem | eu pagaria agora",
/// "light | light is my favorite". Its end, when nothing is. `names`: the others are only names; `alike`: in
/// one of them somebody does something too.
fn said_of_it(s: &Sentence, r: &Range<usize>, names: bool, alike: bool, lang: &Lang) -> usize {
    const VERBS: &str = "is|are|é|são|fica|ficam|es|son|queda|quedan";
    let (w, k) = (&s.words[..], s.keys());
    let silent = |i: usize| i > 0 && w[i - 1].part != w[i].part;
    // But "o que | você fez" is one thing.
    const WHAT: &str = "que|quem|como|quando|onde|se|that|what|who|when|where|how|which|if|as|than|quien|\
                        cómo|cuando|donde|si";
    let who = |i: &usize| {
        let who = takes(lang.subjects, &k[*i..r.end]).is_some_and(|n| i + n < r.end);
        who && silent(*i) && !lang.is(k[i - 1], WHAT)
    };
    let first = without_joints(w, r.clone(), lang).start;
    // "…, you pay on time, and | you leave the room clean" has nothing before it, but "…, and | I never had a
    // problem" is said of the others.
    let said = if alike {
        without_leads(w, first..r.end, lang).start
    } else {
        r.start
    };
    if let Some(at) = (said + 1..r.end).find(who) {
        return at;
    }
    // "…, and light | light is my favorite": the first of them was taken for a stutter.
    let twice = names && (r.start..=first).any(silent) && first > 0 && w[first - 1].stop.is_none();
    let verb = (first + 1..r.end).find(|i| lang.is(k[*i], VERBS));
    verb.filter(|i| twice && *i <= first + 3).unwrap_or(r.end)
}
/// The parts of an enumeration, `n` of them when it was said how many.
fn items(s: &Sentence, r: Range<usize>, n: Option<usize>, lang: &Lang) -> Option<Vec<Range<usize>>> {
    /// Longer than this it is a sentence, not a part.
    const WORDS: usize = 10;
    const LETTERS: usize = 60;
    /// With no more words than this it is the name of something.
    const SHORT: usize = 3;
    /// Said of all of them it says nothing: "é barato, é rápido".
    const BEING: &str = "é|são|is|are|its|es|son";
    const THERE: &str = "tem|há|hay|theres / there is|are";
    /// "Um curso só" is not any course, and "a regra é simples" is a sentence.
    const ONLY: &str =
        "só|somente|apenas|único|única|only|single|solo|sola|sólo|é|são|tá|está|is|are|es|son|não|not|no";
    /// With these the first word says something.
    const FIXED: &str = "de graça|manhã|tarde|noite|madrugada|qualidade|fácil|perto|longe / a seco|vapor|\
                         mão|pé|vista|prazo|jato|laser / a few|little|lot|bit|couple / um|uma|un|una pouco|\
                         litro|quilo|metro|par|poco|kilo|punhado|pitada / o|a|os|as|el|la|los|las de|do|da|\
                         dos|das|del|tuya|tuyo|mía|mío|sua|seu|minha|meu";
    /// Not one of them, but that there are more.
    const MORE: &str = "e? tal / muito|much|mucho mais|more|más / outras? coisas|coisa / outros|outras|\
                        others|otros|otras|mais|more|más|seja";
    /// What says that one of them is worth more than the others, and what may be said of it before.
    const ABOVE: &str = "principalmente|especialmente|especially|mainly / sobre todo / either";
    /// Words that go before what they are about, and with which leads something else is said: "cara de
    /// verdade".
    const OWN: &str =
        "cara|pessoal|gente|bem|bom|like|well|right|just|só|bueno|bien|solo|sólo|agora|now|ahora|olha|olhem|\
         olhe|mira|miren";
    let w = &s.words[..];
    let k = s.keys();
    let link = |w: &str| lang.is(w, links(lang));
    let clauses = parts(s, r, n, lang);
    // "Tem o governo provisório, que vai de 30 a 34, tem o constitucional, de 34 a 37, e tem o Estado Novo"
    let there = |c: &Range<usize>| takes(THERE, &k[without_leads(w, c.clone(), lang)]).is_some();
    let each = clauses.iter().filter(|c| there(&c.0)).count();
    let mut v: Vec<Range<usize>> = if each >= 2 && n.unwrap_or(each.max(3)) == each {
        clauses.into_iter().map(|c| c.0).filter(there).collect()
    } else {
        divided(s, &clauses, n, lang)?
    };
    let asks = |i: &Range<usize>| takes(lang.asks, &k[i.clone()]).is_some();
    // "Quem controla o estoque, controla o caixa" is a sentence.
    // And "se tiver sócio, papel assinado" says what then.
    let who = |i: &&Range<usize>| {
        let first = without_joints(w, (*i).clone(), lang).start;
        let then = (first..i.end - 1).any(|j| w[j].stop.is_some() && !lang.is(k[j + 1], lang.and));
        lang.is(k[first], "quem|quien|who|whoever|se|if|si|quando|when|cuando") && !then
    };
    let many = v.iter().filter(who).count();
    if n.is_none() && many > 0 && many < v.len() && !v.iter().all(asks) {
        return None;
    }
    // "Resumindo, a gente trabalha com pix, cartão e boleto": those are not three things that are said.
    if n.is_none() {
        let first = |i: &Range<usize>| without_joints(w, i.clone(), lang).start;
        let who = |i: &Range<usize>| {
            takes(lang.subjects, &k[first(i)..i.end]).is_some()
                || lang.is(k[first(i)], lang.he) && !link(k[first(i)])
        };
        let named = |i: &Range<usize>| link(k[first(i)]) && !lang.is(k[first(i)], with(lang)) && !who(i);
        let (one, rest) = v.split_first()?;
        if who(one) && (rest.iter().any(named) || rest.iter().all(|i| i.end - first(i) <= 2)) {
            return None;
        }
    }
    // "Uma é aprovar a fase, e a outra é contratar uma pessoa"
    const EACH: &str =
        "o|a|the|el|la? um|uma|outro|outra|terceiro|terceira|último|última|one|other|another|third|last|uno|\
         una|otro|otra|tercero|tercera coisa|parte|opção|thing|part|option|cosa|opción? é|is|es to?";
    // "Uma pela frente e a outra pelos fundos"
    let marks = marks(s, &v, lang);
    if let Some(n) = &marks {
        for (i, n) in v.iter_mut().zip(n) {
            i.start = without_joints(w, i.clone(), lang).start + n;
        }
    }
    // "Abrir o relatório, depois escolher o período e por fim conferir os números", but not "comprar o
    // material, depois de medir a parede", nor "last week's results, next week's launch".
    let nth = |i: &Range<usize>| lang.ordinals.iter().skip(1).any(|o| lang.is(k[i.start], o));
    if n.is_some() && !v.iter().any(nth) {
        /// These may be of what comes after them.
        const OF_IT: &str =
            "primeiro|primeira|primero|primera|first|next|last|depois|después|final|ya|aí|ahí|daí";
        const THE: &str = "o|a|os|as|um|uma|meu|minha|seu|sua|the|an|my|your|el|la|los|las|un|una|mi|tu|su";
        for (i, part) in v.iter_mut().enumerate() {
            let says = if i == 0 { lang.first } else { lang.next };
            let Some(at) = turn(s, &k, part.clone(), says, lang).map(|n| part.start + n) else {
                continue;
            };
            // "Primeiro passo é | abrir o relatório"
            let named = i == 0 && at < part.end && lang.is(k[at], lang.step);
            let at = if named { after_name(s, at, lang) } else { at };
            let who = takes(lang.subjects, k.get(at..part.end).unwrap_or_default()).unwrap_or(0);
            let clear = |at: usize| {
                let free = s.words[at - 1].stop.is_some() || !lang.is(k[at - 1], OF_IT);
                free || lang.is(k[at], THE) || told_to_do(&k[at + who..part.end], lang)
            };
            if at < part.end && !lang.is(k[at - 1], "que") && clear(at) {
                part.start = at;
            }
        }
    }
    // "Você abre o relatório, depois escolhe o período e por fim confere os números"
    let who = takes(lang.subjects, &k[v[0].clone()]).filter(|n| n + 1 < v[0].len());
    if let Some(who) = who.filter(|_| n.is_some()) {
        let does = |i: &Range<usize>| orders(k[without_joints(w, i.clone(), lang).start], lang);
        if orders(k[v[0].start + who], lang) && v[1..].iter().all(does) {
            v[0].start += who;
        }
    }
    // "A loja fecha cedo, o pedido vai amanhã, | e o frete é grátis": each one says something.
    let names = v[..v.len() - 1]
        .iter()
        .all(|i| without_joints(w, i.clone(), lang).len() <= 2);
    let begins = |i: &Range<usize>| {
        let r = without_leads(w, without_joints(w, i.clone(), lang), lang);
        let who = takes(lang.subjects, &k[r.clone()]).unwrap_or(0);
        &k[r.start..r.start + who]
    };
    let who: Vec<&[&str]> = v.iter().map(begins).collect();
    for (at, i) in v.iter_mut().enumerate().filter(|_| n.is_some()) {
        // "You pay online, and | we deliver it" are two of them, but not "you pay on time, and | I never had a
        // problem" nor "I always forget the third one".
        let nth = |w: &str| lang.ordinals.iter().any(|o| lang.is(w, o));
        let never = k[i.clone()]
            .iter()
            .any(|w| lang.is(w, "never|nunca|jamais|jamás") || nth(w));
        let does = |j: usize| who[j] == who[at] || !who[j].is_empty() && !never;
        let alike = !who[at].is_empty() && (0..who.len()).any(|j| j != at && does(j));
        i.end = said_of_it(s, i, names, alike, lang);
    }
    // "Não é o preço, não é o prazo, é o atendimento"
    let denied = v
        .iter()
        .any(|i| lang.is(k[without_joints(w, i.clone(), lang).start], lang.not));
    // "That awful screen", but not "that the price is high".
    let that = |i: &usize| k[*i] == "that" && !k.get(i + 1).is_none_or(|w| lang.is(w, lang.he) || link(w));
    for i in &mut v {
        let from = without_joints(w, i.clone(), lang).start;
        i.start = (i.start..from).find(that).unwrap_or(from);
        let leads = |i: usize| {
            lang.is(k[i], lang.leads)
                && !lang.is(k[i], OWN)
                && !that(&i)
                && !(denied && lang.is(k[i], "é|es|is|its"))
        };
        // "E aí sim cobra"
        i.start += takes("aí|ahí|então|entonces sim|sí", &k[i.clone()])
            .filter(|n| *n < i.len())
            .unwrap_or(0);
        while i.len() > 1 && leads(i.start) {
            i.start += 1;
        }
        i.start += takes(EACH, &k[i.clone()]).filter(|n| *n < i.len()).unwrap_or(0);
        i.start += takes(ABOVE, &k[i.clone()]).filter(|n| *n < i.len()).unwrap_or(0);
    }
    // "Uma é a crase, | a outra vocês me dizem"
    let other = |i: &Range<usize>| takes(OTHER, &k[i.clone()]).is_some();
    if v.iter().any(other) && !v.iter().all(other) {
        return None;
    }
    // "A gente falou de margem, de giro e de fluxo de caixa", but not "a falta de tempo e de dinheiro".
    let second = k[v.get(1)?.start];
    let alone = marks.is_none() && !lang.is(k[v[0].start], with(lang));
    if alone && lang.is(second, with(lang)) && v[1..].iter().all(|i| k[i.start] == second) {
        let first = v[0]
            .clone()
            .find(|i| k[*i] == second)
            .filter(|i| i + 1 < v[0].end)?;
        if takes(lang.subjects, &k[v[0].clone()]).is_none()
            || k[v[0].start..first].iter().any(|w| lang.is(w, lang.turns))
        {
            return None;
        }
        v[0].start = first;
    }
    // "O que aconteceu", "what happened": the question is what it is.
    for i in v.iter_mut().filter(|i| !asks(i)) {
        let now = usize::from(i.len() > 1 && lang.is(k[i.start], "agora|now|ahora"));
        i.start += takes(THERE, &k[i.start + now..i.end])
            .filter(|n| now + n < i.len())
            .map_or(0, |n| now + n);
    }
    // "A de ingredientes, a de receitas e a de preço": what they all begin with says nothing. But "sem
    // açúcar, sem glúten e sem lactose" is not a list of sugar, gluten and lactose, nor is "se tem multa, se
    // tem fidelidade" of fines.
    let says = |t: &Tok| {
        lang.is(&t.key, lang.turns) || lang.is(&t.key, lang.added) || lang.is(&t.key, "se|if|whether|si")
    };
    // And "o pão sai da mesa, o arroz vira integral" are whole sentences.
    let whole = v.iter().all(|i| i.len() > SHORT);
    let alike = |v: &[Range<usize>], n: usize| {
        v.iter()
            .all(|i| i.len() > n && k[i.start + n] == k[v[0].start + n])
    };
    let fixed = v.iter().any(|i| takes(FIXED, &k[i.clone()]).is_some()) && !(alike(&v, 0) && alike(&v, 1));
    // "Das oito às dez e das duas às quatro", "é importada, é de couro e é feita à mão": there it says
    // something. So do "no melhor a gente empata, no pior perde tudo" and "sem multa, sem fidelidade".
    let next = |list: &str| v.iter().any(|i| i.len() > 1 && lang.is(k[i.start + 1], list));
    let counts = v
        .iter()
        .any(|i| i.len() > 1 && (w[i.start + 1].is_number() || lang.counts(k[i.start + 1])));
    let being = v.iter().all(|i| lang.is(k[i.start], BEING)) && !next(with(lang)) && !next(lang.turns);
    let fixed = fixed || counts || !being && !v.iter().all(|i| link(k[i.start]));
    // "As que fazem, as que olham e as que perguntam"
    let which = next(WHICH);
    // "We sold the truck, we got a roommate, and we stopped eating out"
    if v.iter().all(|i| takes(lang.subjects, &k[i.clone()]).is_some()) {
        done(s, &mut v, lang);
    }
    let empty = |t: &Tok| !says(t) && (link(&t.key) && !whole || lang.is(&t.key, BEING));
    while !fixed
        && !which
        && v.first()
            .is_some_and(|f| !f.is_empty() && !asks(f) && empty(w[f.start]))
        && v.iter().all(|i| i.len() > 1)
        && alike(&v, 0)
    {
        v.iter_mut().for_each(|i| i.start += 1);
    }
    // "…, and that's your hours, your services and your calendar"
    if let Some(f) = v.first_mut().filter(|f| f.len() > 1 && !denied) {
        f.start += usize::from(lang.is(k[f.start], "thats|its|theyre|são|son|is|are"));
    }
    // "Juros simples, juros compostos | e se der tempo | desconto", "menos o integral". But not "RG, CPF e,
    // se for casado, certidão", nor "quanto custa, quanto demora e se tem garantia".
    let asked = v.iter().any(|i| takes(lang.asks, &k[i.clone()]).is_some());
    let given = |i: &Range<usize>| {
        let whole = !asked && !(i.start..i.end - 1).any(|j| w[j].stop.is_some());
        lang.is(k[i.start], "se|if|si|caso") && i.len() > 1 && whole
    };
    let less = |i: &Range<usize>| {
        let but = lang.is(k[i.start], "exceto|excepto|except|salvo|tirando");
        but || takes("menos o|a|os|as|el|la|los|las", &k[i.clone()]).is_some()
    };
    let given = v.iter().filter(|i| given(i)).count();
    if n.is_some() && (given > 0 && given < v.len() || v.iter().any(less)) {
        return None;
    }
    // "Um RG, um comprovante de endereço" are said better without the articles, and "o açúcar vai diminuindo
    // aos poucos" with them: all of them or none.
    let before = |i: &Range<usize>| {
        let n = k[i.clone()].iter().take_while(|w| link(w)).count();
        n.min(i.len().saturating_sub(1))
    };
    let told = |i: &Range<usize>| {
        let counts = w[i.start].is_number()
            || lang.counts(k[i.start])
            || lang.is(k[i.start], "outro|outra|other|another|otro|otra");
        // "O texto ninguém revisou" is a sentence, "a mão de obra" is not.
        let more = &k[i.start + before(i)..i.end];
        let says = more.len() == SHORT && !more.iter().any(|w| lang.is(w, with(lang)));
        counts || more.len() > SHORT || says || k[i.clone()].iter().any(|w| lang.is(w, ONLY))
    };
    let told = fixed || which || v.iter().any(told);
    if !even(s, &v, lang) {
        return None;
    }
    for i in v.iter_mut().filter(|i| !told && !asks(i)) {
        i.start += before(i);
    }
    // "It works, or it doesn't"
    let sentences = v.iter().all(|i| i.len() > 1 && lang.is(k[i.start], lang.he));
    // "Um com foto e outro sem foto"
    let wheres = v.iter().all(|i| lang.is(k[i.start], with(lang)));
    // "Quando dá, na rua"
    let when = |x: &[&Tok]| lang.is(&x[0].key, WHEN) && x[..x.len() - 1].iter().any(|t| t.stop.is_some());
    // "De manhã, na hora do almoço e depois das 6", but not "depois de medir a parede"
    let since = |x: &[&Tok]| {
        let of = |t: &&Tok| lang.is(&t.key, "de|da|do|das|dos|del");
        let when = lang.is(&x[0].key, "depois|después") && x.get(1).is_some_and(of);
        n.is_some() && when && !x.get(2).is_some_and(|t| acts(&t.key, lang))
    };
    let fine = |i: &Range<usize>| {
        let x = &w[i.clone()];
        (1..=WORDS).contains(&x.len())
            && letters(x) <= LETTERS
            && (which
                || x.iter().any(|t| !lang.is_weak(&t.key))
                || x.len() > 1 && lang.is(&x[0].key, lang.not))
            && (!lang.is(&x[0].key, lang.joints)
                || says(x[0])
                || wheres
                || when(x)
                || that(&i.start)
                || since(x))
            && (!lang.is(&x[0].key, lang.he)
                || link(&x[0].key)
                || lang.is(&x[0].key, "gente|those")
                || sentences
                || that(&i.start))
            && !later(&k[i.clone()], lang)
            && takes(MORE, &k[i.clone()]) != Some(i.len())
            && takes(lang.next, &k[i.clone()]) != Some(i.len())
            && so_on(&k[i.clone()], lang) != Some(i.len())
            // "A primeira, a segunda e a terceira"
            && !x.iter().all(|t| {
                lang.ordinals.iter().any(|o| lang.is(&t.key, o)) || lang.is(&t.key, IS) || link(&t.key)
            })
    };
    // "One, | a camera, two, | a mic", "1 abrir a conta, 2, escolher o plano", but not "38, 40 e único", "3, 6 e
    // 12 meses" nor "1, 2 e família"
    let value = |i: &Range<usize>| {
        const NUMBER: &str = "number|número";
        const ONE: &str = "um|uma|one|un|uno|una";
        let at = i.start + usize::from(i.len() == 2 && lang.is(k[i.start], NUMBER));
        let one = lang.is(k[at], ONE).then_some((1.0, 1));
        let (n, taken) = number(s, at, lang).or(one)?;
        Some((n, at + taken == i.end))
    };
    let alone = |i: &Range<usize>| value(i).is_some_and(|n| n.1);
    let which = |at: usize| {
        let nth = value(&v[at]).is_some_and(|(n, alone)| alone && (1.0..=v.len() as f64).contains(&n));
        nth && !(at > 0 && alone(&v[at - 1])) && !v.get(at + 1).is_some_and(|i| value(i).is_some())
    };
    if (0..v.len()).any(which) {
        return None;
    }
    let many = v.len() == n.unwrap_or(v.len().clamp(3, 8));
    // "1, abrir a conta": that is only which one it is.
    let any = |i: &Range<usize>| w[i.clone()].iter().any(|t| t.is_number());
    let which = (v.split_first()).is_some_and(|(f, rest)| f.len() == 1 && any(f) && !rest.iter().any(any));
    (v.len() >= 2 && many && !which && v.iter().all(fine) && distinct(s, &v, lang)).then_some(v)
}
/// Whether each part says by itself what it says after the first one: not "não pode correr, gritar e
/// empurrar", nor "respeitar o horário e o colega".
fn even(s: &Sentence, v: &[Range<usize>], lang: &Lang) -> bool {
    const THE: &str = "o|a|os|as|um|uma|the|an|el|la|los|las|un|una|meu|minha|seu|sua|my|your|mi|tu|su";
    /// None of what comes after it, one by one.
    const NO: &str = "sem|zero|without|sin|cero / nada de";
    let k = s.keys();
    // "Alugar sem contrato" is the first one alone.
    let denies = |w: &&str| lang.is(w, lang.turns) && !lang.is(w, "sem|without|sin");
    let (first, rest) = match v {
        [first, rest @ ..] if !rest.is_empty() => (first, rest),
        _ => return true,
    };
    let begins = |i: &Range<usize>| i.start + usize::from(i.len() > 1 && lang.is(k[i.start], lang.not));
    let acts = |i: &Range<usize>| acts(k[begins(i)], lang);
    // "Não medir, comprar errado e pintar por cima da umidade"
    if acts(first) && rest.iter().all(acts) {
        return true;
    }
    if acts(first) && first.len() > 1 && !rest.iter().any(acts) {
        return false;
    }
    // "Sem glúten, lactose e açúcar", "no contracts, setup fees or hidden costs"
    let no = |i: &Range<usize>| {
        takes(NO, &k[i.clone()]).is_some() || lang.code == "en" && lang.is(k[i.start], "no")
    };
    let each = rest.iter().any(|i| no(i) || k[i.clone()].iter().any(denies));
    if each || !no(first) && !k[first.clone()].iter().any(denies) {
        return true;
    }
    // "Não funciona com iPhone, iPad e Mac", but "não compra nada no primeiro mês e anota absolutamente
    // tudo".
    let few = |i: &Range<usize>| i.len() - usize::from(i.len() > 1 && lang.is(k[i.start], THE)) < 3;
    !no(first) && !rest.iter().any(few)
}
/// How many words say which of them each one is, when they all begin so: "uma pela frente, a outra pelos
/// fundos".
fn marks(s: &Sentence, v: &[Range<usize>], lang: &Lang) -> Option<Vec<usize>> {
    /// "Um litro, um quilo e outra coisa"
    const MEASURES: &str =
        "pouco|litro|quilo|metro|par|poco|kilo|punhado|pitada|dia|hora|semana|mês|ano|más|mais|more";
    let k = s.keys();
    let first = |i: &Range<usize>| without_joints(&s.words, i.clone(), lang).start;
    let n: Vec<usize> = v
        .iter()
        .map(|i| takes(MARKS, &k[first(i)..i.end]).filter(|n| first(i) + n < i.end))
        .collect::<Option<_>>()?;
    let after = |(i, n): (&Range<usize>, &usize)| k[first(i) + n];
    let last = v.last()?;
    let other = takes(OTHER, &k[first(last)..last.end]).is_some();
    let with = v.iter().zip(&n).all(|x| lang.is(after(x), with(lang)));
    let measures = v
        .iter()
        .zip(&n)
        .any(|x| lang.is(after(x), MEASURES) || lang.is(after(x), IS));
    let measures = measures
        || v.iter()
            .zip(&n)
            .any(|x| lang.is(after(x), "coisa|parte|opção|thing|part|option|cosa|opción"));
    (v.len() >= 2 && (other || with) && !measures).then_some(n)
}
/// The clauses, or where the last two parts are in one of them: "preço, prazo | e atendimento".
fn divided(
    s: &Sentence,
    clauses: &[(Range<usize>, bool)],
    n: Option<usize>,
    lang: &Lang,
) -> Option<Vec<Range<usize>>> {
    let w = &s.words[..];
    let k = s.keys();
    let inside = |c: &Range<usize>| -> Vec<usize> {
        // "Uma e meia", "trinta e cinco"
        let half = |i: usize| {
            // "An hour and a half"
            if lang.code == "en" && k[i + 1..].starts_with(&["a", "half"]) {
                return true;
            }
            let one = w[i - 1].is_number() || lang.counts(k[i - 1]) || lang.is(k[i - 1], lang.one);
            lang.is(k[i + 1], lang.half) && (one || i + 2 == c.end)
                || lang.counts(k[i - 1]) && lang.counts(k[i + 1]) && w[i - 1].stop.is_none()
        };
        // "Mais ou menos", "assar menos e mais vezes"
        const MORE: &str = "mais|más|more|menos|less";
        let about = |i: usize| lang.is(k[i - 1], MORE) && lang.is(k[i + 1], MORE) && k[i - 1] != k[i + 1];
        let joins =
            |i: &usize| (lang.is(k[*i], lang.and) || lang.is(k[*i], lang.or)) && !half(*i) && !about(*i);
        (c.start + 1..c.end.saturating_sub(1)).filter(joins).collect()
    };
    let halves = |c: &Range<usize>, at: usize| [c.start..at, at + 1..c.end];
    let whole = |c: &[(Range<usize>, bool)]| c.iter().map(|c| c.0.clone()).collect::<Vec<_>>();
    let m = clauses.len();
    let Some(n) = n else {
        let (last, before) = clauses.split_last()?;
        let mut v = whole(before);
        let short = |at: &usize| {
            let (a, b) = (at - last.0.start, last.0.end - at);
            (a <= 5 && b <= 7 || a <= 3 && b <= 11)
                && !of_both(s, last.0.start..*at, at + 1..last.0.end, lang)
        };
        match inside(&last.0).last().filter(|at| short(at)) {
            Some(at) => v.extend(halves(&last.0, *at)),
            None => v.push(last.0.clone()),
        }
        return Some(v);
    };
    // Which "e" is between the last two.
    let split = |c: &Range<usize>| {
        let all = inside(c);
        // "Depois escolhe o mês ou o ano | e por fim confere os números e salva"
        let turns = |i: &usize| turn(s, &k, *i..c.end, lang.next, lang).is_some_and(|n| n > 1);
        if let Some(at) = all.iter().copied().find(turns) {
            return Some(at);
        }
        let ors: Vec<usize> = all.iter().copied().filter(|i| lang.is(k[*i], lang.or)).collect();
        let first = without_joints(w, c.clone(), lang).start;
        let other = all
            .iter()
            .copied()
            .find(|i| takes(OTHER, &k[*i + 1..c.end]).is_some());
        // "A boa, a barata e a boa e barata"
        let other = other.or_else(|| {
            all.iter()
                .copied()
                .rfind(|i| lang.is_weak(k[first]) && k[*i + 1] == k[first])
        });
        match (&all[..], &ors[..]) {
            ([one], _) | (_, [one]) => Some(*one),
            // "Mac and cheese and fish and chips": nobody knows.
            ([.., last], _) => other.or((n > 2).then_some(*last)),
            _ => None,
        }
    };
    let two = n.checked_sub(2).filter(|i| *i < m)?;
    let at = split(&clauses[two].0);
    // "O que pergunta o preço e some, | e o que pergunta o preço e compra". But "pix, cartão ou boleto, e o
    // desconto é só no pix", "a grande e a pequena, e a pequena é da caixa de correio", "de noite eu durmo,
    // ou tento".
    let closed = m >= n && clauses[n - 1].1;
    let more = |at: usize| {
        let last = &clauses[n - 1].0;
        let from = without_joints(w, last.clone(), lang).start;
        let first = without_joints(w, clauses[0].0.clone(), lang).start;
        let same = from + 1 < last.end && k[from..from + 2] == k[first..(first + 2).min(k.len())];
        let told = |i: &usize| k[clauses[0].0.start..clauses[two].0.end].contains(&k[*i]);
        let again = (from..last.end).any(|i| !lang.is_weak(k[i]) && told(&i));
        let [a, b] = halves(&clauses[two].0, at);
        let short = a.len() <= 4 && b.len() <= 4;
        let or = lang.is(k[last.start], lang.or) && !lang.is(k[at], lang.or);
        let each = lang.is(
            k[from],
            "cada|ambos|ambas|todos|todas|each|both|all|você|you|eu|i|usted|tú|yo",
        );
        !same && (or || again || each || short && last.len() >= a.len().max(b.len()) + 2)
    };
    let early = at.filter(|at| m < n || !closed || lang.is(k[*at], lang.or) || more(*at));
    match early {
        Some(at) => {
            let mut v = whole(&clauses[..two]);
            v.extend(halves(&clauses[two].0, at));
            Some(v)
        }
        // "Lava, seca, guarda", but not "um celular, qualquer um serve, um tripé e uma luz".
        None if closed || m == n && inside(&clauses[n - 1].0).is_empty() => Some(whole(&clauses[..n])),
        None => None,
    }
}
/// Whether what is said after the name `b` is said of `a` too: "a taxa e o tempo | têm que estar na mesma
/// unidade".
fn of_both(s: &Sentence, a: Range<usize>, b: Range<usize>, lang: &Lang) -> bool {
    const THE: &str = "o|a|os|as|the|el|la|los|las|meu|minha|seu|sua|my|your|mi|tu|su";
    const THEY: &str =
        "tem|têm|são|estão|tão|tá|vão|ficam|podem|devem|precisam|valem|custam|saem|vêm|are|have|need|must|\
         should|can|will|go|come|cost|son|están|van|tienen|deben|pueden|necesitan|quedan|valen|cuestan|salen|\
         vienen";
    let k = s.keys();
    let a = without_joints(&s.words, a, lang);
    let the = |i: usize| lang.is(k[i], THE);
    let named = |r: &Range<usize>| r.len() >= 2 && the(r.start);
    a.len() == 2 && named(&a) && named(&b) && b.len() > 3 && lang.is(k[b.start + 2], THEY)
}
/// Whether the words `k` only say which of them comes now: "a mais importante", "o principal", "the
/// youngest", "a que eu mais gosto".
fn above(k: &[&str], lang: &Lang) -> bool {
    const THE: &str = "o|a|lo|el|la|the|my|meu|minha|mi";
    const ONE: &str =
        "principal|último|última|maior|menor|melhor|pior|favorito|favorita|preferido|preferida|last|\
                       best|worst|biggest|smallest|main|youngest|oldest|favorite|mejor|peor|mayor|menor";
    const MOST: &str = "mais|más|most|personal";
    const OF: &str = "de|of todas|todos|tudo|them|all all? / delas|deles|one / de ellas|ellos";
    let [the, k @ ..] = k else {
        return false;
    };
    let ends = |k: &[&str]| k.is_empty() || takes(OF, k) == Some(k.len());
    lang.is(the, THE)
        && match k {
            [one, k @ ..] if lang.is(one, ONE) => ends(k),
            [most, _, k @ ..] if lang.is(most, MOST) => ends(k),
            [that, k @ ..] => lang.is(that, "que|that") && k.len() < 6 && k.iter().any(|w| lang.is(w, MOST)),
            _ => false,
        }
}
/// Whether what comes after such a name, from word `at` on, is the last of the parts that begin with `v`: "a
/// mais importante, | a garantia". But "o mais novo, | de quatro anos" says what that one is like, and `name`
/// is that one. `None` when nobody can tell: "o mais novo, | cardiologista".
fn one_more(s: &Sentence, name: &Range<usize>, v: &Range<usize>, at: usize, lang: &Lang) -> Option<bool> {
    const THE_ONE: &str = "the one|ones / o|a|os|as|el|la|los|las que / aquele|aquela|aquel|aquella";
    /// "O pior, sem ensaio nenhum": that is it, and "o melhor, sem taxa" is what one is like.
    const BAD: &str = "pior|worst|peor";
    const NONE: &str = "não|sem|no|not|without|sin";
    /// Says how much it counts, and not what it is.
    const COUNTS: &str =
        "principal|importante|importantes|essencial|fundamental|crucial|vital|important|main|\
                          essential|key|esencial";
    let k = s.keys();
    let end = s.clause(at).end;
    let from = without_joints(&s.words, at..end, lang).start;
    let first = without_joints(&s.words, v.clone(), lang).start;
    let link = |i: usize| lang.is(k[i], links(lang)) && !lang.is(k[i], with(lang));
    let does = |i: usize, end: usize| told_to_do(&k[i..end], lang);
    let of = |i: usize| {
        let place = lang.is(
            k[i],
            "through|near|behind|across|around|between|entre|sobre|perto|cerca|atrás",
        );
        place || lang.is(k[i], with(lang)) || number(s, i, lang).is_some()
    };
    // "Contratado em maio", "starting at ninety dollars"
    let done = |i: usize| {
        let ends = |list: &[&str]| k[i].chars().count() > 4 && list.iter().any(|e| k[i].ends_with(e));
        let is = match lang.code {
            "en" => ends(&["ed", "ing"]) || lang.is(k[i], "made|bought|sold|built|known|given"),
            _ => ends(&["ado", "ada", "ido", "ida", "ados", "adas", "idos", "idas"]),
        };
        is && i + 1 < end && s.words[i].stop.is_none() && lang.is(k[i + 1], with(lang))
    };
    let says = |list: &str| k[name.clone()].iter().any(|w| lang.is(w, list));
    let bad = says(BAD) && lang.is(k[from], NONE);
    if bad || k[from] == k[first] || does(from, end) && does(first, v.end) || of(from) && of(first) {
        return Some(true);
    }
    if lang.is(k[at], WHICH) || of(from) || done(from) || takes(THE_ONE, &k[from..end]).is_some() {
        return Some(false);
    }
    match link(from) || does(from, end) {
        true => Some(true),
        // "O mais completo, | só pra quem quiser"
        false if lang.is_weak(k[from]) => Some(false),
        false => (!link(first) || says(COUNTS)).then_some(true),
    }
}
/// The clauses of `r` that may be the parts of an enumeration, `n` of them when it was said how many, and
/// whether each one begins as the last one does: "e o prazo", "a outra".
fn parts(s: &Sentence, r: Range<usize>, n: Option<usize>, lang: &Lang) -> Vec<(Range<usize>, bool)> {
    /// Nothing of what comes after "o resto" is one of them.
    const REST: &str = "e? fazendo|com|só isso|essas|esses / se você|cê|tu? fizer isso / and? doing|with \
                        that|this|those / if you do that|this|those / y? haciendo|con|solo|sólo eso|esto / \
                        con|si que? hagan|hagas|hacen|haces eso|esto";
    /// Nor is what comes out of them, unless one is missing: "e aí sim você tem um preço".
    const THEN: &str = "e|y? aí|ahí|então|entonces sim|sí";
    const ABOUT: &str = "que|which|who|whose|quien";
    /// Why, or what it is like.
    const WHY: &str = "porque|pois|because|since|sendo|tipo|like|pues|ya";
    /// The same thing in other words, and nobody knows how far that goes.
    const SAME: &str = "ou seja / quer dizer / isto é / o sea / es decir / that is / i mean";
    /// Or after one of them.
    const ASIDES: &str =
        "o? mais importante / lo más importante / most importantly / é? lógico|claro|óbvio / principalmente \
         / sobretudo / no fundo / o|a pior|melhor de todos|todas|tudo / o que eu mais? recomendo|prefiro|\
         uso / minha|meu favorita|favorito|preferida|preferido / qualquer um|uma serve|resolve / believe it \
         or not / believe|trust me / last but not least / por último mas não menos importante / of course / \
         obviously / especially / most of all / my favorite / the worst|best of all / what i recommend / \
         any one? works|will do? / mi favorita|favorito|preferida|preferido / así de simple|fácil|sencillo \
         / sobre todo / obvio / lo|el|la peor|mejor de todos|todas|todo / lo que yo? recomiendo / \
         cualquiera sirve / acima de tudo / mais|más que tudo|nada / especialmente / above all else? / more \
         than anything / mainly / particularly / pasme|pasmem / acredite|acreditem se? quiser? / acredita \
         se quiser / adivinha|adivinhem só? / infelizmente|felizmente|curiosamente / guess what / get this \
         / you guessed it / unfortunately|sadly|surprisingly / créeme|créanme|créelo / adivina|adivinen / \
         desgraciadamente|desafortunadamente|afortunadamente";
    /// How the last one begins, besides "e": "a outra", "depois".
    const LAST: &str = "o|a|the|el|la? outro|outra|other|otro|otra|último|última|last / depois|então|then|\
                        finally|luego|después / por último|fim|fin";
    const TOP: &str = "o|a|the|el|la|lo mais|most|más importante|important|principal";
    const THE: &str = "o|a|os|as|the|el|la|los|las";
    let k = s.keys();
    let joins = |i: usize| lang.is(k[i], lang.and) || lang.is(k[i], lang.or);
    let mut v: Vec<(Range<usize>, bool)> = vec![];
    let (mut at, mut but, mut open, mut named, mut told) = (r.start, false, false, false, false);
    let mut when: Option<usize> = None;
    while at < r.end {
        let mut c = at..s.clause(at).end.min(r.end);
        // "La correa con factura y si no, | se cambia"
        const NOT_SO: [&[&str]; 4] = [&["si", "no"], &["se", "não"], &["if", "not"], &["or", "else"]];
        if c.end < r.end && c.len() > 2 && NOT_SO.iter().any(|x| k[c.clone()].ends_with(x)) {
            c.end = s.clause(c.end).end.min(r.end);
        }
        at = c.end;
        // "Pagar | y listo"
        let done = |i: &usize| lang.is(k[*i], lang.and) && s.closes(&(*i..c.end));
        let done = (c.start + 1..c.end).find(done);
        c.end = done.unwrap_or(c.end);
        // "No quarto, no estúdio e, quando dá, na rua": that is one of them. "Se tem multa, se tem
        // fidelidade" are two.
        let from = without_joints(&s.words, c.clone(), lang).start;
        let next = |i: usize| without_joints(&s.words, i..r.end, lang).start;
        if when.is_none() && at < r.end && lang.is(k[from], WHEN) && k[next(at)] != k[from] {
            let already = v.first().is_some_and(|f| k[next(f.0.start)] == k[from]);
            if !already {
                when = Some(from);
                open |= joins(c.start);
                continue;
            }
        }
        let begins = |with: &str| takes(with, &k[c.clone()]).is_some();
        let is = |c: &Range<usize>, list: &str| lang.is(k[c.start], list);
        let all = n.is_none_or(|n| v.len() >= n);
        let closed = (c.end < r.end || n.is_some() && all) && s.closes(&c);
        let rest = begins(REST) || so_on(&k[c.clone()], lang).is_some();
        if !v.is_empty() && (closed || rest || all && begins(THEN)) {
            break;
        }
        let turns = is(&c, "mas|but|pero|porém") && !s.words[c.start].stop.is_some();
        if turns && v.is_empty() {
            // "Three tabs, but you'll only ever use two, orders and customers"
            return v;
        }
        if turns && n.is_none() {
            break;
        }
        // "O RG, que é o documento, …": that is about the one before. So is "te lo lees, pero en casa, no
        // allí de pie, …".
        but = turns || but && is(&c, lang.not);
        let about = v.first().is_some_and(|f| !is(&f.0, ABOUT)) && (is(&c, ABOUT) || but);
        let why = !v.is_empty() && is(&c, WHY) && c.len() > 1;
        let aside = |list: &str| takes(list, &k[c.clone()]) == Some(c.len());
        // "Resumindo, anota, confere e manda": there it is the first of them.
        let before = aside(BEFORE) && !(n.is_none() && aside("anota|anote / write this|it down / anótalo"));
        // "Three steps. First, | open the report, then …"
        let before = before || v.is_empty() && at < r.end && aside(lang.first);
        // "…, and finally, | check the numbers", "and last but not least, | the price"
        let only = c.start + usize::from(joins(c.start) && c.len() > 1)..c.end;
        let and = !v.is_empty() && at < r.end;
        // "…, e a mais importante, | a garantia"
        let mut above_it = takes(ASIDES, &k[only.clone()]) == Some(only.len());
        if and && (only != c || open) && above(&k[only.clone()], lang) {
            match one_more(s, &only, &v[0].0, at, lang) {
                Some(more) => above_it = more,
                None => return vec![],
            }
        }
        if and && (aside(lang.next) || above_it && (only != c || open)) {
            told = open || joins(c.start) || n == Some(v.len() + 1);
            open = false;
            continue;
        }
        if n.is_none_or(|n| v.len() < n) && takes(SAME, &k[only]).is_some() {
            return vec![];
        }
        // "São dois passos, rápido e fácil, | baixa o app e faz o cadastro"
        let like = |i: usize| lang.is(k[i], LIKE) || lang.is(k[i], VERY) || lang.is(k[i], lang.and);
        if v.is_empty() && at < r.end && c.len() > 2 && c.clone().all(like) {
            continue;
        }
        if about || why || before || !v.is_empty() && aside(ASIDES) {
            // "A dona Célia, que sempre atrasa, às duas"
            let cut = about && at < r.end && lang.is(k[at], with(lang)) && n == Some(v.len());
            if cut {
                return vec![];
            }
            continue;
        }
        // "The other one, which is worse, | is the delivery"
        let name = c.start + usize::from(joins(c.start) && c.len() > 1)..c.end;
        let verb = || (at..r.end).any(|i| s.words[i - 1].stop.is_some() && lang.is(k[i], "é|is|es"));
        if takes(OTHER, &k[name.clone()]) == Some(name.len()) && verb() {
            (open, named) = (true, true);
            continue;
        }
        if std::mem::take(&mut named) && c.len() > 1 && is(&c, "é|is|es") {
            c.start += 1;
        }
        // "…, e a mais importante a garantia"
        let top = takes(TOP, &k[name.clone()]).map(|n| name.start + n);
        if let Some(i) = top.filter(|i| i + 1 < c.end && lang.is(k[*i], THE)) {
            // "Azul, verde e branco, e a mais importante a branca": there were three already, and that only says
            // which of them.
            let inner = |r: &Range<usize>| (r.start + 1..r.end).filter(|i| joins(*i)).count();
            let already: usize = v.iter().map(|(r, _)| 1 + inner(r)).sum();
            let alike = |a: &str, b: &str| {
                let same = a.chars().zip(b.chars()).take_while(|(a, b)| a == b).count();
                same > 2 && same + 1 >= a.chars().count().min(b.chars().count())
            };
            let said = |j: usize| (v[0].0.start..c.start).any(|o| alike(k[o], k[j]));
            if n == Some(already) && (i + 1..c.end).any(|j| !lang.is_weak(k[j]) && said(j)) {
                continue;
            }
            open |= joins(c.start);
            c.start = i;
        }
        if let Some(from) = when.take() {
            c.start = from;
        }
        // "Um celular, um tripé e, pra quem pode, uma câmera", but not "chocolate e, manteiga, sem sal"
        let more = at < r.end && !lang.is(k[at], ABOUT);
        let passing =
            lang.is(k[c.start], with(lang)) || lang.is(k[c.start], WHEN) || lang.is(k[c.start], lang.joints);
        if open && more && passing && !v.is_empty() && n.is_none_or(|n| v.len() + 1 >= n || !joins(c.start)) {
            continue;
        }
        let closing = turn(s, &k, c.clone(), lang.next, lang).is_some();
        let ends = std::mem::take(&mut told);
        let last = ends || open || closing;
        let last = last || joins(c.start) || takes(LAST, &k[c.clone()]).is_some();
        open = c.len() > 1 && joins(c.end - 1);
        c.end -= usize::from(open);
        // "Menos planilha e muito, muito mais conversa"
        if c.len() > 3 && at < r.end && joins(c.end - 2) && k[c.end - 1] == k[at] {
            c.end -= 2;
            open = true;
        }
        // "A cor mudou e o texto, bom, o texto ninguém revisou"
        let again = |c: &Range<usize>| {
            let name = (c.start + 1..c.end)
                .rev()
                .find(|i| joins(*i))
                .map(|i| i + 1..c.end)?;
            let more = at < r.end && name.len() <= 3 && k[at..r.end].starts_with(&k[name.clone()]);
            more.then_some(name.start - 1)
        };
        if let Some(end) = again(&c) {
            c.end = end;
            open = true;
        }
        v.push((c, last));
        // "Planeja, executa e, por último, corrige, | sem medo"
        if ends && n.is_none() {
            break;
        }
    }
    // "A regra é simples, anota, confere e manda": what comes first only says that they come.
    let title = |c: &Range<usize>| {
        let last = &k[c.end.saturating_sub(2).max(c.start)..c.end];
        c.len() <= 6 && last.len() == 2 && lang.is(last[0], IS) && lang.is(last[1], EASY)
    };
    if v.len() > 2 && title(&v[0].0) {
        v.remove(0);
    }
    // "Quem quer começar hoje, é um curso só, …": who it is for is not a part.
    let verb = |c: &Range<usize>| c.len() > 1 && lang.is(k[c.start], IS);
    if v.len() > 1 && verb(&v[1].0) && takes(lang.asks, &k[v[0].0.clone()]).is_some() {
        v.remove(0);
        v[0].0.start += 1;
    }
    v
}

/// "Que pra mim é o mais importante", which is no step.
fn rates(k: &[&str], lang: &Lang) -> bool {
    const RATES: &str = "é|foi|era o|a|os|as pior|melhor|principal|mais / é|foi|era o|a que mais / is|was \
                         the worst|best|biggest|main|most|hardest / es|fue|era el|la|lo peor|mejor|\
                         principal|más / es|fue|era el|la|lo que más";
    k.first().is_some_and(|w| lang.is(w, "que|which|that"))
        && (0..k.len()).any(|i| takes(RATES, &k[i..]).is_some())
}
/// "Primeiro, …", and some sentences later "segundo, …": each one is announced when it comes.
pub fn steps(all: &[Sentence], lang: &Lang, out: &mut Vec<Draft>) {
    /// Somebody who takes longer than this from one to the next is telling something else.
    const FAR: Us = 90 * SEC;
    const MOST: usize = 6;
    const WHY: &str = "porque|pois|because|since|cause|pues";
    // Which one it is, and what it says.
    let step = |s: &Sentence, n: usize| -> Option<(Range<usize>, Range<usize>)> {
        let k = s.keys();
        let from = without_leads(&s.words, 0..k.len(), lang).start;
        let skip = usize::from(k.get(from).is_some_and(|w| lang.is(w, "o|a|the|el|la|lo")));
        let at = from + skip;
        let one = lang.is(k.get(at)?, lang.ordinals.get(n)?);
        let noun = usize::from(k.get(at + 1).is_some_and(|w| lang.is(w, lang.step)));
        // "Passo 1"
        let counted = lang.is(k[at], lang.step) && k.get(at + 1).is_some_and(|w| *w == (n + 1).to_string());
        let end = if counted { at + 2 } else { at + 1 + noun };
        // "Segundo o professor" is not the second of anything.
        let is = usize::from(k.get(end).is_some_and(|w| lang.is(w, "é|is|es")));
        // "El primero es médico" is no step, and "la primera es no tener miedo" is.
        let done = || {
            let from = (end + is).min(k.len());
            let told = &k[from..];
            let does = |w: &[&str]| w.first().is_some_and(|w| acts(w, lang));
            let not = told.len() > 1 && lang.is(told[0], lang.not);
            let meant = || s.words[from..].iter().filter(|t| means(t, lang)).count() >= 2;
            not || does(told) || told.first() == Some(&"to") && does(&told[1..]) || meant()
        };
        let set_apart =
            s.words.get(end - 1)?.stop.is_some() || noun > 0 || counted || skip + is == 2 && done();
        ((one || counted) && set_apart && !s.question && end + is < k.len())
            .then_some((at..end, end + is..k.len()))
    };
    let mut from = 0;
    while let Some(first) = (from..all.len()).find(|i| step(&all[*i], 0).is_some()) {
        let mut found = vec![first];
        for n in 1..lang.ordinals.len() {
            let last = found[found.len() - 1];
            let since = all[last].words[0].at.start;
            let near = |i: &usize| all[*i].words.first().is_some_and(|w| w.at.start - since < FAR);
            match (last + 1..all.len())
                .take_while(near)
                .find(|i| step(&all[*i], n).is_some())
            {
                Some(i) => found.push(i),
                None => break,
            }
        }
        from = first + 1;
        if found.len() < 2 {
            continue;
        }
        from = found[found.len() - 1] + 1;
        // "O primeiro passo é abrir a caixa. O segundo é medir a peça. E o terceiro é colar tudo.": nothing
        // is said between them. Each one is still there for when they take too long together, and is worth
        // less than all of them wherever they are said, and however.
        let mut most = f32::MAX;
        if (3..=MOST).contains(&found.len()) && from - first == found.len() {
            let s = together(&all[first..from]);
            let v = ordered(&s, 0..s.words.len(), Some(found.len()), lang);
            let beside = [first.checked_sub(1).map(|i| &all[i]), all.get(from)];
            if let Some(v) = v {
                let at = v[0].start..v[v.len() - 1].end;
                if done_so(&s, at.clone(), beside, lang) {
                    out.push(told(4.5, &s, &v, at, String::new(), "list-checks", lang));
                    most = 3.7;
                }
            }
        }
        'found: for (n, i) in found.into_iter().enumerate() {
            let s = &all[i];
            let Some((name, mut rest)) = step(s, n) else {
                continue;
            };
            // "Primeira, a primeira é o verbo haver"
            let k = s.keys();
            let again = without_leads(&s.words, rest.clone(), lang).start;
            let again = again + usize::from(k.get(again).is_some_and(|w| lang.is(w, "o|a|the|el|la|lo")));
            if k.get(again).is_some_and(|w| lang.is(w, lang.ordinals[n])) {
                let is = usize::from(k.get(again + 1).is_some_and(|w| lang.is(w, "é|is|es")));
                rest.start = (again + 1 + is).min(rest.end - 1);
            }
            // "Terceira, e essa é a que mais derruba gente, é o verbo com o se", "erro 3, que pra mim foi o
            // pior, …"
            let mut passed = 0;
            loop {
                let first = s.clause(rest.start).end;
                let from = without_leads(&s.words, rest.clone(), lang).start;
                // "O primeiro é bom"
                if from >= rest.end {
                    break;
                }
                let points =
                    k.get(from).is_some_and(|w| lang.is(w, lang.which)) && (passed == 0 || k[from] != "it");
                let rates = rates(&k[rest.start..first], lang);
                // "A terceira é a que o povo mais reclama, …", "a primeira, se você for fazer uma só, faz
                // essa, …"
                let which = takes(
                    "a|o|aquela|aquele que / the one that|which|people|everyone|i|you / la|el|lo que",
                    &k[from..],
                );
                let is = from > 0 && lang.is(k[from - 1], "é|is|es");
                let which = which.is_some() && is && first.saturating_sub(from) > 2;
                let then = s.clause(first.min(k.len() - 1)).end;
                let sent = lang.is(k[from], WHEN) && then - first <= 4 && lang.is(k[then - 1], lang.which);
                if sent && then < rest.end {
                    rest.start = then + usize::from(lang.is(k[then], "é|is|es"));
                    passed += 1;
                    continue;
                }
                if first >= rest.end || !(points || rates || which) {
                    break;
                }
                rest.start = first + usize::from(lang.is(k[first], "é|is|es"));
                passed += 1;
                // "La cuarta, que es la que más me costó, porque yo soy medio cabeza dura, es aprender a
                // pedir ayuda"
                if k.get(rest.start).is_some_and(|w| lang.is(w, WHY)) {
                    let is = |i: &usize| s.words[i - 1].stop.is_some() && lang.is(k[*i], "é|is|es");
                    match (rest.start + 1..rest.end - 1).find(is) {
                        Some(i) => rest.start = i + 1,
                        None => continue 'found,
                    }
                }
            }
            // "A segunda coisa é a cadeira, | e você não precisa gastar dinheiro"
            let Some(at) = excerpt(&s.words, one_sentence(&s.words, rest, lang), 12, lang) else {
                continue;
            };
            // "O primeiro é bom. O segundo é melhor ainda"
            const RATED: &str =
                "melhor|pior|mais|menos|muito|bom|boa|ótimo|ótima|ruim|igual|incrível|perfeito|perfeita|\
                 excelente|péssimo|péssima|horrível|diferente|better|worse|best|worst|more|less|very|great|\
                 good|fine|bad|even|okay|amazing|awesome|perfect|terrible|awful|different|mejor|peor|más|\
                 menos|muy|bueno|buena|malo|mala|todavía|increíble|perfecto|perfecta|pésimo|pésima|horrible";
            if at.len() <= 3 && lang.is(k[at.start], RATED) && lang.is(k[at.start - 1], "é|is|es") {
                continue;
            }
            let mut d = phrase(3.9, s, at, &say(&s.words[name]), "list-checks", lang);
            d.score = d.score.min(most);
            out.push(d);
        }
    }
}
