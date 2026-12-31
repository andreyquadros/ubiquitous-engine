//! The finder of the main points.

use super::quantity::numbers_were_said;
use super::*;
use crate::autoedit::{auto_edit, AutoEditReport, LevelTrack};
use crate::ink::{BoardSpan, BoardStyle};
use crate::model::{Anchor, Clip, Cut, CutReason, MediaRef, SpeedSpan, Take, Transcript, Word};
use crate::ops::{apply, EditOp};
use crate::telemetry::{Button, Click, CursorSample, FullscreenChange, Telemetry};
use crate::time::{secs, to_secs};
use serde::Deserialize;
use HighlightLook::{Compare, List, Number, Phrase};

// ------------------------------------------------------------------------------------- what is found

/// Words said one after the other, none louder than another.
fn said(text: &str) -> Vec<Tok> {
    let mut t = 0;
    let one = |w: &str| {
        let at = TimeRange::new(t, t + 300 * MS);
        t += 330 * MS;
        let mut tok = Tok::written(w);
        (tok.at, tok.out) = (at, at);
        tok
    };
    text.split_whitespace().map(one).collect()
}
/// What could be shown of a text, the best first.
fn found(lang: &str, text: &str) -> Vec<Draft> {
    let plan = speech::plan(
        &Take::default(),
        &TakeAnalysis::default(),
        &AutoEditOptions::default(),
    );
    let lang = lexicon::of(lang).unwrap();
    let mut words = said(text);
    super::words::join_guesses(&mut words, lang);
    let mut v = drafts(&words, &plan, lang, false);
    v.sort_by(|a, b| b.score.total_cmp(&a.score));
    v
}

#[test]
fn what_matters_is_written_in_few_words() {
    // Language, what is said, and what is shown: `kicker | text | detail`, with ` / ` between the lines.
    let table = [
        // From one value to another, whichever comes first.
        (
            "pt",
            "O tempo de entrega foi de 30 dias para 2 dias.",
            Compare,
            "O tempo de entrega | 30 dias / 2 dias |",
        ),
        (
            "pt",
            "Antes eu levava 4 horas, agora eu levo 30 minutos.",
            Compare,
            "| 4 horas / 30 minutos |",
        ),
        (
            "pt",
            "Hoje eu levo 30 minutos, antes eu levava 4 horas.",
            Compare,
            "| 4 horas / 30 minutos |",
        ),
        (
            "pt",
            "A produtividade foi de 70 pra 118 sacas por hectare.",
            Compare,
            "A produtividade | 70 / 118 | sacas por hectare",
        ),
        (
            "pt",
            "São 120 por mês de sistema contra 250 em cada venda.",
            Compare,
            "| 120 por mês de sistema / 250 em cada venda |",
        ),
        (
            "en",
            "Delivery time went from 30 days to 2 days.",
            Compare,
            "Delivery time | 30 days / 2 days |",
        ),
        (
            "en",
            "It used to take me 4 hours, now it takes 30 minutes.",
            Compare,
            "| 4 hours / 30 minutes |",
        ),
        (
            "es",
            "Pasamos de 70 a 118 pedidos por día.",
            Compare,
            "| 70 / 118 | pedidos por día",
        ),
        // It is not this, it is that.
        (
            "pt",
            "O calcário não é adubo, é corretivo.",
            Compare,
            "O calcário | Adubo / Corretivo |",
        ),
        (
            "pt",
            "Adubo não é gasto. É investimento.",
            Compare,
            "Adubo | Gasto / Investimento |",
        ),
        (
            "pt",
            "O preço não é 3 e 42, é 5,65.",
            Compare,
            "O preço | 3 e 42 / 5,65 |",
        ),
        (
            "pt",
            "Você não precisa de mais tempo, precisa de foco.",
            Phrase,
            "| Você não precisa de mais tempo, precisa *de foco* |",
        ),
        (
            "en",
            "A backup is not a copy. It's a promise.",
            Compare,
            "A backup | A copy / A promise |",
        ),
        (
            "es",
            "No es una herramienta, es un hábito.",
            Phrase,
            "| No es una herramienta, es *un hábito* |",
        ),
        (
            "pt",
            "Assistir não é aprender.",
            Phrase,
            "| Assistir não é *aprender* |",
        ),
        (
            "en",
            "Watching is not learning.",
            Phrase,
            "| Watching is not *learning* |",
        ),
        // What is announced.
        (
            "pt",
            "O mais importante é salvar antes de fechar.",
            Phrase,
            "O mais importante | Salvar antes de *fechar* |",
        ),
        (
            "pt",
            "Se for guardar uma coisa só de hoje, é a ordem das etapas.",
            Phrase,
            "Uma coisa só | A ordem das *etapas* |",
        ),
        (
            "en",
            "The secret is to repeat it every day.",
            Phrase,
            "The secret | *Repeat* it every day |",
        ),
        (
            "en",
            "The biggest mistake is starting with the tool.",
            Phrase,
            "The biggest mistake | Starting with the *tool* |",
        ),
        (
            "es",
            "Lo más importante es guardar antes de cerrar.",
            Phrase,
            "Lo más importante | Guardar antes de *cerrar* |",
        ),
        // Numbers with what they are.
        (
            "pt",
            "A gente economizou 12 mil reais por mês com isso.",
            Number,
            "A gente economizou | R$ 12 mil | por mês com isso",
        ),
        (
            "pt",
            "Só 12% dos alunos chegam ao fim do curso.",
            Number,
            "| 12% | dos alunos chegam ao fim do curso",
        ),
        (
            "pt",
            "No máximo 3 cores por slide.",
            Number,
            "No máximo | 3 cores | por slide",
        ),
        (
            "pt",
            "De cada 10 arquivos que chegam, 7 a gente devolve.",
            Number,
            "| 7 de cada 10 arquivos | a gente devolve",
        ),
        (
            "en",
            "Our conversion rate went up 38% in two months.",
            Number,
            "Our conversion rate went up | 38% | in two months",
        ),
        (
            "en",
            "Out of every 10 tickets, 7 are the same question.",
            Number,
            "| 7 out of every 10 tickets | are the same question",
        ),
        (
            "es",
            "Solo el 12% de los alumnos termina el curso.",
            Number,
            "| 12% | de los alumnos termina el curso",
        ),
        // Part by part.
        (
            "pt",
            "São três passos: abrir o painel, escolher a região e exportar o arquivo.",
            List,
            "Três passos | Abrir o painel / Escolher a região / Exportar o arquivo |",
        ),
        (
            "pt",
            "Primeiro abre o painel, depois escolhe a região, depois exporta o arquivo.",
            List,
            "| Abre o painel / Escolhe a região / Exporta o arquivo |",
        ),
        (
            "pt",
            "Resumindo: mede, corrige e mede de novo.",
            List,
            "Resumindo | Mede / Corrige / Mede de novo |",
        ),
        (
            "pt",
            "O que é, quando é e onde é.",
            List,
            "| O que é / Quando é / Onde é |",
        ),
        (
            "en",
            "Three things matter: time, focus and method.",
            List,
            "Three things matter | Time / Focus / Method |",
        ),
        (
            "es",
            "En resumen: medir, corregir y medir otra vez.",
            List,
            "En resumen | Medir / Corregir / Medir otra vez |",
        ),
    ];
    for (lang, text, look, shown) in table {
        let v = found(lang, text);
        let d = v.first().unwrap_or_else(|| panic!("nothing in {text:?}"));
        let h = &d.what;
        let all = format!("{} | {} | {}", h.kicker, h.text.replace('\n', " / "), h.detail);
        assert_eq!((h.look, all.trim()), (look, shown), "{text}");
        assert!(d.score >= LEAST, "{:.2} {text}", d.score);
        assert!(
            h.icon.is_empty() || crate::icons::strokes(&h.icon).is_some(),
            "{text}: {}",
            h.icon
        );
        // As many moments as the parts that come in, one after the other, when somebody says them.
        let parts = match look {
            Phrase => h.text.split_whitespace().count(),
            Number => 1,
            _ => h.text.lines().count(),
        };
        assert_eq!(d.beats.len(), parts, "{text}");
        let words = said(text);
        assert!(
            d.beats.iter().all(|b| words.iter().any(|w| w.at.start == *b)),
            "{text}: {:?}",
            d.beats
        );
        let back = look == Compare && text.starts_with("Hoje");
        assert!(
            d.beats.is_sorted_by(|a, b| if back { a > b } else { a < b }),
            "{text}: {:?}",
            d.beats
        );
    }
}

/// "Segundo erro, que foi o que mais doeu, …": what is said of it before it is said what it is.
#[test]
fn what_is_only_said_about_a_step_is_left_out_of_it() {
    let steps = |text: &str| -> Vec<String> {
        let v = found("pt", text).into_iter().map(|d| d.what);
        let v = v.map(|h| format!("{} | {}", h.kicker, h.text.replace('*', "")));
        v.collect()
    };
    let three = steps(
        "Primeiro erro: não anotar nada. Segundo erro, que foi o que mais doeu, eu comprei quatro cursos. \
         E o terceiro erro, que pra mim foi o pior, eu não estudava durante a semana.",
    );
    for want in [
        "Primeiro erro | Não anotar nada",
        "Segundo erro | Eu comprei quatro cursos",
        "Terceiro erro | Eu não estudava durante a semana",
    ] {
        assert!(three.iter().any(|h| h == want), "{want}: {three:?}");
    }
    let two = steps(
        "Primeira regra: lava a mão. Agora a segunda, e essa aqui é a mais importante de todas, essa você \
         não pode esquecer, quem pega no dinheiro não pega no pão.",
    );
    let want = "Segunda | Quem pega no dinheiro não pega no pão";
    assert!(two.iter().any(|h| h == want), "{two:?}");
}

/// Each sentence of `sentences.txt` in the middle of a lesson, said as everything else and then with force.
#[test]
fn a_sentence_is_shown_with_all_that_makes_it_true() {
    let plain: HashMap<&str, [&str; 3]> = HashMap::from([
        ("pt", [HELLO, TALK, MORE]),
        (
            "en",
            [
                "Hi everyone, how are you doing, and welcome to one more class.",
                "After that the system opens the order screen and we look at the data slowly.",
                "This part of the screen shows the list of orders that came through the store during the week.",
            ],
        ),
        (
            "es",
            [
                "Hola a todos, cómo están, bienvenidos a una clase más.",
                "Después de eso el sistema abre la pantalla del pedido y revisamos los datos con calma.",
                "Esta parte de la pantalla muestra la lista de pedidos que llegaron por la tienda durante la \
                 semana.",
            ],
        ),
    ]);
    let shown = |lang: &str, text: &str, pause: i64, force: u8| {
        let [hello, talk, more] = plain[lang];
        let mut n = lesson(&[hello, talk, more, talk, text, talk, more, talk]);
        n.lang = lang.into();
        n.told[4] = Told(text.into(), pause, force, vec![], "still".into());
        let mut r = record(&n, false);
        r.edit();
        let of = |(_, _, h): (TimeRange, usize, Highlight)| {
            format!("{} | {} | {}", h.kicker, h.text.replace('\n', " / "), h.detail)
        };
        r.shown().into_iter().map(of).collect::<Vec<_>>().join(" + ")
    };
    let shown_as = |(said, want): (&str, &str)| {
        let (lang, text) = said.split_once(": ").unwrap();
        let as_usual = shown(lang, text, 400, 0);
        let got = if as_usual.is_empty() {
            match shown(lang, text, 1200, 3) {
                loud if loud.is_empty() => "- nothing".to_string(),
                loud => format!("! {loud}"),
            }
        } else {
            format!("= {as_usual}")
        };
        (got.trim() != want.trim()).then(|| format!("{said}\n{}", got.trim()))
    };
    let lines: Vec<&str> = include_str!("sentences.txt")
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    let rows: Vec<(&str, &str)> = lines.chunks_exact(2).map(|l| (l[0], l[1])).collect();
    // One after the other they take minutes on a slow machine.
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let some = rows.len().div_ceil(cores);
    let wrong: Vec<String> = std::thread::scope(|s| {
        let parts: Vec<_> = rows
            .chunks(some)
            .map(|rows| s.spawn(|| rows.iter().filter_map(|r| shown_as(*r)).collect::<Vec<_>>()))
            .collect();
        parts.into_iter().flat_map(|p| p.join().unwrap()).collect()
    });
    assert!(
        wrong.is_empty(),
        "{} are shown in another way:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// Real sentences cut, joined and changed, as people say them and as they are heard: none makes it fail.
#[test]
fn whatever_is_heard_is_no_reason_to_fail() {
    let mut said: HashMap<String, Vec<Vec<String>>> = HashMap::new();
    let mut add = |lang: &str, text: &str| {
        let words = text.split_whitespace().map(str::to_string).collect();
        said.entry(lang.into()).or_default().push(words);
    };
    for l in include_str!("sentences.txt").lines() {
        if let Some((lang, text)) = l.split_once(": ").filter(|l| ["pt", "en", "es"].contains(&l.0)) {
            add(lang, text);
        }
    }
    let all: Vec<Narration> = serde_json::from_str(include_str!("narrations.json")).unwrap();
    for n in &all {
        n.told.iter().for_each(|t| add(&n.lang, &t.0));
    }
    let stops = |w: &String| w.ends_with([',', '.', '?', '!', ':']);
    // The words between two marks.
    let clause = |v: &[String], i: usize| {
        let to = v[i..].iter().position(stops).map_or(v.len(), |b| i + b + 1);
        v[..i].iter().rposition(stops).map_or(0, |a| a + 1)..to
    };
    let mut dice = Dice(7);
    let mut below = |n: usize| (((dice.roll() + 1.0) / 2.0 * n as f32) as usize).min(n - 1);
    for _ in 0..2500 {
        let lang = ["pt", "pt", "en", "es"][below(4)];
        let list = &said[lang];
        let mut words = vec![];
        for _ in 0..1 + below(3) {
            let mut s = list[below(list.len())].clone();
            for _ in 0..below(5) {
                let (i, other) = (below(s.len()), &list[below(list.len())]);
                let j = below(other.len());
                let (here, there) = (clause(&s, i), other[clause(other, j)].to_vec());
                match below(8) {
                    0 => drop(s.remove(i)),
                    1 => s.insert(i, other[j].clone()),
                    2 => drop(s.drain(here)),
                    3 => drop(s.splice(here.start..here.start, there)),
                    4 => drop(s.splice(here, there)),
                    5 => {
                        let mark = ["", ",", ".", ":", "?", "..."][below(6)];
                        s[i] = s[i].trim_end_matches([',', '.', '?', '!', ':']).to_string() + mark;
                    }
                    6 => s.truncate(i + 1),
                    _ => drop(s.drain(..i)),
                }
                if s.is_empty() {
                    break;
                }
            }
            words.append(&mut s);
        }
        let text = words.join(" ");
        let made = std::panic::catch_unwind(|| found(lang, &text));
        assert!(made.is_ok(), "{lang}: {text}");
    }
}

/// A wrong one costs more than one that is missing.
#[test]
fn what_is_said_in_passing_is_left_out() {
    let table = [
        // Nobody counted, or nobody is sure.
        ("pt", "Eu acho que uns 30% das pessoas fazem isso."),
        ("pt", "Não sei se é assim, mas acho que são 40 pessoas."),
        ("en", "I think around 30% of people do that."),
        ("es", "Creo que un 30% de la gente hace eso."),
        // Numbers that are names, hours, dates.
        ("pt", "A reunião é às 7 da noite."),
        ("pt", "Isso saiu na versão 12 do programa."),
        ("pt", "Em 2024 a gente mudou de escritório."),
        ("pt", "Clica no botão 3, espera 10 segundos e clica de novo."),
        ("en", "The meeting is at 7."),
        ("en", "This came in version 12."),
        ("es", "La reunión es a las 7 de la tarde."),
        // Life.
        ("pt", "Meu filho fez 10 anos ontem."),
        (
            "pt",
            "Ontem eu gastei 200 reais no mercado, mas isso não vem ao caso.",
        ),
        ("en", "My son turned 10 yesterday."),
        ("pt", "Calma, Rodrigo, já vou!"),
        ("pt", "Que coisa mais linda!"),
        // Somebody else said it, or somebody asks it.
        ("pt", "Ele disse que o mais importante é a cor."),
        ("en", "He said the most important thing is the colour."),
        ("pt", "Quanto custa, 5 mil reais?"),
        ("es", "¿Cuánto cuesta, 5 mil pesos?"),
        // It denies nothing.
        ("pt", "Não é que ele não sabia, é que ninguém avisou."),
        // The recording itself.
        ("pt", "Deu erro, não é possível, deixa eu tentar de novo."),
        ("pt", "Deixa o seu like e se inscreve no canal."),
        ("pt", "O vídeo tem uns 10 minutos."),
        ("pt", "Vou te mostrar 3 coisas hoje."),
        ("pt", "Muito obrigado e até a próxima aula."),
        ("en", "Let me try that again, sorry."),
        ("en", "Don't forget to like and subscribe."),
        ("es", "Suscríbete al canal y dale like."),
        ("es", "Perdón, lo intento otra vez."),
        // Said as everything else is.
        ("pt", "Aqui a gente tem o menu, aqui a gente tem o painel."),
        ("pt", "Depois disso o sistema abre a tela do pedido."),
        // Of somebody, however it is announced.
        ("pt", "O mais importante é que a senha é 482190."),
        ("pt", "Guarda isso: o código é 938201."),
        ("en", "The most important thing: my password is sunflower."),
    ];
    for (lang, text) in table {
        let v = found(lang, text);
        let best = v.first().map_or(0.0, |d| d.score);
        assert!(best < LEAST, "{best:.2} {text}: {:?}", v[0].what);
    }
}

#[test]
fn a_secret_is_not_shown_in_the_sentence_that_answers_either() {
    let shown = |text: &str| {
        found("pt", text)
            .into_iter()
            .map(|d| [d.what.kicker, d.what.text, d.what.detail].join(" "))
            .collect::<Vec<_>>()
            .join(" ")
    };
    for text in [
        "Qual é a senha? Girassol 22.",
        "A minha senha é essa. 482 190.",
        "Qual é a senha do portão? Girassol, e o portão novo custa 90 reais por mês.",
        "Qual é o código do portão? Girassol 42, e o portão novo custa 90 reais por mês.",
        "Primeiro, abra o painel. Segundo, a senha é 4821. Terceiro, exporte o arquivo.",
    ] {
        let shown = shown(text);
        assert!(
            !shown.contains(|c: char| c.is_ascii_digit()) && !shown.contains("irassol"),
            "{text}: {shown}"
        );
    }
    // The small line may be of the sentence before.
    for text in [
        "Quanto custa a senha girassol azul? O preço é noventa reais.",
        "São três passos pra senha girassol. Abre o painel, escolhe a região e exporta o arquivo.",
    ] {
        let shown = shown(text);
        assert!(!shown.contains("irassol"), "{text}: {shown}");
    }
    // Neither of the two says it alone.
    for two in [
        ["Qual é o código?", "4 8 2 1."],
        ["Qual é o código do portão novo?", "É 4821."],
    ] {
        let told = [two[0], two[1], "Agora abra o painel."].map(String::from);
        assert_eq!(tell_secrets(&told), [true, true, false], "{two:?}");
    }
    // What is said before and after it is as good as ever.
    let v = found(
        "pt",
        "Assistir não é aprender. A senha é 4821. O segredo é repetir todo dia.",
    );
    assert_eq!(v.iter().filter(|d| d.score >= LEAST).count(), 2);
}

#[test]
fn what_opens_something_or_is_of_somebody_is_noticed() {
    for s in [
        "A senha é 4 8 2 1.",
        "A senha é quatro oito dois um",
        "A senha do sistema é 482190.",
        "Anota aí: senha, 4821.",
        "O login é admin e a senha é admin 123.",
        "A senha é girassol.",
        "Login: admin.",
        "Senha do wifi: girassol azul.",
        "Qual é a senha?\nGirassol azul",
        "Qual é a senha? Girassol azul",
        "Coloquei de senha marina2024",
        "482190 é a senha do wifi",
        "O meu CPF é 123.456.789-00.",
        "CPF 123.456.789-00",
        "O número do cartão é 4111 1111 1111 1111.",
        "O telefone é 69 99999-1234.",
        "Me chama no WhatsApp 69 99999-1234",
        "A minha conta é 12345-6 e a agência é 1234.",
        "O token é 938201, pode copiar.",
        "O código que chegou foi o 482 190.",
        "938201 é o código",
        "O CEP é 76870-000",
        "My password is 482190.",
        "The password is sunflower.",
        "The code is 938201.",
        "Your pin is one two three four",
        "My social security number is 123-45-6789.",
        "My account number is 000123456",
        "La contraseña es 482190.",
        "El código es 938201.",
        // The letters of a passport are read apart from its digits.
        "Meu passaporte é FZ 123456.",
        "My passport number is C 1234567.",
        "My driver's license number is D 1234567.",
        "Mi NIE es X 1234567 L.",
        "Mi RFC es GOMA 800101 AB1.",
        // Three digits are enough for the one on the back of a card, and four for any other.
        "O código de segurança é 482.",
        // Letters and digits, where they are said to be something, and with many digits wherever they are.
        "O protocolo é AB12",
        "Your key is b7k9x2",
        "Aqui é ghp12ab34cd.",
        // In the year there is no telephone, and there is one after it.
        "Em 2024 o número era 2 7 8 9 0 1 2 3.",
        // An amount is not a document, but this is none.
        "Anota: 4000 4000 123.",
        // Nor are these amounts: a number of somebody is said in many ways.
        "Mi cédula es doce millones 345 mil 678.",
        "El código es 48 mil 213.",
        "Mi DNI es treinta y dos millones ciento cuarenta mil quinientos sesenta y siete.",
        "O número da minha identidade é 12.345.678.",
        "Meu passaporte tem o número FZ 123456.",
        "O cartão termina com 4821.",
        "My ID ends in 4821.",
        "Call me at 555 4821.",
        // What it is may only be said after it.
        "Digita aí 4 5 6 1, que é a senha do cofre.",
        "São 4 números, 7, 3, 9 e 1, essa é a senha.",
        "Escriban 4 5 6 1, que es la clave.",
        "Type 4 5 6 1, and that's the password.",
        "It went from 1234 to 5678, the password.",
        "Usei 7391 como senha.",
        "Put 7391 in the password field.",
        "A minha senha é o gato azul 42.",
        "Eu uso a senha abacaxi 42.",
        "Digita aí 482190 por favor.",
        "Chegou o código de verificação 482190 por mensagem.",
        "Meu CPF é 123 456 789 00 por favor não passa pra ninguém.",
        // However the sentence goes on.
        "A senha do portão é girassol e vale pra todo mundo.",
        "My password is blue giraffe and nobody knows it.",
        "La clave del wifi es girasol azul y sirve para todos.",
        // And the one of before is one too.
        "O código mudou de 1234 para 5678.",
        "The code changed from 4821 to 9917.",
        "La clave pasó de 1234 a 5678.",
        // What counts nothing opens something, or is of somebody.
        "4821",
    ] {
        assert!(tells_a_secret(s), "{s}");
    }
    for s in [
        "Nunca compartilhe a sua senha com ninguém.",
        "Senhas: como guardar.",
        "81% das invasões começam com uma senha fraca.",
        "300 pessoas usam a mesma senha",
        "A senha precisa ter pelo menos 12 caracteres.",
        "São três documentos: RG, CPF e comprovante.",
        "O código tem 1000 linhas.",
        "Nosso código foi de 2000 linhas pra 300.",
        "O código passou de 2000 linhas para 300.",
        "Em 2019, a senha era a mesma para todo mundo.",
        "A senha é trocada a cada 90 dias.",
        "Uns 1500 alunos usam a mesma senha.",
        "A senha é o ponto fraco de toda empresa.",
        "A senha é fraca e todo mundo usa a mesma.",
        "The password is required and has to be typed twice.",
        "La contraseña es obligatoria y se cambia cada 90 días.",
        "Digita 1500 no campo do valor.",
        "A conta passou de 1200 para 800 reais.",
        "Foram 1500 pedidos, que é o recorde da conta.",
        "A conta foi de 1500 reais.",
        "O cartão cobra 4500 reais de limite",
        "O token é cobrado por palavra.",
        "O faturamento foi de 482190 reais.",
        "Em 2024 a gente vendeu 12 mil sacas.",
        "Compare 2022 2023 2024 na mesma tabela.",
        "Passou de 12000000 no ano passado.",
        "Never share your password with anyone.",
        "The error code is 404.",
        "The license costs 1200 dollars a year.",
        "Your account has 12,000 followers",
        "Cambia tu contraseña cada 90 días.",
        "De 2019 a 2023 a gente abriu 14 lojas.",
        "",
        "é",
    ] {
        assert!(!tells_a_secret(s), "{s}");
    }
}

/// Each text of `secrets.txt`, sentence by sentence, as the AI is given them.
#[test]
fn what_is_around_a_sentence_tells_whether_it_is_a_secret() {
    let mut wrong = vec![];
    let lines = include_str!("secrets.txt").lines();
    for l in lines.filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let (want, text) = l.split_once(' ').unwrap();
        let mut all = vec![String::new()];
        for w in text.split_whitespace() {
            if all.last().unwrap().ends_with(['.', '?', '!', '…']) {
                all.push(String::new());
            }
            let one = all.last_mut().unwrap();
            *one += if one.is_empty() { "" } else { " " };
            *one += w;
        }
        let told = tell_secrets(&all);
        let got: String = told.iter().map(|b| if *b { '+' } else { '-' }).collect();
        if got != want {
            wrong.push(format!("{got} {text}"));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} are told in another way:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

#[test]
fn a_number_that_nobody_said_is_noticed() {
    for (lang, said, shown) in [
        ("pt", "Aí ela vendia por 2 e 35, um absurdo.", "R$ 2,35"),
        ("pt", "Foram vinte e três mil reais de frete", "R$ 23 mil"),
        ("pt", "Foram 23 mil reais de frete", "R$ 23.000"),
        ("pt", "São três passos", "3 passos"),
        ("pt", "Caiu trinta e oito por cento.", "38%"),
        ("pt", "Sem número nenhum", "Teste antes, corrija depois"),
        (
            "en",
            "It took eleven minutes, now it's 40 seconds.",
            "11 minutes\n40 seconds",
        ),
        ("en", "We raised 1.5 million", "$1.5 million"),
        ("es", "Son veintitrés pesos", "23 pesos"),
        ("fr", "On a gagné 1 200 euros et 38 %", "38 %"),
        ("", "10k por mês", "10 mil"),
    ] {
        assert!(numbers_were_said(shown, said, lang), "{said} -> {shown}");
    }
    for (lang, said, shown) in [
        ("pt", "Foram 23 mil reais de frete", "R$ 230 mil"),
        ("pt", "Caiu muito", "38%"),
        ("pt", "Foram dois meses", "3 meses"),
        ("en", "It took 11 minutes", "11 minutes\n40 seconds"),
        ("fr", "On a gagné beaucoup", "38 %"),
    ] {
        assert!(!numbers_were_said(shown, said, lang), "{said} -> {shown}");
    }
}

// -------------------------------------------------------------------------------- what the video shows

/// A sentence of a narration: what is said, the silence before it in ms, how much it is stressed (0 to 3),
/// which words are, and what is on the screen: `still`, `busy` or `slides`.
#[derive(Deserialize, Clone)]
struct Told(String, i64, u8, Vec<String>, String);
#[derive(Deserialize)]
struct Narration {
    id: String,
    lang: String,
    told: Vec<Told>,
    /// The sentences that somebody who edits videos would put on the screen, and how strong each one is.
    #[serde(default)]
    peaks: Vec<(usize, u8)>,
    /// And the ones they never would.
    #[serde(default)]
    never: Vec<usize>,
}

/// The same numbers every time.
struct Dice(u64);
impl Dice {
    /// -1..1
    fn roll(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 23) as f32 - 1.0
    }
}

struct Recorded {
    project: Project,
    analysis: TakeAnalysis,
    /// Where each sentence is in the recording.
    at: Vec<TimeRange>,
}
impl Recorded {
    fn edit(&mut self) -> AutoEditReport {
        self.edit_with(&AutoEditOptions::default())
    }
    fn edit_with(&mut self, o: &AutoEditOptions) -> AutoEditReport {
        auto_edit(
            &mut self.project,
            &HashMap::from([("t".to_string(), self.analysis.clone())]),
            o,
        )
    }
    /// The same as cutting it by hand, before or after the edit.
    fn cut(&mut self, what: TimeRange) {
        let clip = self.project.clips.iter_mut().find(|c| c.take_id().is_some());
        let cut = Cut::new(what.start, what.end, CutReason::Manual);
        clip.unwrap().cuts.push(cut);
    }
    fn telemetry(&mut self) -> &mut Telemetry {
        self.analysis.telemetry.as_mut().unwrap()
    }
    /// When each one is in the video, which sentence it begins with, and what it is.
    fn shown(&self) -> Vec<(TimeRange, usize, Highlight)> {
        let map = TimelineMap::new(&self.project);
        let of = |o: &Overlay| {
            let OverlayKind::Highlight(h) = &o.kind else {
                return None;
            };
            let first = o.span.start + h.beats.iter().copied().min().unwrap_or(0);
            Some((*map.shown(o).first()?, self.sentence(first), h.clone()))
        };
        self.project.overlays.iter().filter_map(of).collect()
    }
    fn sentence(&self, t: Us) -> usize {
        self.at.iter().rposition(|s| s.start <= t + 50 * MS).unwrap_or(0)
    }
}
/// The recording of somebody who reads it as it is written.
fn record(n: &Narration, camera: bool) -> Recorded {
    let mut dice = Dice(n.id.bytes().fold(0x9e37_79b9_7f4a_7c15, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100_0000_01b3)
    }));
    let (mut words, mut at, mut db): (Vec<Word>, Vec<TimeRange>, Vec<f32>) = (vec![], vec![], vec![]);
    let mut t = 500 * MS;
    let quiet = |db: &mut Vec<f32>, dice: &mut Dice, until: Us| {
        while (db.len() as Us) * LevelTrack::HOP < until {
            db.push(-62.0 + 2.0 * dice.roll());
        }
    };
    let plain = |w: &str| {
        w.chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
            .to_lowercase()
    };
    for Told(text, pause, emphasis, stressed, _) in &n.told {
        t += pause.clamp(&0, &6000) * MS;
        let start = t;
        let force = *emphasis as f32;
        for w in text.split_whitespace() {
            let word = plain(w);
            let stressed = stressed
                .iter()
                .any(|x| x.split_whitespace().any(|x| plain(x) == word));
            let digits = if w.contains(|c: char| c.is_ascii_digit()) {
                5.0
            } else {
                0.0
            };
            let slow = 1.0 + 0.07 * force + if stressed { 0.2 } else { 0.0 };
            let long =
                (0.09 + 0.052 * (word.chars().count() as f32 + digits)) * slow * (1.0 + 0.12 * dice.roll());
            let end = t + secs(long as f64);
            words.push(Word::new(w, t, end));
            quiet(&mut db, &mut dice, t);
            let level = -24.0 + 1.6 * force + if stressed { 3.0 } else { 0.0 } + 2.2 * dice.roll();
            while (db.len() as Us) * LevelTrack::HOP < end {
                db.push(level + 3.0 * dice.roll());
            }
            t = end
                + if w.ends_with([',', ';', ':']) {
                    170 * MS
                } else {
                    25 * MS
                };
        }
        at.push(TimeRange::new(start, t));
        t += 120 * MS;
    }
    let duration = t + 1500 * MS;
    quiet(&mut db, &mut dice, duration);
    let voice = db.iter().map(|d| if *d > -45.0 { 0.95 } else { 0.03 }).collect();

    let mut tel = Telemetry {
        cursor: [0, 100 * MS].map(|t| CursorSample { t, x: 0.5, y: 0.5 }).to_vec(),
        scale: 2.0,
        ..Telemetry::default()
    };
    let mut slides = false;
    for (Told(.., screen), r) in n.told.iter().zip(&at) {
        if (screen == "slides") != slides {
            slides = !slides;
            tel.fullscreen.push(FullscreenChange {
                t: r.start - 100 * MS,
                on: slides,
            });
        }
        if screen == "busy" {
            // Works through the whole sentence: goes somewhere, clicks, writes.
            let mut t = r.start;
            while t < r.end {
                let from = *tel.cursor.last().unwrap();
                let to = (0.5 + 0.4 * dice.roll(), 0.5 + 0.4 * dice.roll());
                for k in 0..=12 {
                    let q = k as f32 / 12.0;
                    let (x, y) = (from.x + (to.0 - from.x) * q, from.y + (to.1 - from.y) * q);
                    tel.cursor.push(CursorSample {
                        t: t + k * 50 * MS,
                        x,
                        y,
                    });
                }
                t += 700 * MS;
                tel.clicks.push(Click {
                    t,
                    x: to.0,
                    y: to.1,
                    button: Button::Left,
                    up: t + 80 * MS,
                });
                tel.typing.extend((0..6).map(|i| t + 500 * MS + i * 160 * MS));
                t += 2000 * MS;
            }
        }
    }
    tel.typing.retain(|t| *t < duration);
    tel.clicks.retain(|c| c.t < duration);
    tel.cursor.retain(|c| c.t < duration);
    let take = Take {
        id: "t".into(),
        duration,
        mic: Some(MediaRef::new("mic.wav")),
        camera: camera.then(|| MediaRef::new("camera.mp4")),
        transcript: Some(Transcript {
            lang: n.lang.clone(),
            words,
        }),
        ..Default::default()
    };
    Recorded {
        project: Project::from_take("Aula", take),
        analysis: TakeAnalysis {
            telemetry: Some(tel),
            levels: Some(LevelTrack {
                hop: LevelTrack::HOP,
                db,
                voice,
            }),
            ..Default::default()
        },
        at,
    }
}

/// Sixty-four narrations as people speak, written for this test by an AI together with what somebody who edits
/// videos would put on the screen and what never. Nobody read them before they were measured, once each, with
/// rules that were ready: of what was shown of the first sixteen, 87 of every 100 were main points, 11 were
/// neither here nor there and 2 were wrong; of the next twelve 80, 13 and 7; of the next 87, 13 and none; of the
/// next, where people fall silent in the middle of a sentence, 88, 9 and 3 with the rules of before; and of the
/// last twelve 95, 5 and none. Whoever changes a rule sees here what it does to people who say "né" and go back
/// in the middle of a sentence. With `--nocapture`, all of it.
#[test]
fn most_of_what_is_shown_is_a_main_point() {
    let all: Vec<Narration> = serde_json::from_str(include_str!("narrations.json")).unwrap();
    for camera in [false, true] {
        let (mut good, mut bad, mut total, mut strong, mut met) = (0, vec![], 0, 0, 0);
        for n in &all {
            let mut r = record(n, camera);
            r.edit();
            let strength = |i: usize| n.peaks.iter().find(|p| p.0 == i).map(|p| p.1);
            let mut seen = vec![];
            for (at, first, h) in r.shown() {
                // It may begin with the sentence before the one that matters.
                let last = r.sentence(
                    r.at[first].start + h.beats.iter().max().unwrap() - h.beats.iter().min().unwrap(),
                );
                let s = (first..=last).find(|i| strength(*i).is_some()).unwrap_or(first);
                let what = format!(
                    "{}: {} | {} | {}",
                    n.id,
                    h.kicker,
                    h.text.replace('\n', " / "),
                    h.detail
                );
                println!("{:6.1}s {:?} {what}", to_secs(at.start), strength(s));
                total += 1;
                seen.push(s);
                match strength(s) {
                    Some(_) => good += 1,
                    None if n.never.contains(&s) => bad.push(what),
                    None => {}
                }
            }
            strong += n.peaks.iter().filter(|p| p.1 == 3).count();
            met += n.peaks.iter().filter(|p| p.1 == 3 && seen.contains(&p.0)).count();
        }
        println!(
            "{total}: {good} good, {} bad; {met} of the {strong} strongest",
            bad.len()
        );
        assert!(total >= 320, "only {total}");
        assert!(good * 100 >= total * 80, "{good} of {total}");
        assert!(bad.len() * 100 <= total * 5, "{} of {total}: {bad:#?}", bad.len());
        assert!(met * 100 >= strong * 35, "{met} of {strong}");
    }
}

/// Whoever watches does not look at an empty panel, and has the time to see where a number stops.
#[test]
fn a_panel_comes_with_what_it_says_and_stays_for_what_it_counts() {
    let all: Vec<Narration> = serde_json::from_str(include_str!("narrations.json")).unwrap();
    for n in &all {
        let mut r = record(n, false);
        r.edit();
        let map = TimelineMap::new(&r.project);
        for o in &r.project.overlays {
            let OverlayKind::Highlight(h) = &o.kind else {
                continue;
            };
            let at = map.resolve(&o.span)[0];
            let comes = |b: &Us| map.source_to_timeline_or_next("t", o.span.start + b).unwrap();
            let (first, last) = (
                h.beats.iter().map(comes).min().unwrap(),
                h.beats.iter().map(comes).max().unwrap(),
            );
            let wait = first - at.start;
            assert!((0..=WAITS).contains(&wait), "{}: {wait} {h:?}", n.id);
            let stays = match h.look {
                Number => COUNTS,
                Compare => COUNTS_AGAIN,
                _ => 0,
            };
            let cut = at.end == map.segments.last().unwrap().out.end;
            assert!(
                cut || at.end - last >= stays,
                "{}: {:?} {h:?}",
                n.id,
                at.end - last
            );
        }
    }
}

/// Said plainly, one after the other, with nothing happening on the screen.
fn lesson(told: &[&str]) -> Narration {
    let still = |s: &&str| Told(s.to_string(), 400, 0, vec![], "still".into());
    Narration {
        id: "lesson".into(),
        lang: "pt".into(),
        told: told.iter().map(still).collect(),
        peaks: vec![],
        never: vec![],
    }
}
const HELLO: &str = "Oi pessoal, tudo bem com vocês, sejam muito bem-vindos a mais uma aula.";
const TALK: &str = "Depois disso o sistema abre a tela do pedido e a gente confere os dados com calma.";
const MORE: &str = "Essa parte da tela mostra a lista de pedidos que chegaram pela loja durante a semana.";
const SECRET: &str = "O segredo é repetir todo dia.";
const FELL: &str = "O tempo de entrega foi de 30 dias para 2 dias.";

/// Nobody who watches can tell that "acacha medida" was heard wrong, and without its small lines a highlight may
/// say something else: it is shown whole or not at all, but for two of those lines. The recogniser is not sure
/// of the words after a "~".
#[test]
fn a_highlight_shows_only_what_was_heard_well() {
    let shown = |lang: &str, text: &str| {
        let plain = text.replace('~', "");
        let mut n = lesson(&[HELLO, TALK, MORE, TALK, &plain, TALK, MORE, TALK]);
        n.lang = lang.into();
        let mut r = record(&n, false);
        let at = r.at[4];
        let words = &mut r.project.takes[0].transcript.as_mut().unwrap().words;
        let words = words.iter_mut().filter(|w| at.contains(w.start));
        for (w, said) in words.zip(text.split_whitespace()) {
            assert_eq!(w.text, said.replace('~', ""));
            if said.starts_with('~') {
                w.confidence = 0.2;
            }
        }
        r.edit();
        let all = r.shown().into_iter();
        all.map(|(_, _, h)| [h.kicker, h.text.replace('\n', " / "), h.detail].join(" | "))
            .collect::<Vec<_>>()
            .join(" + ")
    };
    for (lang, text, want) in [
        // Above it, in it or below it.
        ("pt", "O tempo de entrega foi de 30 dias para 2 ~dias.", ""),
        (
            "pt",
            "São três ~passos: abrir a caixa, medir a peça e chamar o cliente.",
            "",
        ),
        (
            "pt",
            "São três passos: abrir a caixa, medir a ~peça e chamar o cliente.",
            "",
        ),
        ("pt", "As ~vendas cresceram 38% este ano.", ""),
        ("pt", "As vendas cresceram 38% este ~ano.", ""),
        ("en", "The company has 50,000 dollars in ~debt.", ""),
        // "Cobra | 50 reais" says that they do.
        ("pt", "A gente não ~cobra 50 reais de entrega.", ""),
        ("pt", "A gente ~não cobra 50 reais de entrega.", ""),
        ("pt", "Nunca ~pague mais de 30% de entrada.", ""),
        ("pt", "O ~bônus não chega a 40% do salário.", ""),
        ("pt", "~Nem 10% dos clientes voltam a comprar.", ""),
        ("en", "You don't ~need $3,000 to start.", ""),
        ("es", "No ~cobramos 5,000 pesos por el envío.", ""),
        // And a list may be of what is not there.
        (
            "pt",
            "A ~garantia exclui três coisas: tela, bateria e carregador.",
            "",
        ),
        (
            "pt",
            "A garantia ~exclui três coisas: tela, bateria e carregador.",
            "",
        ),
        (
            "pt",
            "Tem três coisas que eu ~parei de fazer: abrir a caixa, molhar a peça e apertar demais.",
            "",
        ),
        (
            "pt",
            "Nunca ~misture estas três coisas: água sanitária, vinagre e álcool.",
            "",
        ),
        (
            "en",
            "Never ~mix these three things: bleach, vinegar and alcohol.",
            "",
        ),
        (
            "es",
            "La ~garantía no cubre tres cosas: pantalla, batería y cargador.",
            "",
        ),
        // When it holds, how much of it, and how often.
        ("pt", "O desconto é de 50%, mas só na ~segunda unidade.", ""),
        ("pt", "Se você ~atrasar, você perde 20% do desconto.", ""),
        (
            "pt",
            "O tempo de entrega foi de 30 dias para 2 dias, mas só na ~capital.",
            "",
        ),
        ("pt", "A gente ~perde menos de 10% dos clientes por ano.", ""),
        ("pt", "A ~taxa é de no máximo 3% por venda.", ""),
        ("pt", "O plano custa 20 reais por ~mês.", ""),
        ("en", "The discount is 50%, but only on the ~second unit.", ""),
        ("en", "We ~lose less than 10% of the customers per year.", ""),
        ("en", "The plan costs 20 dollars per ~month.", ""),
        // All the words of an amount are in "R$ 2.500", and "dois mil" in "120 dos 2 mil".
        ("pt", "O frete custou dois ~mil e quinhentos reais este mês.", ""),
        ("pt", "O projeto custou ~meio milhão de reais este ano.", ""),
        ("pt", "O projeto custou ~um milhão de reais este ano.", ""),
        (
            "pt",
            "A empresa faturou três e ~meio milhões de reais este ano.",
            "",
        ),
        ("pt", "O frete custou 400 ~reais este mês.", ""),
        ("pt", "O lanche custou 2 reais e 35 ~centavos este mês.", ""),
        ("pt", "As vendas cresceram 38 ~porcento este ano.", ""),
        ("en", "We sold 10 ~thousand units this year.", ""),
        ("en", "Sales grew three ~point five percent this year.", ""),
        ("en", "The project cost ~half a million dollars this year.", ""),
        (
            "pt",
            "A gente mandou ~dois mil e-mails e só 120 deles responderam.",
            "",
        ),
        // Another "não" and another "30" are of something else.
        (
            "pt",
            "Isso não muda nada no sistema. O mais importante é ~não apagar a pasta de fotos.",
            "",
        ),
        (
            "pt",
            "São 30 alunos na turma. O tempo de entrega foi de ~30 dias para 2 dias.",
            "",
        ),
        (
            "pt",
            "A gente abre às 8 e fecha às 18. As vendas cresceram ~18% este ano.",
            "",
        ),
        // That one is only drawn.
        ("pt", "O calcário ~não é adubo, é corretivo.", ""),
        ("pt", "O preço ~não é 3 e 42, é 5,65.", ""),
        ("en", "The report is ~not a cost, it is an investment.", ""),
        // Short words that say what it is, or which way round.
        ("pt", "O segredo é a ~IA no atendimento.", ""),
        ("pt", "O mais importante é medir ~antes de cortar.", ""),
        ("pt", "O mais importante é gastar ~menos do que ganha.", ""),
        ("pt", "O mais importante é vender ~mais do que compra.", ""),
        ("pt", "O sistema erra ~menos de 1% das notas.", ""),
        ("en", "The secret is to eat ~before the workout.", ""),
        // "O segredo" is above it, and "o truque" is what was heard.
        ("pt", "O ~truque é repetir todo dia.", ""),
        ("pt", "O ~risco é salvar o arquivo na pasta.", ""),
        // Small words count too: this was "our sales increased".
        ("en", "Our a ~all is increased 38% in three months.", ""),
        ("pt", "O segredo é treinar ~com calma.", ""),
        // The name of what took two times can be left out.
        (
            "pt",
            "O tempo de ~entrega foi de 30 dias para 2 dias.",
            " | 30 dias / 2 dias | ",
        ),
        (
            "en",
            "The ~delivery time was 30 days and now it is 2 days.",
            " | 30 days / 2 days | ",
        ),
        // Not what is denied, refused or only tried, nor whose the prices are.
        ("pt", "O ~erro não é perguntar, é ficar calado.", ""),
        (
            "pt",
            "Ninguém acredita que o ~prazo caiu de 30 dias para 2 dias.",
            "",
        ),
        ("en", "We ~tried to cut the time from 30 days to 2 days.", ""),
        (
            "en",
            "He refused to drop the ~rent from 1,200 to 900 dollars.",
            "",
        ),
        (
            "pt",
            "O ~concorrente cobrava 100 reais e agora cobra 50 reais.",
            "",
        ),
        ("en", "Our ~losses grew from 10,000 to 50,000 dollars.", ""),
        // So can the time in which something grew or fell: that was "em três meses".
        (
            "pt",
            "As vendas cresceram 38% ~entre esses meses.",
            "As vendas cresceram | 38% | ",
        ),
        ("en", "Sales grew 38% in ~three months.", "Sales grew | 38% | "),
        ("pt", "As vendas cresceram 38% em três ~meses.", ""),
        ("pt", "A empresa não cresceu 300% em ~três meses.", ""),
        ("en", "You can earn up to 5,000 dollars in ~six months.", ""),
        ("pt", "As vendas cresceram 38% a ~cada três meses.", ""),
        ("pt", "O preço cai 10% ~por ano.", ""),
        ("pt", "Custa 90 reais ~em três meses.", ""),
        // How many they are can be counted: "3" and "três" are said in the same way.
        (
            "pt",
            "São ~3 passos: abrir a caixa, medir a peça e chamar o cliente.",
            "3 passos | Abrir a caixa / Medir a peça / Chamar o cliente | ",
        ),
        (
            "en",
            "There are ~three steps: open the box, measure the part and call the customer.",
            "Three steps | Open the box / Measure the part / Call the customer | ",
        ),
        ("pt", "Você precisa de três coisas: ~3 ovos, leite e farinha.", ""),
        (
            "pt",
            "São três passos em ~três dias: abrir a caixa, medir a peça e chamar o cliente.",
            "",
        ),
        // A list that goes does not leave a piece of itself behind.
        (
            "en",
            "There are three ways to pay, there's the card, there's cash, and there's the ~transfer.",
            "",
        ),
        // What is not shown, or is only what it is called, takes nothing with it.
        (
            "pt",
            "As vendas cresceram trinta ~e oito por cento este ano.",
            "As vendas cresceram | 38% | este ano",
        ),
        (
            "pt",
            "Esse é o ~segredo da casa. O truque é repetir todo dia.",
            "O segredo | *Repetir* todo dia | ",
        ),
        (
            "pt",
            "Antes eu levava 4 horas pra fechar as ~duas caixas, agora eu levo 30 minutos.",
            " | 4 horas / 30 minutos | ",
        ),
        (
            "pt",
            "A gente abre ~30 caixas aqui. As vendas cresceram trinta por cento este ano.",
            "As vendas cresceram | 30% | este ano",
        ),
        (
            "en",
            "You need two things: an hour and a half ~and a good chair.",
            "You need two things | An hour and a half / A good chair | ",
        ),
    ] {
        assert_eq!(shown(lang, text), want, "{text}");
        // It is the doubt that takes it away.
        assert_ne!(shown(lang, &text.replace('~', "")), "", "{text}");
    }
}

/// "Nunca… misture estas três coisas": whoever stops to think there has not said yet what it is of.
#[test]
fn a_never_waits_for_what_it_forbids() {
    let shown = |lang: &str, text: &str| {
        let mut n = lesson(&[HELLO, TALK, MORE, TALK, text, TALK, MORE, TALK]);
        n.lang = lang.into();
        let mut r = record(&n, false);
        r.edit();
        let all = r.shown().into_iter();
        all.map(|(_, _, h)| [h.kicker, h.text.replace('\n', " / ")].join(" | "))
            .collect::<Vec<_>>()
            .join(" + ")
    };
    for (lang, text, want) in [
        (
            "pt",
            "Nunca hum hum hum misture estas três coisas: água sanitária, vinagre e álcool.",
            "Nunca misture estas três coisas | Água sanitária / Vinagre / Álcool",
        ),
        (
            "pt",
            "A gente não hum hum hum cobra 50 reais de entrega.",
            "A gente não cobra | R$ 50",
        ),
        (
            "pt",
            "Você não deve, em hipótese alguma, pagar mais de 30% de entrada.",
            "",
        ),
        (
            "en",
            "You should never um uh um uh pay more than 20 dollars for this.",
            "You should never pay more than | $20",
        ),
        ("en", "You don't, honestly, need 3,000 dollars to start.", ""),
        (
            "es",
            "Nunca, bajo ninguna circunstancia, mezclen estas tres cosas: cloro, vinagre y alcohol.",
            "",
        ),
        // That one has said it already.
        ("pt", "Hoje não, custa 30 reais.", "Custa | R$ 30"),
    ] {
        assert_eq!(shown(lang, text), want, "{text}");
    }
}

/// The full stop goes away with the words before it, and the next sentence is not of the same one for that.
#[test]
fn what_is_left_of_a_sentence_that_was_cut_ends_there() {
    for (told, last, next, want) in [
        (
            "O segredo é treinar com calma e sem pressa.",
            3,
            TALK,
            "O segredo | Treinar com *calma* | ",
        ),
        ("O preço caiu 38% neste ano.", 2, TALK, "O preço caiu | 38% | "),
        // What comes next would be the rest of it if nothing had been cut.
        (
            "O preço do curso é o segredo de tudo.",
            4,
            "Mais de 90% dos alunos desistem do curso.",
            "Mais de | 90% | dos alunos desistem do curso",
        ),
        (
            "O desconto é de 50% na loja.",
            2,
            "se você pagar à vista o frete é grátis.",
            "O desconto é de | 50% | ",
        ),
    ] {
        for wait in [300, 500, 650] {
            let mut n = lesson(&[HELLO, TALK, MORE, TALK, told, next, MORE, TALK]);
            for t in &mut n.told {
                t.1 = wait;
            }
            let mut r = record(&n, false);
            r.edit();
            let at = r.at[4];
            let words = &r.project.takes[0].transcript.as_ref().unwrap().words;
            let of = |i: &usize| at.contains(words[*i].start);
            let all: Vec<usize> = (0..words.len()).filter(of).collect();
            let cut = EditOp::CutWords {
                take: "t".into(),
                words: all[all.len() - last..].to_vec(),
            };
            apply(&mut r.project, &cut).unwrap();
            r.edit();
            let all = r.shown().into_iter();
            let all = all.map(|(_, _, h)| [h.kicker, h.text, h.detail].join(" | "));
            assert_eq!(all.collect::<Vec<_>>(), [want], "{told} {wait}");
        }
    }
}

/// Whoever stops to breathe has not ended the sentence. What can only be the rest of it is, and so is what
/// comes after a comma that a recogniser wrote. For one that never writes full stops, or that forgot them for
/// a while, that says nothing: a silence is all that there is. A long one is an end. But who announced three
/// steps goes on until all three were said.
#[test]
fn a_breath_does_not_end_a_sentence() {
    const BREATH: i64 = 800;
    let shown = |parts: [&str; 2], pause: i64, forgot: Range<usize>| {
        let mut n = lesson(&[HELLO, TALK, MORE, TALK, parts[0], parts[1], TALK, MORE, TALK]);
        for (i, t) in n.told.iter_mut().enumerate() {
            t.1 = pause;
            if forgot.contains(&i) {
                t.0 = t.0.replace(['.', '?'], "");
            }
        }
        let mut r = record(&n, false);
        r.edit();
        let all = r.shown().into_iter();
        all.map(|(_, _, h)| [h.kicker, h.text.replace('\n', " / "), h.detail].join(" | "))
            .collect::<Vec<_>>()
            .join(" + ")
    };
    let fell = ["O prazo de entrega caiu de 30 dias", "para 2 dias."];
    let steps = [
        "São três passos: abrir a caixa,",
        "medir a peça e chamar o cliente.",
    ];
    // A capital letter begins another one.
    let two = ["O preço caiu 38%", "Neste ano a gente abre outra loja."];
    // Nobody ends a sentence with "da", and who thinks what to say next may take longer.
    let waits = ["O preço da", "casa caiu 38%."];
    let begins = ["O preço da", "Casa caiu 38%."];
    let (fall, three) = (
        "O prazo de entrega | 30 dias / 2 dias | ",
        "Três passos | Abrir a caixa / Medir a peça / Chamar o cliente | ",
    );
    for (parts, pause, forgot, want) in [
        (fell, BREATH, 0..0, fall),
        (steps, BREATH, 0..0, three),
        (two, BREATH, 0..0, "O preço caiu | 38% | "),
        (fell, BREATH, 0..9, fall),
        (steps, BREATH, 0..9, three),
        (steps, BREATH, 2..7, three),
        (fell, 1300, 0..0, ""),
        (steps, 1300, 0..0, three),
        (steps, 3000, 0..0, ""),
        (waits, 1800, 0..0, "O preço da casa caiu | 38% | "),
        (waits, 3000, 0..0, "Casa caiu | 38% | "),
        (begins, BREATH, 0..0, "O preço da Casa caiu | 38% | "),
        (begins, 1300, 0..0, "Casa caiu | 38% | "),
    ] {
        assert_eq!(
            shown(parts, pause, forgot.clone()),
            want,
            "{parts:?} {pause} {forgot:?}"
        );
    }
}

/// "Foto boa, preço com conta e a caixa medida" was once written down as "preso com conta e acacha medida".
#[test]
fn a_word_that_was_not_heard_well_is_not_shown() {
    const PARTS: &str = "São três passos: abrir a caixa, medir a peça e chamar o cliente.";
    let n = lesson(&[
        HELLO, TALK, MORE, TALK, FELL, TALK, MORE, TALK, SECRET, TALK, MORE, PARTS, TALK,
    ]);
    let shown = |doubts: &[(usize, &str, f32)], corrects: &[(usize, &str)]| {
        let mut r = record(&n, false);
        let mut all: Vec<usize> = vec![];
        for (i, word, sure) in doubts {
            let at = r.at[*i];
            let words = &mut r.project.takes[0].transcript.as_mut().unwrap().words;
            let found = words
                .iter()
                .position(|w| at.contains(w.start) && w.text.starts_with(word));
            words[found.unwrap()].confidence = *sure;
            all.push(found.unwrap());
        }
        for (i, text) in corrects {
            let set = EditOp::SetWord {
                take: "t".into(),
                index: all[*i],
                text: text.to_string(),
            };
            apply(&mut r.project, &set).unwrap();
        }
        r.edit();
        r.shown().iter().map(|x| x.1).collect::<Vec<_>>()
    };
    assert_eq!(shown(&[], &[]), [4, 8, 11]);
    // The number that it was, the thing, and one of the parts.
    assert_eq!(shown(&[(4, "30", 0.2)], &[]), [8, 11]);
    assert_eq!(shown(&[(8, "dia", 0.4)], &[]), [4, 11]);
    assert_eq!(shown(&[(11, "peça", 0.3)], &[]), [4, 8]);
    // "Não" turns all of it around.
    let not = lesson(&[
        HELLO,
        TALK,
        MORE,
        TALK,
        "O mais importante é não apagar a pasta de fotos.",
        TALK,
    ]);
    let with = |sure: f32| {
        let mut r = record(&not, false);
        let at = r.at[4];
        let words = &mut r.project.takes[0].transcript.as_mut().unwrap().words;
        let no = words.iter_mut().find(|w| at.contains(w.start) && w.text == "não");
        no.unwrap().confidence = sure;
        r.edit();
        r.shown().len()
    };
    assert_eq!((with(0.9), with(0.4)), (1, 0));
    // Half sure is enough for "foi", which says nothing, and for what is not shown.
    assert_eq!(
        shown(&[(4, "foi", 0.3), (8, "O", 0.3), (11, "São", 0.2)], &[]),
        [4, 8, 11]
    );
    // Who corrects a word knows what was said.
    assert_eq!(shown(&[(11, "peça", 0.3)], &[(0, "porta")]), [4, 8, 11]);
    // Heard well the first time.
    let twice = lesson(&[
        HELLO,
        TALK,
        MORE,
        TALK,
        "O segredo é repetir, repetir todo dia.",
        TALK,
    ]);
    let mut r = record(&twice, false);
    let at = r.at[4];
    let words = &mut r.project.takes[0].transcript.as_mut().unwrap().words;
    let last = words
        .iter()
        .rposition(|w| at.contains(w.start) && w.text.starts_with("repetir"));
    words[last.unwrap()].confidence = 0.2;
    r.edit();
    assert_eq!(r.shown().len(), 1);
}

#[test]
fn it_comes_in_with_the_voice_and_stays_until_it_is_read() {
    let n = lesson(&[HELLO, TALK, MORE, TALK, FELL, TALK, MORE, TALK, SECRET, TALK]);
    let mut r = record(&n, false);
    let report = r.edit();
    let v = r.shown();
    assert_eq!(v.iter().map(|x| x.1).collect::<Vec<_>>(), [4, 8]);
    assert_eq!(report.highlights, 2);
    let map = TimelineMap::new(&r.project);
    let of = |o: &&Overlay| matches!(o.kind, OverlayKind::Highlight(_));
    for (o, (at, i, h)) in r.project.overlays.iter().filter(of).zip(&v) {
        assert_eq!(
            (o.origin, &o.span.anchor),
            (Origin::Auto, &Anchor::TakePoint { take: "t".into() })
        );
        // A moment before what it says, each part with its own words, and until some time after the last.
        let words = &r.project.takes[0].transcript.as_ref().unwrap().words;
        let when = |word: &str| {
            words
                .iter()
                .find(|w| w.text == word && w.start >= r.at[*i].start)
                .unwrap()
                .start
        };
        let (parts, before) = match i {
            4 => (vec!["30", "2"], WAITS),
            _ => (vec!["repetir", "todo", "dia."], BEFORE),
        };
        assert_eq!(o.span.start, when(parts[0]) - before);
        assert_eq!(
            h.beats,
            parts.iter().map(|w| when(w) - o.span.start).collect::<Vec<_>>()
        );
        let last = map.resolve(&Span::take("t", r.at[*i].end - 200 * MS, r.at[*i].end))[0].end;
        assert!(
            at.end >= last + SEC && (SHORTEST..=LONGEST).contains(&at.len()),
            "{at:?} {last}"
        );
        // The whole picture is theirs once, and then not again so soon.
        assert_eq!(h.full, *i == 4);
    }
    // The same again gives the same, and without it they are all gone.
    let once = r.project.clone();
    assert_eq!(r.edit(), report);
    assert_eq!(r.project, once);
    let off = AutoEditOptions {
        highlights: false,
        ..Default::default()
    };
    assert_eq!(r.edit_with(&off).highlights, 0);
    assert!(r.shown().is_empty());
    // Those of the AI too, and never what somebody made.
    r.project.overlays = [Origin::Ai, Origin::Manual]
        .map(|origin| Overlay {
            id: format!("{origin:?}"),
            span: Span::timeline(20 * SEC, 24 * SEC),
            kind: OverlayKind::Highlight(Highlight {
                text: "Meu".into(),
                ..Highlight::default()
            }),
            origin,
            ..Overlay::default()
        })
        .to_vec();
    r.edit_with(&off);
    let left: Vec<&str> = r
        .project
        .overlays
        .iter()
        .filter(of)
        .map(|o| o.id.as_str())
        .collect();
    assert_eq!(left, ["Manual"]);
}

#[test]
fn whoever_watches_can_breathe_between_them() {
    let strong = [
        FELL,
        SECRET,
        "O mais importante é salvar antes de fechar.",
        "A gente economizou 12 mil reais por mês com isso.",
        "Assistir não é aprender.",
        "Só 12% dos alunos chegam ao fim do curso.",
        "O calcário não é adubo, é corretivo.",
    ];
    let told: Vec<&str> = [HELLO, TALK, MORE, TALK]
        .into_iter()
        .chain(strong.into_iter().cycle().take(40))
        .collect();
    let mut r = record(&lesson(&told), false);
    r.edit();
    let v = r.shown();
    assert!(v.len() > 5, "{v:?}");
    for (a, b) in v.iter().zip(v.iter().skip(1)) {
        assert!(
            b.0.start - a.0.start >= EVERY && b.0.start - a.0.end >= APART,
            "{:?} {:?}",
            a.0,
            b.0
        );
    }
    let whole: Vec<Us> = v.iter().filter(|x| x.2.full).map(|x| x.0.start).collect();
    assert!(
        whole.len() > 1 && whole.windows(2).all(|w| w[1] - w[0] >= WHOLE_EVERY),
        "{whole:?}"
    );
    // What was said long ago is said again, and shown again.
    let twice = |between: usize| {
        let other = [TALK, MORE].into_iter().cycle().take(between);
        let told = [HELLO, TALK, MORE, TALK, FELL].into_iter().chain(other);
        let told: Vec<&str> = told.chain([FELL, TALK, MORE]).collect();
        let mut r = record(&lesson(&told), false);
        r.edit();
        (r.shown().len(), r.at[5 + between].start - r.at[4].start > AGAIN)
    };
    assert_eq!([twice(8), twice(24)], [(1, false), (2, true)]);
    for (i, a) in v.iter().enumerate() {
        let again = v[i + 1..]
            .iter()
            .find(|b| b.2.text == a.2.text && b.0.start - a.0.start < AGAIN - 5 * SEC);
        assert!(again.is_none(), "{again:?}");
    }

    // One of these by hand, a moment before where the next one would be.
    let next = v.iter().find(|x| x.0.start > 40 * SEC).unwrap().0;
    r.project.overlays = vec![Overlay {
        id: "mine".into(),
        span: Span::timeline(next.start - 4 * SEC, next.start - 2 * SEC),
        kind: OverlayKind::Highlight(Highlight {
            text: "Meu".into(),
            ..Highlight::default()
        }),
        ..Overlay::default()
    }];
    r.edit();
    let mut v: Vec<TimeRange> = r.shown().iter().map(|x| x.0).collect();
    v.sort_by_key(|x| x.start);
    let apart = |w: &[TimeRange]| w[1].start - w[0].start >= EVERY && w[1].start - w[0].end >= APART;
    assert!(v.len() > 5 && v.windows(2).all(apart), "{v:?}");
}

/// What is so close that only one of them can be seen.
#[test]
fn the_strongest_of_two_is_the_one_that_is_shown() {
    let weak = "Assistir não é aprender.";
    let shown = |told: &[&str], clips: &dyn Fn(&Recorded) -> Option<Vec<Clip>>| {
        let mut r = record(&lesson(told), false);
        r.project.clips = clips(&r).unwrap_or(r.project.clips);
        r.edit();
        r.shown().iter().map(|x| x.1).collect::<Vec<_>>()
    };
    let around = |a, b| [HELLO, TALK, MORE, TALK, a, b, TALK, MORE];
    assert_eq!(shown(&around(weak, TALK), &|_| None), [4]);
    assert_eq!(shown(&around(weak, FELL), &|_| None), [5]);
    assert_eq!(shown(&around(FELL, weak), &|_| None), [4]);
    // The parts of a recording that were put in another order are still one video.
    let told = [
        HELLO, TALK, MORE, TALK, FELL, TALK, MORE, TALK, SECRET, TALK, MORE, TALK,
    ];
    let first = |r: &Recorded| Clip::take("t", r.at[5].start, r.at[8].end + 1500 * MS);
    let then = |r: &Recorded| Clip::take("t", r.at[4].start - 100 * MS, r.at[6].end);
    assert_eq!(shown(&told, &|r| Some(vec![first(r)])), [8]);
    assert_eq!(shown(&told, &|r| Some(vec![first(r), then(r)])), [4]);
}

/// When one can be seen, and over what: one rule at a time.
#[test]
fn there_is_a_time_and_a_place_for_each_one() {
    let still = || Telemetry {
        cursor: [0, 100 * MS].map(|t| CursorSample { t, x: 0.5, y: 0.5 }).to_vec(),
        ..Telemetry::default()
    };
    let stage = |tel: Telemetry, placed: &[Span]| {
        let take = Take {
            id: "t".into(),
            duration: 60 * SEC,
            ..Take::default()
        };
        let mut p = Project::from_take("Aula", take);
        p.overlays = (placed.iter())
            .map(|s| Overlay {
                span: s.clone(),
                ..Overlay::default()
            })
            .collect();
        Stage::new(
            &p,
            &TimelineMap::new(&p),
            &HashMap::from([("t".to_string(), tel)]),
        )
    };
    // From when to when it is seen, in seconds, and whether it takes the whole picture.
    type Times = (f64, f64);
    let coming = |s: &Stage, look, said: Times, parts: Times, others: &[(f64, f64, bool)]| {
        let others: Vec<_> = others
            .iter()
            .map(|(a, b, full)| (TimeRange::new(secs(*a), secs(*b)), *full))
            .collect();
        let said = TimeRange::new(secs(said.0), secs(said.1));
        let at = s.show(said, (secs(parts.0), secs(parts.1)), look, &others)?;
        Ok((to_secs(at.0.start), to_secs(at.0.end), at.1))
    };
    let show = |s: &Stage, look, said: Times, others: &[(f64, f64, bool)]| {
        coming(s, look, said, (said.0, said.0), others)
    };
    let plain = stage(still(), &[]);
    assert_eq!(show(&plain, Phrase, (10.0, 12.0), &[]), Ok((9.7, 13.3, true)));
    // Not for longer than anybody looks at it, unless there is always something new in it.
    assert_eq!(show(&plain, Phrase, (10.0, 18.0), &[]), Err(NoRoom::Time));
    assert_eq!(show(&plain, List, (10.0, 18.0), &[]), Ok((9.7, 19.3, true)));
    assert_eq!(show(&plain, List, (10.0, 25.0), &[]), Err(NoRoom::Time));
    // What the end of the recording leaves is enough to read it, or not.
    assert_eq!(show(&plain, Phrase, (57.7, 58.2), &[]), Ok((57.4, 60.0, true)));
    assert_eq!(show(&plain, Phrase, (58.5, 59.0), &[]), Err(NoRoom::Time));
    assert_eq!(show(&plain, Phrase, (57.0, 61.0), &[]), Err(NoRoom::Time));
    assert_eq!(show(&plain, Phrase, (61.0, 62.0), &[]), Err(NoRoom::Time));
    // The panel does not wait for a number that takes long to come, and what it gets to is read.
    let number = |said, part| coming(&plain, Number, said, (part, part), &[]);
    assert_eq!(number((10.0, 12.4), 12.0), Ok((11.3, 14.8, true)));
    assert_eq!(number((10.0, 14.0), 10.2), Ok((9.7, 15.3, true)));
    assert_eq!(
        coming(&plain, Compare, (10.0, 12.4), (11.0, 12.0), &[]),
        Ok((10.3, 15.1, true))
    );
    assert_eq!(
        coming(&plain, Phrase, (10.0, 12.4), (12.0, 12.0), &[]),
        Ok((11.3, 14.1, true))
    );
    assert_eq!(number((56.0, 58.4), 58.1), Ok((57.4, 60.0, true)));
    assert_eq!(number((56.0, 58.5), 58.3), Err(NoRoom::Time));
    // Room to breathe, from start to start and from the end to the start.
    let near = |from: f64, full: bool| show(&plain, Phrase, (from, from + 1.0), &[(5.0, 18.0, full)]);
    assert_eq!(near(19.5, false), Err(NoRoom::Close));
    assert_eq!(near(20.0, false), Ok((19.7, 22.5, true)));
    let short = |from: f64| show(&plain, Phrase, (from, from + 1.0), &[(20.0, 23.0, false)]);
    assert_eq!([short(12.0), short(29.0)], [Err(NoRoom::Close); 2]);
    assert!(short(11.0).is_ok() && short(29.4).is_ok());
    // The whole picture is not for one after the other.
    assert_eq!(near(29.0, true), Ok((28.7, 31.5, false)));
    assert_eq!(near(30.5, true), Ok((30.2, 33.0, true)));
    // Without knowing what was done on the screen, all of it may matter.
    let unknown = stage(Telemetry::default(), &[]);
    assert_eq!(show(&unknown, Phrase, (10.0, 12.0), &[]), Ok((9.7, 13.3, false)));
    // What somebody placed is there to be seen.
    let mine = stage(still(), &[Span::take("t", 13 * SEC, 20 * SEC)]);
    assert_eq!(show(&mine, Phrase, (10.0, 12.0), &[]), Err(NoRoom::Covers));
    assert_eq!(show(&mine, Phrase, (10.0, 11.0), &[]), Ok((9.7, 12.5, true)));
    // The next slide is not missed.
    let slides = |click: f64| {
        let t = secs(click);
        let (up, button) = (t + 80 * MS, Button::Left);
        stage(
            Telemetry {
                fullscreen: vec![FullscreenChange { t: 0, on: true }],
                clicks: vec![Click {
                    t,
                    x: 0.5,
                    y: 0.5,
                    button,
                    up,
                }],
                ..still()
            },
            &[],
        )
    };
    let said = (30.0, 32.0);
    assert_eq!(show(&slides(50.0), Phrase, said, &[]), Ok((29.7, 33.3, true)));
    assert_eq!(show(&slides(33.8), Phrase, said, &[]), Err(NoRoom::Covers));
    // Neither is it taken for a panel: too close to another over the whole picture, there is none.
    let other = [(15.0, 18.0, true)];
    assert_eq!(show(&slides(50.0), Phrase, said, &other), Err(NoRoom::Close));
}

/// Louder, slower and after a silence: nobody misses it, and nothing else tells it from the rest.
#[test]
fn what_is_said_with_force_is_a_point() {
    let plain = [
        HELLO,
        TALK,
        MORE,
        TALK,
        "Nunca abra anexo de desconhecido.",
        TALK,
        MORE,
        TALK,
    ];
    let mut n = lesson(&plain);
    let mut r = record(&n, false);
    r.edit();
    assert!(r.shown().is_empty(), "{:?}", r.shown());
    (n.told[4].1, n.told[4].2) = (1500, 3);
    let mut r = record(&n, false);
    r.edit();
    let v = r.shown();
    assert_eq!(v.len(), 1);
    assert_eq!((v[0].1, v[0].2.look), (4, Phrase));
    assert_eq!(v[0].2.text, "Nunca abra anexo de *desconhecido*");
    // The microphone may have begun after the screen: how loud it is has its own clock.
    let mut r = record(&n, false);
    let late = 2 * SEC;
    r.project.takes[0].mic.as_mut().unwrap().offset = late;
    let l = r.analysis.levels.as_mut().unwrap();
    let missing = (late / LevelTrack::HOP) as usize;
    l.db.drain(..missing);
    l.voice.drain(..missing);
    r.edit();
    let what = |v: Vec<(TimeRange, usize, Highlight)>| v.into_iter().map(|x| (x.1, x.2)).collect::<Vec<_>>();
    assert_eq!(what(r.shown()), what(v));
    // When nothing in it says that it matters, it has to be heard better than what does.
    let mut only = lesson(&plain);
    only.told[4] = Told(
        "Quem compra de longe devolve pelo peso.".into(),
        1500,
        3,
        vec![],
        "still".into(),
    );
    let heard = |n: &Narration, word: &str, sure: f32| {
        let mut r = record(n, false);
        let at = r.at[4];
        let words = &mut r.project.takes[0].transcript.as_mut().unwrap().words;
        let mut words = words.iter_mut().filter(|w| at.contains(w.start));
        let word = words.find(|w| w.text.trim_end_matches('.') == word);
        word.unwrap().confidence = sure;
        r.edit();
        r.shown().len()
    };
    let sure = [("peso", 0.6), ("peso", 0.7), ("de", 0.6)];
    assert_eq!(sure.map(|(word, sure)| heard(&only, word, sure)), [0, 1, 1]);
    // Where a full stop would have been written, and was not, it may be half of a sentence. For who never
    // writes one that says nothing.
    let without = |all: bool| {
        let mut n = lesson(&only.told.iter().map(|t| t.0.as_str()).collect::<Vec<_>>());
        (n.told[4].1, n.told[4].2, n.told[5].1) = (1500, 3, 800);
        for (i, t) in n.told.iter_mut().enumerate() {
            if all || i == 4 {
                t.0 = t.0.replace(['.', ','], "");
            }
            if all || i == 5 {
                t.0 = t.0.to_lowercase();
            }
        }
        let mut r = record(&n, false);
        r.edit();
        r.shown().len()
    };
    assert_eq!([without(false), without(true)], [0, 1]);
    let sure = [("desconhecido", 0.45), ("desconhecido", 0.6)];
    assert_eq!(sure.map(|(word, sure)| heard(&n, word, sure)), [0, 1]);
    // A silence in the middle of the sentence is there for what comes after it, and not for what came before.
    let waits = |told: &str| {
        let mut n = lesson(&plain);
        n.told[4].0 = told.into();
        let mut r = record(&n, false);
        r.edit();
        r.shown().len()
    };
    let told = [
        "A gente tem 14 pessoas.",
        "A gente hum hum hum tem 14 pessoas.",
        "A gente tem 14 pessoas hum hum hum e a loja abre cedo.",
    ];
    assert_eq!(told.map(waits), [0, 1, 0]);
    // Whoever works on the screen meanwhile is telling what they do, unless they stop to say it.
    let mut while_working = |pause, force| {
        n.told[4].4 = "busy".into();
        (n.told[4].1, n.told[4].2) = (pause, force);
        let mut r = record(&n, false);
        r.edit();
        r.shown().len()
    };
    assert_eq!([while_working(1500, 1), while_working(1500, 3)], [0, 1]);
}

/// Who it is and what it is about come first.
#[test]
fn the_greeting_is_no_main_point() {
    let shown = |told: &[&str]| {
        let mut r = record(&lesson(told), false);
        r.edit();
        r.shown().iter().map(|x| x.1).collect::<Vec<_>>()
    };
    assert_eq!(
        shown(&[SECRET, TALK, MORE, TALK, MORE, TALK]),
        Vec::<usize>::new()
    );
    // Until the subject has begun, it has to be worth more than later.
    let weak = "Assistir não é aprender.";
    assert_eq!(shown(&[HELLO, weak, TALK, MORE, TALK, MORE]), Vec::<usize>::new());
    assert_eq!(shown(&[HELLO, SECRET, TALK, MORE, TALK, MORE]), [1]);
    assert_eq!(shown(&[HELLO, TALK, MORE, TALK, weak, MORE]), [4]);
}

#[test]
fn what_is_there_to_be_seen_is_not_hidden() {
    let told = [HELLO, TALK, MORE, TALK, FELL, TALK, MORE];
    let shown = |change: &dyn Fn(&mut Recorded, TimeRange), camera: bool| {
        let mut r = record(&lesson(&told), camera);
        let at = r.at[4];
        change(&mut r, at);
        r.edit();
        r.shown().into_iter().map(|x| x.2.full).collect::<Vec<_>>()
    };
    assert_eq!(shown(&|_, _| {}, false), [true], "nothing moves on the screen");
    // A click, and what it opens has to be seen beside it.
    let click = |at: Us| Click {
        t: at,
        x: 0.4,
        y: 0.4,
        button: Button::Left,
        up: at + 80 * MS,
    };
    assert_eq!(
        shown(&|r, at| r.telemetry().clicks.push(click(at.start + SEC)), false),
        [false]
    );
    // A slide is read from edge to edge: over all of it, and not while it is being read.
    let slides = |from: Us| {
        move |r: &mut Recorded, at: TimeRange| {
            r.telemetry().fullscreen = vec![FullscreenChange {
                t: at.start - from,
                on: true,
            }];
        }
    };
    assert_eq!(shown(&slides(20 * SEC), false), [true]);
    let next = |r: &mut Recorded, at: TimeRange| {
        slides(20 * SEC)(r, at);
        r.telemetry().clicks.push(click(at.start - 2 * SEC));
    };
    assert_eq!(shown(&next, false), Vec::<bool>::new(), "the slide has just come");
    // The whiteboard, and what somebody placed.
    let board = |r: &mut Recorded, at: TimeRange| {
        r.telemetry().boards.push(BoardSpan {
            start: at.start - SEC,
            end: at.end + SEC,
            style: BoardStyle::default(),
        });
    };
    assert_eq!(shown(&board, false), Vec::<bool>::new());
    let mine = |kind: OverlayKind, origin: Origin| {
        move |r: &mut Recorded, at: TimeRange| {
            r.project.overlays.push(Overlay {
                span: Span::take("t", at.start, at.end),
                kind: kind.clone(),
                origin,
                ..Default::default()
            })
        }
    };
    let text = OverlayKind::Highlight(Highlight::default());
    let hides = OverlayKind::Redact {
        rect: Default::default(),
        mode: Default::default(),
    };
    assert_eq!(
        shown(&mine(text.clone(), Origin::Manual), false).len(),
        1,
        "only the one that was there"
    );
    assert_eq!(shown(&mine(text.clone(), Origin::Ai), false).len(), 1);
    assert_eq!(
        shown(&mine(text, Origin::Auto), false),
        [true],
        "an automatic one goes away"
    );
    assert_eq!(shown(&mine(hides, Origin::Manual), false), [true]);
    // Beside whoever is talking, when the camera takes the picture: for a while, or from the beginning to the
    // end.
    assert_eq!(shown(&|_, _| {}, true), [false]);
    let always = |r: &mut Recorded, _: TimeRange| r.project.camera.layout = CameraLayout::Full;
    assert_eq!(shown(&always, true), [false]);
}

#[test]
fn what_is_not_heard_is_not_shown() {
    let told = [HELLO, TALK, MORE, TALK, FELL, TALK, MORE];
    let shown = |change: &dyn Fn(&mut Recorded, TimeRange)| {
        let mut r = record(&lesson(&told), false);
        let at = r.at[4];
        change(&mut r, at);
        r.edit();
        r.shown().len()
    };
    assert_eq!(shown(&|_, _| {}), 1);
    assert_eq!(shown(&|r, at| r.cut(at)), 0);
    let hurried = |r: &mut Recorded, at: TimeRange| {
        r.project.clips[0].speeds.push(SpeedSpan {
            range: at,
            speed: 3.0,
            origin: Origin::Manual,
        });
    };
    assert_eq!(shown(&hurried), 0);
    let language = |lang: &'static str| {
        move |r: &mut Recorded, _: TimeRange| {
            r.project.takes[0].transcript.as_mut().unwrap().lang = lang.into()
        }
    };
    assert_eq!(shown(&language("pt-BR")), 1);
    assert_eq!(shown(&language("fr")), 0);
    assert_eq!(shown(&language("")), 0);
    assert_eq!(shown(&|r, _| r.project.takes[0].transcript = None), 0);
}

/// What the video shows once somebody changes it after the edit.
#[test]
fn it_goes_away_with_its_words_and_comes_back_with_them() {
    let mut r = record(&lesson(&[HELLO, TALK, MORE, TALK, FELL, TALK, MORE]), false);
    r.edit();
    let (at, before) = (r.at[4], r.shown());
    assert_eq!(before.len(), 1);
    let kept = r.project.clone();
    let word = |r: &Recorded, text: &str| {
        let words = &r.project.takes[0].transcript.as_ref().unwrap().words;
        let w = words
            .iter()
            .find(|w| w.text == text && w.start >= at.start)
            .unwrap();
        TimeRange::new(w.start, w.end)
    };
    let cut = |r: &mut Recorded, what: TimeRange| {
        r.project = kept.clone();
        r.cut(what);
    };
    // The sentence, only the "2" of it, and what was said before.
    cut(&mut r, TimeRange::new(at.start - 100 * MS, at.end));
    assert!(r.shown().is_empty(), "{:?}", r.shown());
    let two = word(&r, "2");
    cut(&mut r, two);
    assert!(r.shown().is_empty(), "{:?}", r.shown());
    let other = TimeRange::new(r.at[3].start, r.at[3].end);
    cut(&mut r, other);
    assert_eq!(r.shown().len(), 1);
    // Whoever wrote it themselves knows what they want.
    cut(&mut r, two);
    let mine = r.project.overlays.iter_mut();
    mine.for_each(|o| o.origin = Origin::Manual);
    assert_eq!(r.shown().len(), 1);
    // Without the times of the words, its first one tells.
    r.project = kept.clone();
    for o in &mut r.project.overlays {
        if let OverlayKind::Highlight(h) = &mut o.kind {
            h.beats.clear();
        }
    }
    assert_eq!(r.shown().len(), 1);
    let start = r
        .project
        .overlays
        .iter()
        .find(|o| matches!(o.kind, OverlayKind::Highlight(_)));
    let start = start.unwrap().span.start;
    r.cut(TimeRange::new(start, at.end));
    assert!(r.shown().is_empty());
    r.project = kept;
    assert_eq!(r.shown(), before);
}

#[test]
fn a_part_that_is_there_twice_is_told_about_once() {
    // The best sentence first, as an invitation, and then all of it.
    let mut r = record(
        &lesson(&[HELLO, TALK, MORE, TALK, FELL, TALK, MORE, TALK, SECRET, TALK]),
        false,
    );
    let (at, all) = (r.at[4], r.project.takes[0].duration);
    let clips = [
        // It is told about where it is first seen, when there is time for that.
        (Clip::take("t", at.start - 200 * MS, at.end + 4 * SEC), vec![4, 8]),
        (Clip::take("t", at.start - 200 * MS, at.end + SEC), vec![8]),
        (Clip::take("t", 0, all), vec![4, 8]),
    ];
    for (first, told) in clips {
        r.project.clips = vec![first, Clip::take("t", 0, all)];
        r.edit();
        let v = r.shown();
        let map = TimelineMap::new(&r.project);
        for (seen, i, h) in &v {
            let said = map.resolve(&Span::take("t", r.at[*i].start, r.at[*i].end));
            assert!(said.iter().any(|s| s.overlaps(seen)), "{h:?}");
        }
        for (a, b) in v.iter().zip(v.iter().skip(1)) {
            assert!(!a.0.overlaps(&b.0), "{a:?} {b:?}");
        }
        assert_eq!(v.iter().map(|x| x.1).collect::<Vec<_>>(), told);
    }
}

#[test]
fn what_is_always_there_leaves_room_for_it() {
    let logo = OverlayKind::Image {
        rect: crate::geom::Rect::new(0.02, 0.02, 0.1, 0.1),
        path: "logo.png".into(),
        radius: 0.0,
    };
    let bar = OverlayKind::ProgressBar {
        top: false,
        color: None,
    };
    let shown = |kind: &OverlayKind, part: f64| {
        let mut r = record(&lesson(&[HELLO, TALK, MORE, TALK, FELL, TALK, MORE]), false);
        let all = r.project.takes[0].duration;
        r.project.overlays = vec![Overlay {
            span: Span::take("t", 0, (all as f64 * part) as Us),
            kind: kind.clone(),
            ..Overlay::default()
        }];
        r.edit();
        r.shown().len()
    };
    assert_eq!([shown(&logo, 1.0), shown(&logo, 0.8)], [1, 0]);
    assert_eq!([shown(&bar, 1.0), shown(&bar, 0.8)], [1, 1]);
}

#[test]
fn what_somebody_already_wrote_is_not_written_again() {
    let shown = |text: &str, origin: Origin| {
        let mut r = record(
            &lesson(&[HELLO, TALK, MORE, TALK, FELL, TALK, MORE, TALK, SECRET, TALK]),
            false,
        );
        r.project.overlays = vec![Overlay {
            span: Span::timeline(2 * SEC, 5 * SEC),
            kind: OverlayKind::Highlight(Highlight {
                text: text.into(),
                ..Highlight::default()
            }),
            origin,
            ..Overlay::default()
        }];
        r.edit();
        r.shown().len() - 1
    };
    for origin in [Origin::Manual, Origin::Ai] {
        assert_eq!(shown("repetir *todo* dia", origin), 1);
        assert_eq!(shown("Repetir tudo", origin), 2);
    }
}

/// A pause that was cut before it may come back.
#[test]
fn it_begins_on_its_side_of_a_cut() {
    let mut n = lesson(&[HELLO, TALK, MORE, TALK, "Assistir não é aprender.", TALK, MORE]);
    n.told[4].1 = 5000;
    let mut r = record(&n, false);
    r.cut(TimeRange::new(r.at[3].end, r.at[4].start - 100 * MS));
    r.edit();
    let [(at, ..)] = r.shown()[..] else {
        panic!("{:?}", r.shown())
    };
    let map = TimelineMap::new(&r.project);
    let first = |map: &TimelineMap, r: &Recorded| map.source_to_timeline("t", r.at[4].start)[0];
    assert!(
        first(&map, &r) - at.start < BEFORE,
        "the cut is close to the voice"
    );
    for c in &mut r.project.clips {
        c.cuts.clear();
    }
    let (map, [(at, ..)]) = (TimelineMap::new(&r.project), &r.shown()[..]) else {
        panic!()
    };
    let lead = first(&map, &r) - at.start;
    assert!((0..=BEFORE).contains(&lead), "{lead}");
}

/// Recognisers are not sure of where a word begins, and a cut may take a part of it.
#[test]
fn a_word_that_begins_in_a_cut_is_said_when_it_is_heard() {
    let mut r = record(&lesson(&[HELLO, TALK, MORE, TALK, FELL, TALK, MORE]), false);
    let at = r.at[4];
    let words = &r.project.takes[0].transcript.as_ref().unwrap().words;
    let two = words
        .iter()
        .find(|w| w.text == "2" && w.start >= at.start)
        .unwrap()
        .clone();
    let part = (two.end - two.start) / 3;
    r.cut(TimeRange::new(two.start - 20 * MS, two.start + part));
    r.edit();
    let v = r.shown();
    assert_eq!(v.len(), 1);
    let of = |o: &&Overlay| matches!(o.kind, OverlayKind::Highlight(_));
    let start = r.project.overlays.iter().find(of).unwrap().span.start;
    assert_eq!(start + v[0].2.beats[1], two.start + part);
}
