//! What somebody else says: "o anúncio diz | 90% de desconto | no carrinho deu 20". Who tells it may not
//! believe it, and shown alone it would be taken for what is said here.

use super::lexicon::{takes, Lang};
use super::rest::narrows;
use super::words::{keys, without_leads, Sentence, Stop, Tok};
use super::Draft;
use crate::model::HighlightLook;
use crate::time::TimeRange;

/// With these somebody says something, wherever they are.
const SAYS: &str =
    "diz|dizem|disse|disseram|dizia|diziam|fala|falam|falou|falaram|falava|falavam|promete|prometem|\
     prometeu|prometeram|prometia|jura|juram|jurou|juraram|says|said|claims|claimed|promises|promised|\
     swears|swore|advertises|advertised|dice|dicen|dijo|dijeron|decía|decían|prometen|prometió|prometieron|\
     prometía|juran|juró|juraron";
/// And with these only when what was said comes right after them: "ele escreveu 5 livros", "she announced
/// 3 new products" and "garantiu 3 vagas" are what somebody did.
const TELLS: &str =
    "anuncia|anunciam|anunciou|anunciava|garante|garantem|garantiu|comenta|comentam|comentou|escreve|\
     escreveu|escrito|respondeu|responde|gritou|avisou|writes|wrote|written|announced|announces|guarantees|\
     guaranteed|told|tells|commented|comments|replied|anuncian|anunció|asegura|aseguran|aseguró|garantiza|\
     garantizó|comentan|comentó|escribe|escribió|respondió|gritó|avisó";
/// What is believed when it is said by these, or is read here on the screen.
const SOURCES: &str =
    "pesquisa|pesquisas|pesquisadores|estudo|estudos|levantamento|dados|relatório|relatórios|censo|instituto|\
     universidade|cientistas|ciência|estatística|estatísticas|lei|contrato|norma|regulamento|edital|\
     especialista|especialistas|médico|médica|médicos|nutricionista|nutricionistas|contador|contadora|\
     advogado|advogada|engenheiro|engenheira|sebrae|datafolha|ibope|ipea|anvisa|procon|fipe|google|youtube|\
     gráfico|planilha|tabela|números|sistema|painel|tela|aqui|título|nome|regra|survey|surveys|study|studies|\
     research|researchers|report|reports|data|poll|statistics|census|university|institute|scientists|science|\
     law|contract|expert|experts|specialist|specialists|doctor|doctors|lawyer|accountant|engineer|chart|\
     graph|spreadsheet|numbers|system|dashboard|screen|here|title|name|rule|encuesta|encuestas|estudio|\
     estudios|informe|datos|universidad|científicos|ciencia|investigación|investigadores|estadística|\
     estadísticas|ley|experto|expertos|abogado|abogada|ingeniero|ingeniera|gráfica|hoja|pantalla|aquí|nombre|\
     regla";
/// "According to the manual | …"
const AS: &str = "segundo|conforme o|a|os|as|esse|essa|esses|essas|aquele|aquela|um|uma|meu|minha|meus|\
                  minhas|ele|ela|eles|elas / de acordo com / na cabeça|opinião|visão de|do|da|dos|das|dele|\
                  dela / according to / in his|her|their mind|head|opinion / según el|la|los|las|este|ese|\
                  esta|esa|un|una|mi|mis|él|ella|ellos|ellas / de acuerdo con";
/// "Ouvi dizer que | vão cobrar 50 reais"
const HEARD: &str =
    "ouvi dizer|falar que? / me|nos disseram|falaram|contaram|juraram|prometeram|garantiram que? / o|a? \
     promessa|combinado|boato é|era que? / i|we heard that / i|we was|were told|promised that? / word is \
     that? / rumor has it that? / the promise|rumor|pitch is|was that? / escuché|oí decir? que / me|nos \
     dijeron|contaron|juraron|prometieron|aseguraron que? / la|el? promesa|rumor es|era que?";
/// What is said without a silence nor a full stop.
type Stretch<'a> = Vec<&'a Tok>;

/// Where somebody else is quoted.
pub fn by_others(all: &[Sentence], lang: &Lang) -> Vec<TimeRange> {
    /// In how many of the next breaths a quotation may go on, unless one of them has this many words.
    const BREATHS: usize = 2;
    const LONG: usize = 12;
    let stretches = all.iter().flat_map(|s| s.words.chunk_by(|a, b| a.part == b.part));
    let v: Vec<Stretch> = stretches.map(<[&Tok]>::to_vec).collect();
    let mut out = vec![];
    let mut take = |s: &[&Tok]| {
        if let (Some(a), Some(b)) = (s.first(), s.last()) {
            out.push(TimeRange::new(a.out.start, b.out.end));
        }
    };
    for (n, s) in v.iter().enumerate() {
        let k = keys(s);
        for i in 0..k.len() {
            let Some(end) = quoted(s, &k, i, lang) else {
                continue;
            };
            take(&s[i..end]);
            // "O cliente chega e fala | tá caro | tá 100 reais mais barato ali na frente | e eu falo…"
            if end < k.len() || !opens(&s[i + 1..], lang) {
                continue;
            }
            for next in v[n + 1..].iter().take(BREATHS) {
                if answers(&keys(next)) {
                    break;
                }
                take(next);
                if next.len() > LONG {
                    break;
                }
            }
        }
        // "Segundo a minha tia | alho com mel cura gripe em 2 dias"
        let from = without_leads(s, 0..k.len(), lang).start;
        let end = clause(s, from);
        let c = &k[from..end];
        // Who has a name is known to who tells it: "segundo a Marina".
        let known = |s: &[&Tok]| {
            believed(s, lang) || s.iter().skip(2).any(|t| t.text.starts_with(char::is_uppercase))
        };
        let by = takes(AS, c).is_some() && c.len() <= 7 && !known(&s[from..end]);
        let heard = takes(HEARD, c);
        if !by && heard.is_none() {
            continue;
        }
        take(&s[from..end]);
        if end < k.len() {
            take(&s[end..clause(s, end)]);
        } else if by || heard == Some(c.len()) {
            take(v.get(n + 1).map_or(&[], |s| &s[..]));
        }
    }
    out
}
/// Whether the card `d` also shows who says what is in `r`: "cuidado com quem promete resultado rápido",
/// "escuta mais e fala menos".
pub fn is_told(d: &Draft, r: &TimeRange, words: &[Tok], lang: &Lang) -> bool {
    let whole = matches!(d.what.look, HighlightLook::Phrase | HighlightLook::List);
    let Some(i) = words.iter().position(|t| t.out.start == r.start) else {
        return false;
    };
    // "El secreto está en la | cómo se dice | la costra"
    let begins = |j: &usize| words[j - 1].stop.is_some() || words[j - 1].part != words[*j].part;
    let from = (1..=i).rev().find(begins).unwrap_or(0);
    let mut shown = d.what.text.split_whitespace().map(|w| Tok::written(w).key);
    whole
        && d.said.start < r.start
        && !lang.is(&words[from].key, "como|cómo|how")
        && shown.any(|k| k == words[i].key)
        // Not "sempre tem um que fala, doutor".
        && (words[i].stop == Stop::None || shown.count() != 1)
}

/// Where the words from `i` up to the next stop end.
fn clause(s: &[&Tok], i: usize) -> usize {
    let stop = (i..s.len()).find(|j| s[*j].stop.is_some());
    stop.map_or(s.len(), |j| j + 1)
}
/// Where what somebody else says with word `i` ends, when it is that.
fn quoted(s: &[&Tok], k: &[&str], i: usize, lang: &Lang) -> Option<usize> {
    /// "Ninguém fala", "that said", "is that what he said"
    const NOBODY: &str = "ninguém|nobody|nadie|that|being|having|easier|enough|is";
    /// "O vídeo fala de 3 coisas", "falou com ela"
    const ABOUT: &str = "de|da|do|das|dos|disso|sobre|com|about|of|with|del|con";
    const THEY: &str = "they|people|who|everybody|everyone|folks|guys|some|many";
    const HE: &str = "he|she|guy|client|customer|boss|teacher";
    const ME_AND_YOU: &str = "eu|i|yo|we|nós|nosotros|você|vocês|cê|you|tú|vos|usted|ustedes";
    const ORDERS: &str = "fala|jura|comenta|escreve|promete|garante|responde|escribe|asegura";
    /// What was said before: "foi isso que ela disse", "that's what the box says".
    const WHAT: [[&str; 2]; 4] = [["o", "que"], ["isso", "que"], ["lo", "que"], ["eso", "que"]];
    let stops = s[i].stop.is_some() || i + 1 == k.len();
    let next = k.get(i + 1).copied().unwrap_or("");
    let that = !stops && lang.is(next, "que|that");
    let end = clause(s, i);
    let last = |list: &str| i > 0 && lang.is(k[i - 1], list);
    // "Na embalagem tá escrito | rende 10 porções", but not "ter tudo por escrito".
    let written = !lang.is(k[i], "escrito|written") || last("tá|está|tava|estava|vem|is|was|its|venía|viene");
    // "Obrigada a todo mundo que respondeu. 58% das pessoas…": that is who they are, and not what they said.
    let who = last("que|quem|who|that|quien|quienes") && s[i].stop == Stop::End && !s[i].silent;
    let written = written && !who;
    let says = lang.is(k[i], SAYS)
        || lang.is(k[i], "say|claim") && last(THEY)
        || k[i] == "goes" && stops && last(HE)
        || lang.is(k[i], TELLS) && written && (that || end == k.len() && opens(&s[i + 1..], lang));
    if !says || last(NOBODY) || !stops && lang.is(next, ABOUT) {
        return None;
    }
    let from = (0..i).rev().find(|j| s[*j].stop.is_some()).map_or(0, |j| j + 1);
    let before = &k[from..i];
    let leads = |w: &[&str]| w.iter().all(|w| lang.is(w, lang.leads));
    // "Fala, pessoal", "comenta no vídeo"
    let greets = lang.is(k[i], ORDERS) && !that && leads(before);
    // "Be careful, she said, and I dropped it anyway"
    let after = from > 0 && before.len() <= 2 && stops && i + 1 < k.len() && !leads(&k[..from]);
    let what = before.contains(&"what") || before.windows(2).any(|w| WHAT.iter().any(|x| w == x));
    // "O segredo é a, como é que fala, a constância"
    let how = from > 0 && end < k.len() && lang.is(k[from], "como|cómo|how");
    // "Eu falei pra ele que", "e só depois você responde", but not "minha sogra falou que".
    let near = &before[before.len().saturating_sub(3)..];
    let mine = near.iter().any(|w| lang.is(w, ME_AND_YOU)) || near.ends_with(&["a", "gente"]);
    // "A OMS, a Organização Mundial da Saúde, ela fala que"
    let known = |t: &&Tok| lang.is(&t.key, SOURCES) || capitals(t);
    let they =
        last("ele|ela|eles|elas|él|ella|ellos|ellas|it|they") && s[..from].iter().rev().take(8).any(known);
    let near = &s[i.saturating_sub(8).max(from)..i];
    if greets || after || what || how || mine || they || believed(near, lang) {
        return None;
    }
    // "Ele disse que, na estrada, faz 20 quilômetros por litro", "ela fala: o frete é grátis"
    let comes = end < k.len() && (stops || that && end - i <= 3 && s[end - 1].stop == Stop::Comma);
    let next = if comes { clause(s, end) } else { end };
    let aside = that && comes && next < k.len() && narrows(&k[end..next], lang);
    Some(if aside { clause(s, next) } else { next })
}
fn capitals(t: &Tok) -> bool {
    t.text.chars().filter(|c| c.is_uppercase()).count() > 1
}
/// Whether what is said by these is told because it is known: "a pesquisa", "o IBGE".
fn believed(who: &[&Tok], lang: &Lang) -> bool {
    // "Of the 10 people I asked, 3 said yes"
    let counted = |t: &Tok| t.is_number() || lang.counts(&t.key);
    who.iter()
        .any(|t| lang.is(&t.key, SOURCES) || capitals(t) || counted(t))
}
/// Whether only to whom or where it is said comes after the verb, before a silence: "ela virou pra mim e
/// disse", "a pessoa comenta no vídeo".
fn opens(rest: &[&Tok], lang: &Lang) -> bool {
    const TO: &str = "no|na|nos|nas|em|pra|para|pro|me|mim|us|assim|to|on|in|at|en|a|al|le|like";
    let few = rest.len() <= 3 && !rest.iter().any(|t| t.is_number() || lang.counts(&t.key));
    rest.is_empty() || few && lang.is(&rest[0].key, TO)
}
/// Whether with the words `k` somebody else goes on: "e eu falo | não", "mas no carrinho deu 20".
fn answers(k: &[&str]) -> bool {
    const BUT: &str =
        "mas|porém|but|except|pero|sino / só|solo|sólo que / e|and|y eu|i|we|yo|nós / e a gente / eu|yo falo|\
         falei|digo|disse|respondi|dije|contesté";
    takes(BUT, k).is_some()
}
