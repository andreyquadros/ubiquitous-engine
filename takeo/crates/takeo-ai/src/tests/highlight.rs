//! Highlights: what the director and the chat may put on the picture, and what they may not.

use super::*;

fn highlight(sentences: [&str; 2], look: &str, lines: &[(&str, &str)]) -> Value {
    let lines: Vec<Value> = lines
        .iter()
        .map(|(t, said)| json!({"text": t, "said": said}))
        .collect();
    json!({"op": "highlight", "sentence": sentences[0], "to_sentence": sentences[1], "look": look, "kicker": "",
           "lines": lines, "detail": "", "icon": ""})
}
/// The highlights of a project, in order: when each one starts, what it says and who put it there.
fn highlights(p: &Project) -> Vec<(i64, Highlight, Origin)> {
    let mut v: Vec<_> = p
        .overlays
        .iter()
        .filter_map(|o| match &o.kind {
            OverlayKind::Highlight(h) => Some((o.span.start, h.clone(), o.origin)),
            _ => None,
        })
        .collect();
    v.sort_by_key(|h| h.0);
    v
}

/// With other words said in the place of these.
fn told(words: &[(&str, &str)]) -> Project {
    let mut p = project();
    let all = &mut p.takes[0].transcript.as_mut().unwrap().words;
    for (from, to) in words {
        all.iter_mut().find(|w| w.text == *from).unwrap().text = to.to_string();
    }
    p
}
/// What a plan makes of it, and all that was refused, whether the model was asked to correct it or not.
fn directed(p: &Project, ops: Value) -> (Project, Vec<String>) {
    let s = Server::new(vec![say(plan(ops)), say(plan(json!([])))]);
    let d = run_by(
        &s.ai(Provider::Anthropic),
        p,
        &DirectorOptions::default(),
        ops::apply_ai,
    );
    let d = d.unwrap();
    let again = s.seen().get(1).map(|r| r.input()["rejected"].clone());
    let again: Vec<String> = again.map_or(vec![], |v| serde_json::from_value(v).unwrap());
    (after_by(p, &d.ops, ops::apply_ai), [again, d.rejected].concat())
}
/// What the chat makes of it with one tool, and what the tool answered.
fn chatted(p: &Project, name: &str, input: Value) -> (Project, Value) {
    let s = Server::new(vec![
        stream("tool_use", &[tool("a", name, input)]),
        say(json!("Pronto.")),
    ]);
    let r = ask_by(&s.ai(Provider::Anthropic), p, &[(true, "anima")], ops::apply_ai).unwrap();
    let sent = s.seen()[1].json();
    let last = sent["messages"].as_array().unwrap().last().unwrap().clone();
    let told = last["content"][0]["content"].clone();
    let told = told.as_str().map_or(told.clone(), |t| {
        serde_json::from_str(t).unwrap_or_else(|_| json!({ "error": t }))
    });
    (after_by(p, &r.ops, ops::apply_ai), told)
}
/// One that the local edit made over "Pronto, o site está ativo.", said from 30.1 s on.
fn with(h: Highlight) -> Project {
    let mut p = project();
    p.overlays = vec![Overlay {
        id: "h".into(),
        span: Span::take_point("take-interno", 30_100 * MS, 3 * SEC),
        kind: OverlayKind::Highlight(h),
        origin: Origin::Auto,
        ..Default::default()
    }];
    p
}
fn phrase(text: &str) -> Highlight {
    Highlight {
        text: text.into(),
        ..Default::default()
    }
}

fn the_main_points_become_motion_graphics(apply: Edit) {
    let mut steps = highlight(
        ["s4", "s6"],
        "list",
        &[
            ("1. Abra o painel", "abra o painel"),
            ("2. *Adicione* o site", "adicionar site"),
            ("Plano gratuito", "Plano gratuito."),
        ],
    );
    steps["kicker"] = "Três passos".into();
    steps["icon"] = "list-checks".into();
    let mut alone = highlight(
        ["s12", "s12"],
        "phrase",
        &[("Emitido *sozinho*", "é emitido sozinho")],
    );
    alone["icon"] = "um ícone que não existe".into();
    let s = Server::new(vec![say(plan(json!([alone, steps])))]);
    let p = project();
    let d = run_by(&s.ai(Provider::Anthropic), &p, &DirectorOptions::default(), apply).unwrap();
    assert_eq!(d.rejected, Vec::<String>::new());
    let v = highlights(&after_by(&p, &d.ops, apply));
    assert_eq!(v.len(), 2);
    let (at, list, by) = &v[0];
    // It comes a moment before its first words, and each line with its own.
    assert_eq!((*at, *by), (15_300 * MS, Origin::Ai));
    assert_eq!(list.beats, [300 * MS, 5_800 * MS, 11_300 * MS]);
    assert_eq!(list.text, "Abra o painel\nAdicione o site\nPlano gratuito");
    assert_eq!(
        (list.kicker.as_str(), list.icon.as_str()),
        ("Três passos", "list-checks")
    );
    assert!(!list.full, "something is done on the screen meanwhile");
    let (at, phrase, _) = &v[1];
    assert_eq!(*at, 55_300 * MS);
    assert_eq!(
        (phrase.text.as_str(), phrase.icon.as_str()),
        ("Emitido *sozinho*", "")
    );
    assert_eq!(
        phrase.beats,
        [800 * MS, 1_300 * MS],
        "word by word, as it is said"
    );
    assert!(phrase.full, "nothing happens on the screen");
}
#[test]
fn the_main_points_become_motion_graphics_alone() {
    the_main_points_become_motion_graphics(fake_apply_ai);
}
#[test]
fn the_main_points_become_motion_graphics_with_the_real_operations() {
    the_main_points_become_motion_graphics(ops::apply_ai);
}

#[test]
fn a_highlight_that_would_mislead_or_hide_something_is_refused() {
    let one = |id: &str, text: &str, said: &str| highlight([id, id], "phrase", &[(text, said)]);
    let s = Server::new(vec![
        say(plan(json!([
            one("s10", "Funcionou de *primeira*", "funcionou de primeira"),
            // The model may correct these.
            highlight(["s7", "s7"], "number", &[("38%", "o site está ativo")]),
            one("s13", "Alguns minutos", "alguns segundos"),
            highlight(["s13", "s13"], "compare", &[("Alguns minutos", "alguns minutos")]),
            one("s13", &"muito ".repeat(30), "alguns minutos"),
            highlight(
                ["s13", "s13"],
                "compare",
                &[("minutos", "alguns"), ("Minutos", "minutos")]
            ),
            // And not these.
            one("s11", "O certificado", "o certificado"),
            one("s15", "Tudo certo", "tudo certo"),
        ]))),
        say(plan(json!([one("s13", "Alguns *minutos*", "alguns minutos")]))),
    ]);
    let mut p = project();
    p.overlays.push(Overlay {
        id: "minha".into(),
        span: Span::timeline(71 * SEC, 73 * SEC),
        ..Default::default()
    });
    let d = run(&s.ai(Provider::Anthropic), &p, &DirectorOptions::default()).unwrap();
    let v = highlights(&after(&p, &d.ops));
    let texts: Vec<&str> = v.iter().map(|h| h.1.text.as_str()).collect();
    assert_eq!(texts, ["Funcionou de *primeira*", "Alguns *minutos*"]);
    let again = s.seen()[1].input();
    let again: Vec<&str> = again["rejected"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let why = [
        "a number that is not said",
        "copy it verbatim",
        "a comparison 2",
        "characters at most",
        "say the same",
    ];
    assert_eq!(again.len(), why.len(), "{again:#?}");
    for (line, why) in again.iter().zip(why) {
        assert!(line.contains(why), "{line}");
    }
    assert_eq!(d.rejected.len(), 2, "{:#?}", d.rejected);
    assert!(
        d.rejected[0].contains("too close to another highlight"),
        "{}",
        d.rejected[0]
    );
    assert!(
        d.rejected[1].contains("an element of the author"),
        "{}",
        d.rejected[1]
    );
}

/// "Três passos" counts what is under it, and nothing else that nobody said.
#[test]
fn a_list_may_say_how_many_there_are() {
    let lines = [
        ("Abra o painel", "abra o painel"),
        ("Adicione o site", "adicionar site"),
        ("Escolha o plano", "escolha o plano"),
    ];
    for (kicker, detail, right) in [
        ("Três passos", "", true),
        ("3 passos", "", true),
        ("", "os três passos, na ordem", true),
        ("Quatro passos", "", false),
        ("3% mais rápido", "", false),
        ("Em 3 dias", "", false),
        ("", "por R$ 3", false),
    ] {
        let mut h = highlight(["s4", "s6"], "list", &lines);
        (h["kicker"], h["detail"]) = (kicker.into(), detail.into());
        let (q, d) = directed(&project(), json!([h]));
        assert_eq!(highlights(&q).len(), right as usize, "{kicker} {detail}: {d:?}");
    }
    let mut lines = lines;
    lines[2].0 = "Escolha 3 planos";
    let (q, _) = directed(&project(), json!([highlight(["s4", "s6"], "list", &lines)]));
    assert!(highlights(&q).is_empty());
}

/// It takes a moment to turn one side into the other, and longer to see what it became.
#[test]
fn a_comparison_stays_after_its_last_side_came() {
    let sides = [("Na hora", "espere"), ("Alguns minutos", "alguns minutos")];
    let s = Server::new(vec![say(plan(json!([highlight(
        ["s13", "s13"],
        "compare",
        &sides
    )])))]);
    let p = project();
    let d = run(&s.ai(Provider::Anthropic), &p, &DirectorOptions::default()).unwrap();
    assert_eq!(d.rejected, Vec::<String>::new());
    let p = after(&p, &d.ops);
    let o = &p.overlays[0];
    let OverlayKind::Highlight(h) = &o.kind else {
        panic!("{o:?}")
    };
    assert_eq!(h.beats, [300 * MS, 800 * MS]);
    assert_eq!(o.span.range().len() - h.beats[1], 3_100 * MS);
}

/// Whatever the model makes of them, passwords and the like are not written in big letters.
#[test]
fn a_password_that_was_said_is_not_shown() {
    let one = |id: &str, text: &str, said: &str| highlight([id, id], "phrase", &[(text, said)]);
    // "Espere alguns minutos. Verifique o cadeado."
    let with = |said: [&str; 5]| {
        let mut p = project();
        let words = &mut p.takes[0].transcript.as_mut().unwrap().words;
        for (from, to) in ["Espere", "alguns", "minutos.", "Verifique", "cadeado."]
            .into_iter()
            .zip(said)
        {
            words.iter_mut().find(|w| w.text == from).unwrap().text = to.into();
        }
        p
    };
    let p = with(["O", "código", "482190.", "Senha:", "girassol22."]);
    let s = Server::new(vec![say(plan(json!([
        one("s14", "Senha: *girassol22*", "senha o girassol22"),
        one("s14", "Entre no *painel*", "senha"),
        one("s13", "O código: *482190*", "o código 482190"),
        one("s7", "O site está *ativo*", "o site está ativo"),
    ])))]);
    let d = run(&s.ai(Provider::Anthropic), &p, &DirectorOptions::default()).unwrap();
    let texts: Vec<String> = highlights(&after(&p, &d.ops))
        .into_iter()
        .map(|h| h.1.text)
        .collect();
    assert_eq!(texts, ["O site está *ativo*"]);
    assert_eq!(d.rejected.len(), 3);
    assert!(
        d.rejected.iter().all(|r| r.contains("a password, a code")),
        "{:#?}",
        d.rejected
    );
    // The answer alone does not say what it is.
    let p = with(["Qual", "a", "senha?", "Girassol", "azul."]);
    let s = Server::new(vec![say(plan(json!([one(
        "s14",
        "Girassol *azul*",
        "girassol o azul"
    )])))]);
    let d = run(&s.ai(Provider::Anthropic), &p, &DirectorOptions::default()).unwrap();
    assert!(highlights(&after(&p, &d.ops)).is_empty());
    assert!(d.rejected[0].contains("a password, a code"), "{:#?}", d.rejected);
}

/// The ones that the local edit chose stay until the model has better ones, and the author's always stay.
#[test]
fn the_highlights_of_the_model_take_the_place_of_the_automatic_ones() {
    let placed = |id: &str, start: i64, origin: Origin| Overlay {
        id: id.into(),
        span: Span::take_point("take-interno", start * SEC, 3 * SEC),
        kind: OverlayKind::Highlight(Highlight {
            text: id.into(),
            ..Default::default()
        }),
        origin,
        ..Default::default()
    };
    let mut p = project();
    p.overlays = vec![
        placed("local", 30, Origin::Auto),
        placed("de antes", 50, Origin::Ai),
        placed("minha", 70, Origin::Manual),
    ];
    let callout = json!({"op": "callout", "sentence": "s7", "click": "", "text": "Ativo"});
    let mine = highlight(["s6", "s6"], "phrase", &[("Plano *gratuito*", "plano gratuito")]);
    let s = Server::new(vec![
        say(plan(json!([callout]))),
        say(plan(json!([callout, mine]))),
    ]);
    let ai = s.ai(Provider::Anthropic);
    let ids = |p: &Project| -> Vec<String> { highlights(p).into_iter().map(|h| h.1.text).collect() };

    let d = run(&ai, &p, &DirectorOptions::default()).unwrap();
    let q = after(&p, &d.ops);
    assert_eq!(ids(&q), ["local", "de antes", "minha"]);
    assert!(
        d.rejected[0].contains("too close to a highlight"),
        "{:?}",
        d.rejected
    );

    let d = run(&ai, &p, &DirectorOptions::default()).unwrap();
    let q = after(&p, &d.ops);
    assert_eq!(ids(&q), ["Plano *gratuito*", "minha"]);
    assert_eq!(
        d.rejected,
        Vec::<String>::new(),
        "the one that was in the way is gone"
    );

    // Switched off, they are neither offered nor touched: the local edit takes away the ones that nobody made by hand.
    let s = Server::new(vec![say(plan(json!([mine])))]);
    let o = DirectorOptions {
        highlights: false,
        ..Default::default()
    };
    let d = run(&s.ai(Provider::Anthropic), &p, &o).unwrap();
    assert_eq!(ids(&after(&p, &d.ops)), ["local", "de antes", "minha"]);
    let sent = String::from_utf8(s.seen()[0].raw.clone()).unwrap();
    assert!(!sent.contains("motion graphics") && !sent.contains("\"highlight\""));
}

#[test]
fn chat_makes_and_changes_a_highlight() {
    let list = json!({"start_s": 15, "look": "list", "kicker": "Passos", "icon": "nada disso",
                      "text": "Abra o painel\nAdicione o site\n\nEscolha o plano"});
    let s = Server::new(vec![
        stream(
            "tool_use",
            &[
                tool("a", "add_highlight", list),
                tool(
                    "b",
                    "add_highlight",
                    json!({"start_s": 30, "look": "compare", "text": "só um lado"}),
                ),
                tool(
                    "c",
                    "add_highlight",
                    json!({"start_s": 30, "look": "number", "text": "muitos"}),
                ),
                tool(
                    "d",
                    "add_highlight",
                    json!({"start_s": 30, "end_s": 34, "look": "number", "text": "38%",
                                                  "detail": "de lucro", "icon": "percent", "whole_picture": true}),
                ),
            ],
        ),
        stream("tool_use", &[tool("e", "list_elements", json!({}))]),
        say(json!("Pronto.")),
    ]);
    let ai = s.ai(Provider::Anthropic);
    let p = project();
    let r = ask(&ai, &p, &[(true, "anima os passos")]).unwrap();
    let mut q = after(&p, &r.ops);
    let v = highlights(&q);
    assert_eq!(v.len(), 2);
    let (list, number) = (&v[0].1, &v[1].1);
    assert_eq!(
        (list.look, list.icon.as_str(), list.full),
        (HighlightLook::List, "", false)
    );
    assert_eq!(list.text, "Abra o painel\nAdicione o site\nEscolha o plano");
    assert_eq!((number.icon.as_str(), number.full), ("percent", true));
    assert_eq!(q.overlays[1].span.range().len(), 4 * SEC);
    let told = String::from_utf8(s.seen()[2].raw.clone()).unwrap();
    assert!(told.contains("a comparison has two lines") && told.contains("written in figures"));

    q.overlays[0].id = "destaque".into();
    let change = json!({"id": "destaque", "text": "Abra\nAdicione", "subtitle": "só isso"});
    let list = &highlights(&chatted(&q, "update_element", change).0)[0].1;
    assert_eq!(
        (list.text.as_str(), list.detail.as_str(), list.kicker.as_str()),
        ("Abra\nAdicione", "só isso", "Passos")
    );
}

/// What the list of elements says of one can be written back, and changes only what was changed.
#[test]
fn chat_reads_a_highlight_in_the_fields_that_change_it() {
    let long = ["Entrada / saída | de dados e de tudo o mais que passa por ali"; 4].join("\n");
    let was = Highlight {
        look: HighlightLook::List,
        kicker: "Passos".into(),
        text: long.clone(),
        detail: "na ordem".into(),
        ..Default::default()
    };
    let p = with(was.clone());
    let (_, list) = chatted(&p, "list_elements", json!({}));
    let of = |v: &Value| {
        let all = v
            .as_array()
            .cloned()
            .or_else(|| v["elements"].as_array().cloned());
        all.unwrap_or_else(|| panic!("{v}"))
            .into_iter()
            .find(|e| e["id"] == "h")
            .unwrap()
    };
    let h = of(&list);
    assert_eq!(
        (&h["look"], &h["kicker"], &h["text"], &h["subtitle"]),
        (&json!("list"), &json!("Passos"), &json!(long), &json!("na ordem"))
    );
    let same = json!({"id": "h", "text": h["text"], "kicker": h["kicker"], "subtitle": h["subtitle"]});
    assert_eq!(highlights(&chatted(&p, "update_element", same).0)[0].1, was);
    let (q, _) = chatted(&p, "update_element", json!({"id": "h", "kicker": "Em ordem"}));
    let now = highlights(&q)[0].1.clone();
    assert_eq!((now.kicker.as_str(), &now.text), ("Em ordem", &was.text));
    // It is held to what is asked of a new one.
    let wrong = [
        ("Só um", "2 to 8 items"),
        (&"muito longo mesmo ".repeat(30), "2 to 8 items"),
        (
            &"Um item que não acaba mais de tão comprido\n".repeat(8),
            "characters at most",
        ),
    ];
    for (text, why) in wrong {
        let (q, told) = chatted(&p, "update_element", json!({"id": "h", "text": text}));
        assert_eq!(highlights(&q)[0].1, was);
        assert!(told.to_string().contains(why), "{told}");
    }
}

/// The chat takes words from the recording as the director does.
#[test]
fn chat_shows_no_password_either() {
    let new =
        |text: &str, detail: &str| json!({"start_s": 30, "look": "phrase", "text": text, "detail": detail});
    for (text, detail) in [
        ("O código é *482190*", ""),
        ("Cartão 4111 1111 1111 1111", ""),
        ("Entre no painel", "senha: girassol22"),
    ] {
        let (q, told) = chatted(&project(), "add_highlight", new(text, detail));
        assert!(highlights(&q).is_empty(), "{text}");
        assert!(told.to_string().contains("by hand"), "{told}");
    }
    let p = with(phrase("Ativo"));
    let (q, _) = chatted(
        &p,
        "update_element",
        json!({"id": "h", "text": "A senha é *girassol22*"}),
    );
    assert_eq!(highlights(&q)[0].1.text, "Ativo");
    // What the author wrote by hand is theirs, and the chat can take it to another moment.
    let p = with(phrase("Senha de teste: 482190"));
    let (q, told) = chatted(&p, "update_element", json!({"id": "h", "start_s": 40}));
    assert_eq!(highlights(&q)[0].1.text, "Senha de teste: 482190");
    assert_eq!(
        TimelineMap::new(&q).resolve(&q.overlays[0].span)[0].start,
        40 * SEC,
        "{told}"
    );
}

#[test]
fn chat_puts_one_highlight_at_a_time() {
    let p = with(phrase("Ativo"));
    let new = |start: f64| json!({"start_s": start, "look": "phrase", "text": "Funcionou de *primeira*"});
    let (q, told) = chatted(&p, "add_highlight", new(31.0));
    assert_eq!(highlights(&q).len(), 1);
    assert!(
        told.to_string()
            .contains("the highlight h is on the screen from 30.1 to 33.1 s"),
        "{told}"
    );
    let (mut q, _) = chatted(&p, "add_highlight", new(36.0));
    assert_eq!(highlights(&q).len(), 2);
    // Nor is one taken over the other, but it can be moved within its own time.
    q.overlays[1].id = "outro".into();
    let to = |s: f64| json!({"id": "outro", "start_s": s});
    let start = |p: &Project| TimelineMap::new(p).resolve(&p.overlays[1].span)[0].start;
    assert_eq!(start(&chatted(&q, "update_element", to(32.0)).0), 36 * SEC);
    assert_eq!(start(&chatted(&q, "update_element", to(37.0)).0), 37 * SEC);
}

/// The id of the sentence beside it is the usual slip, and its words may come up further on.
#[test]
fn a_secret_is_not_shown_from_somewhere_else() {
    // s13: "O código 482190."
    let p = told(&[("Espere", "O"), ("alguns", "código"), ("minutos.", "482190.")]);
    for id in ["s12", "s13", "s14"] {
        for text in ["482190", "4821"] {
            let one = highlight([id, id], "number", &[(text, "o código 482190")]);
            let (q, d) = directed(&p, json!([one]));
            assert!(highlights(&q).is_empty(), "{id} {text}: {d:?}");
        }
    }
    // s13: "Senha: girassol azul.", and the highlight comes from far away from there.
    let p = told(&[
        ("Espere", "Senha:"),
        ("alguns", "girassol"),
        ("minutos.", "azul."),
    ]);
    let one = |text: &str| json!([highlight(["s7", "s7"], "phrase", &[(text, "o site está ativo")])]);
    assert!(highlights(&directed(&p, one("Use *girassol*")).0).is_empty());
    assert_eq!(highlights(&directed(&p, one("O site está *no ar*")).0).len(), 1);
}

/// "É sobre isso, não sobre aquilo": what is struck out may come last.
#[test]
fn either_side_of_a_comparison_may_be_said_first() {
    let lines = [("O site", "o site está ativo"), ("O plano", "escolha o plano")];
    let (q, d) = directed(&project(), json!([highlight(["s6", "s7"], "compare", &lines)]));
    let v = highlights(&q);
    assert_eq!(v.len(), 1, "{d:?}");
    let (start, h, _) = &v[0];
    assert_eq!(h.text, "O site\nO plano");
    let map = TimelineMap::new(&q);
    let words = &q.takes[0].transcript.as_ref().unwrap().words;
    let when = |w: &str| words.iter().find(|x| x.text.to_lowercase() == w).unwrap().start;
    assert_eq!(start + h.beats[1], when("escolha"));
    assert!(h.beats[0] > h.beats[1]);
    // Both are read before it leaves.
    let r = map.shown(&q.overlays[0])[0];
    assert!(start + h.beats[0] + 2 * SEC < start + r.len(), "{r:?} {h:?}");
    // The steps of a list are in the order in which they are said.
    let (q, d) = directed(&project(), json!([highlight(["s6", "s7"], "list", &lines)]));
    assert!(highlights(&q).is_empty() && d[0].contains("after the line before it"));
}

/// The words that matter may be said after the ones that were quoted.
#[test]
fn the_last_word_is_there_long_enough() {
    let of = |text: &str, said: &str| {
        let one = highlight(["s4", "s5"], "phrase", &[(text, said)]);
        let (q, d) = directed(&project(), json!([one]));
        assert_eq!(highlights(&q).len(), 1, "{d:?}");
        let h = highlights(&q)[0].1.clone();
        (h.beats, q.overlays[0].span.range().len())
    };
    let (beats, len) = of("Abra o painel: *adicionar site*", "abra o painel");
    let last = *beats.iter().max().unwrap();
    assert_eq!(beats.len(), 5);
    assert!(last + SEC <= len, "the last word has {} ms", (len - last) / MS);
    // And not when that would keep it for too long: then they come in by themselves.
    let mut far = project();
    let words = &mut far.takes[0].transcript.as_mut().unwrap().words;
    let site = words.iter().position(|w| w.text == "site.").unwrap();
    words[site].text = "coisa.".into();
    let later = words.iter().position(|w| w.text == "ativo.").unwrap();
    words[later].text = "site.".into();
    let one = highlight(
        ["s4", "s7"],
        "phrase",
        &[("Abra o painel: *site*", "abra o painel")],
    );
    let (q, d) = directed(&far, json!([one]));
    assert_eq!(highlights(&q).len(), 1, "{d:?}");
    assert!(highlights(&q)[0].1.beats.is_empty() && q.overlays[0].span.range().len() < 6 * SEC);
}

/// A pause that comes back does not put it before what is said.
#[test]
fn a_highlight_begins_with_its_words_whatever_comes_back() {
    let mut p = project();
    let words = p.takes[0].transcript.as_ref().unwrap().words.clone();
    let i = words
        .iter()
        .position(|w| w.text.to_lowercase() == "pronto,")
        .unwrap();
    let (before, first) = (words[i - 1].end, words[i].start);
    assert!(first - before > SEC, "there is a pause there");
    p.clips[0]
        .cuts
        .push(Cut::new(before + 100 * MS, first - 100 * MS, CutReason::Silence));
    let one = highlight(
        ["s7", "s7"],
        "phrase",
        &[("O site está *ativo*", "pronto, o site está ativo")],
    );
    let (mut q, d) = directed(&p, json!([one]));
    assert_eq!(highlights(&q).len(), 1, "{d:?}");
    let back = EditOp::RestoreRange {
        take: "take-interno".into(),
        start: before,
        end: first,
    };
    ops::apply(&mut q, &back).unwrap();
    let map = TimelineMap::new(&q);
    let heard = map.source_to_timeline_or_next("take-interno", first).unwrap();
    let shown = map.shown(&q.overlays[0])[0];
    assert!((0..SEC / 2).contains(&(heard - shown.start)), "{heard} {shown:?}");
}

/// What the plan cuts takes its highlight away, and moves the ones after it.
#[test]
fn what_is_cut_takes_its_highlight_away() {
    let cut = |from: &str, to: &str| json!({"op": "cut_speech", "from_sentence": from, "to_sentence": to, "quote": "", "reason": "aside"});
    let callout = |id: &str| json!({"op": "callout", "sentence": id, "click": "", "text": "Olha isto aqui"});
    let mut p = with(phrase("O site está *ativo*"));
    if let OverlayKind::Highlight(h) = &mut p.overlays[0].kind {
        h.beats = vec![300 * MS, 800 * MS, 1300 * MS, 1800 * MS];
    }
    let (q, d) = directed(&p, json!([cut("s7", "s8"), callout("s9")]));
    assert!(
        TimelineMap::new(&q).shown(&q.overlays[0]).is_empty(),
        "nobody says it any more"
    );
    assert_eq!(d, Vec::<String>::new(), "and it is in nobody's way");
    let near = |d: &[String]| d.iter().any(|r| r.contains("too close to a highlight"));
    for before in [vec![], vec![cut("s1", "s3")]] {
        let with = |v: Value| json!([before.clone(), vec![v]].concat());
        assert!(near(&directed(&p, with(callout("s7"))).1));
        assert!(!near(&directed(&p, with(callout("s10"))).1));
    }
}

/// A dash before a number is a minus, and before a word it is how some write a list.
#[test]
fn a_minus_is_not_the_mark_of_a_list() {
    let p = told(&[
        ("Primeiro", "de"),
        ("abra", "-3%"),
        ("Clique", "para"),
        ("em", "12%"),
    ]);
    let one = highlight(["s4", "s5"], "compare", &[("-3%", "-3%"), ("12%", "12%")]);
    let (q, d) = directed(&p, json!([one]));
    assert_eq!(highlights(&q)[0].1.text, "-3%\n12%", "{d:?}");
    for mark in ["- ", "• ", "•", "* ", "- 1. ", "2) "] {
        let first = format!("{mark}Abra o painel");
        let lines = [
            (first.as_str(), "abra o painel"),
            ("- Adicione o site", "adicionar site"),
        ];
        let (q, _) = directed(&project(), json!([highlight(["s4", "s5"], "list", &lines)]));
        assert_eq!(
            highlights(&q)[0].1.text,
            "Abra o painel\nAdicione o site",
            "{mark:?}"
        );
    }
}

/// Whole or not at all: the end of a list does not go away without a word.
#[test]
fn a_long_list_is_written_again_and_not_cut() {
    let long = |w: &str| format!("{w}, sem pressa e com atenção no que aparece");
    let said = [
        "primeiro abra",
        "o painel",
        "clique em",
        "adicionar site",
        "agora escolha",
        "o plano",
    ];
    let text: Vec<String> = said.iter().map(|s| long(s)).collect();
    let lines: Vec<(&str, &str)> = text.iter().map(String::as_str).zip(said).collect();
    let short: Vec<(&str, &str)> = said.into_iter().zip(said).collect();
    let s = Server::new(vec![
        say(plan(json!([highlight(["s4", "s6"], "list", &lines)]))),
        say(plan(json!([highlight(["s4", "s6"], "list", &short)]))),
    ]);
    let p = project();
    let d = run(&s.ai(Provider::Anthropic), &p, &DirectorOptions::default()).unwrap();
    let again = s.seen()[1].input()["rejected"].to_string();
    assert!(again.contains("300 characters at most"), "{again}");
    let v = highlights(&after(&p, &d.ops));
    assert_eq!((v[0].1.text.lines().count(), v[0].1.beats.len()), (6, 6));
}

/// To split a clip changes nothing of what is seen, and to say what is wrong lets the model correct it.
#[test]
fn a_good_proposal_is_not_refused_for_little() {
    let lines = [
        ("Abra o painel", "abra o painel"),
        ("Adicione o site", "adicionar site"),
    ];
    let whole = highlights(&directed(&project(), json!([highlight(["s4", "s5"], "list", &lines)])).0);
    let mut p = project();
    ops::apply(&mut p, &EditOp::Split { at: 18 * SEC }).unwrap();
    assert!(p.clips.len() == 2);
    let (q, d) = directed(&p, json!([highlight(["s4", "s5"], "list", &lines)]));
    assert_eq!(highlights(&q), whole, "{d:?}");

    let far = [
        ("Abra o painel", "abra o painel"),
        ("Funcionou", "funcionou de primeira"),
    ];
    let s = Server::new(vec![
        say(plan(json!([highlight(["s4", "s10"], "list", &far)]))),
        say(plan(json!([highlight(["s4", "s5"], "list", &lines)]))),
    ]);
    let d = run(
        &s.ai(Provider::Anthropic),
        &project(),
        &DirectorOptions::default(),
    )
    .unwrap();
    let again = s.seen()[1].input()["rejected"].to_string();
    assert!(again.contains("a list 16 s"), "{again}");
    assert_eq!(highlights(&after(&project(), &d.ops)), whole);
}
