use super::*;
use crate::model::{Aspect, Card, Clip, Cut, CutReason, Origin, SpeedSpan, Transcript, Translation};
use crate::time::secs;

fn say(text: &str, t0: f64) -> Vec<Word> {
    text.split(' ')
        .enumerate()
        .map(|(i, x)| Word::new(x, secs(t0 + i as f64 * 0.35), secs(t0 + i as f64 * 0.35 + 0.3)))
        .collect()
}
fn project(words: Vec<Word>, dur: f64) -> Project {
    let take = Take {
        id: "t".into(),
        duration: secs(dur),
        transcript: Some(Transcript {
            lang: "pt".into(),
            words,
        }),
        ..Default::default()
    };
    Project::from_take("t", take)
}
fn go(p: &Project) -> Vec<Cue> {
    cues(p, &TimelineMap::new(p))
}
fn joined(c: &[Cue]) -> String {
    c.iter()
        .map(|c| c.text())
        .collect::<Vec<_>>()
        .join(" ")
        .replace('\n', " ")
}

const TEXT: &str =
    "Hoje eu vou mostrar como exportar um vídeo direto da linha do tempo, e depois a gente coloca \
                    legendas nele. Leva só um minuto.";

#[test]
fn every_shape_gets_all_the_words_in_readable_pieces() {
    for (aspect, chars, words) in [
        (Aspect::Wide, 42, 16),
        (Aspect::Square, 32, 12),
        (Aspect::Portrait, 32, 12),
        (Aspect::Vertical, 18, 5),
    ] {
        let mut p = project(say(TEXT, 0.0), 12.0);
        p.canvas.aspect = aspect;
        let c = go(&p);
        assert_eq!(joined(&c), TEXT);
        for c in &c {
            assert!(
                c.words.len() <= words && c.lines.len() <= 2 && c.lines[0] == 0,
                "{c:?}"
            );
            assert!(
                c.text().lines().all(|l| l.chars().count() <= chars),
                "{:?}",
                c.text()
            );
            assert!(c
                .words
                .iter()
                .all(|w| w.start >= c.start && w.end <= c.end && w.start <= w.end));
        }
        assert!(c.windows(2).all(|x| x[0].end <= x[1].start));
        assert!(
            c.iter().any(|c| c.text().ends_with("nele.")),
            "the end of the sentence closes a cue"
        );
        // no line leaves an article or a preposition hanging before its noun when the shape gives room
        if aspect == Aspect::Wide {
            for l in c
                .iter()
                .flat_map(|c| c.text().lines().map(str::to_string).collect::<Vec<_>>())
            {
                assert!(!clings(l.rsplit(' ').next().unwrap()), "{l}");
            }
        }
    }
}
#[test]
fn the_number_of_lines_and_the_size_of_the_type_are_respected() {
    let mut p = project(say(TEXT, 0.0), 12.0);
    p.captions.max_lines = 1;
    assert!(go(&p)
        .iter()
        .all(|c| c.lines == [0] && c.text().chars().count() <= 42));
    p.captions.max_lines = 3;
    p.captions.size = 0.12;
    let c = go(&p);
    assert_eq!(joined(&c), TEXT);
    assert!(c.iter().any(|c| c.lines.len() == 3));
    // 1.78 * 0.85 / (0.12 * 0.55)
    assert!(c
        .iter()
        .all(|c| c.lines.len() <= 3 && c.text().lines().all(|l| l.chars().count() <= 22)));
    p.captions.max_lines = 0;
    assert!(go(&p).iter().all(|c| c.lines.len() == 1));
}
#[test]
fn pop_shows_one_to_three_words_without_a_blank_between() {
    let mut p = project(say(TEXT, 0.0), 12.0);
    p.canvas.aspect = Aspect::Vertical;
    p.captions.template = CaptionTemplate::Pop;
    let c = go(&p);
    assert_eq!(joined(&c), TEXT);
    assert!(c.iter().all(|c| (1..=3).contains(&c.words.len())));
    assert!(c.windows(2).all(|x| x[0].end == x[1].start));
}
#[test]
fn a_cut_word_leaves_and_a_cut_alone_does_not_break() {
    let mut p = project(say("a gente hum abre o arquivo", 0.0), 3.0);
    p.clips[0].cuts = vec![Cut::new(secs(0.66), secs(1.04), CutReason::Filler)];
    let c = go(&p);
    assert_eq!((c.len(), c[0].text().as_str()), (1, "a gente abre o arquivo"));
    assert!(
        c[0].words[2].start < secs(0.7),
        "times are on the timeline's clock"
    );
}
#[test]
fn what_is_left_of_a_sentence_starts_with_a_capital() {
    // One word every 0.4 s or so: the first attempt goes, whatever the times are.
    let text = |said: &str, cut: std::ops::Range<usize>| {
        let words = say(said, 0.0);
        let mut p = project(words.clone(), 9.0);
        let (from, to) = (words[cut.start].start, words[cut.end - 1].end);
        p.clips[0].cuts = vec![Cut::new(from, to, CutReason::Retake)];
        joined(&go(&p))
    };
    assert_eq!(text("Oi! Eu vou, eu vou mostrar", 1..3), "Oi! Eu vou mostrar");
    // In the middle of a sentence nothing changes, nor does a name written its own way.
    assert_eq!(text("Hoje eu vou, eu vou mostrar", 1..3), "Hoje eu vou mostrar");
    assert_eq!(text("Oi! Bom, iPhone novo", 1..2), "Oi! iPhone novo");
}
#[test]
fn a_pause_breaks_only_if_the_viewer_hears_it() {
    let mut words = say("primeira parte da", 0.0);
    words.extend(say("mesma frase", 4.0));
    let mut p = project(words, 6.0);
    assert_eq!(go(&p).len(), 2);
    p.clips[0].cuts = vec![Cut::new(secs(1.1), secs(3.9), CutReason::Silence)];
    assert_eq!(go(&p).len(), 1);
}
#[test]
fn a_cue_stays_to_be_read_but_not_over_the_next_card() {
    let mut p = project(say("Pronto.", 1.0), 1.4);
    p.clips.push(Clip::card(Card::default(), 3 * SEC));
    assert_eq!(go(&p)[0].end, secs(1.4));
    p.clips[0].range.end = secs(1.4);
    p.takes[0].duration = secs(9.0);
    p.clips[0].range.end = secs(9.0);
    let c = &go(&p)[0];
    assert!(c.end - c.start >= SEC && c.end - c.start < 2 * SEC);
}
#[test]
fn a_split_word_and_a_duplicate() {
    let mut p = project(say("abre o arquivo agora mesmo", 0.0), 2.0);
    // split in the middle of "arquivo": shown once
    p.clips = vec![
        Clip::take("t", 0, secs(0.8)),
        Clip::take("t", secs(0.8), secs(2.0)),
    ];
    assert_eq!(joined(&go(&p)), "abre o arquivo agora mesmo");
    p.clips.push(Clip::take("t", 0, secs(2.0)));
    let c = go(&p);
    assert_eq!(
        joined(&c),
        "abre o arquivo agora mesmo abre o arquivo agora mesmo"
    );
    assert!(c.iter().all(|c| c.end <= secs(2.0) || c.start >= secs(2.0)));
}
#[test]
fn words_too_fast_to_be_heard_are_not_shown() {
    let mut p = project(say("isto passa correndo", 0.0), 4.0);
    p.clips[0].speeds = vec![SpeedSpan {
        range: TimeRange::new(0, secs(4.0)),
        speed: 4.0,
        origin: Origin::Manual,
    }];
    assert!(go(&p).is_empty());
    p.clips[0].speeds[0].speed = 1.5;
    assert_eq!(joined(&go(&p)), "isto passa correndo");
}

fn translated(lang: &str, texts: &[&str]) -> Project {
    let mut p = project(say(TEXT, 0.0), 12.0);
    let cues = transcript_cues(&p.takes[0]);
    assert_eq!(cues.len(), texts.len(), "{cues:?}");
    p.takes[0].translations = vec![Translation {
        lang: lang.into(),
        cues: cues
            .into_iter()
            .zip(texts)
            .map(|(c, t)| TextCue {
                text: t.to_string(),
                ..c
            })
            .collect(),
    }];
    p
}
#[test]
fn the_text_to_translate_is_the_transcript_in_take_time() {
    let mut p = project(say(TEXT, 2.0), 14.0);
    let whole = transcript_cues(&p.takes[0]);
    assert_eq!(whole[0].start, secs(2.0));
    assert!(whole.windows(2).all(|c| c[0].end <= c[1].start) && whole.iter().all(|c| c.start < c.end));
    let text: Vec<&str> = whole.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(text.join(" "), TEXT);
    p.clips[0].cuts = vec![Cut::new(0, secs(5.0), CutReason::Manual)];
    assert_eq!(transcript_cues(&p.takes[0]), whole, "cuts do not change it");
    p.takes[0].transcript = None;
    assert!(transcript_cues(&p.takes[0]).is_empty());
}
#[test]
fn a_translation_follows_the_cuts() {
    let en = [
        "Today I will show you how to export a video straight from the timeline,",
        "and then we add captions to it.",
        "It takes one minute.",
    ];
    let mut p = translated("en", &en);
    p.captions.lang = Some("en-US".into());
    let c = go(&p);
    assert_eq!(joined(&c), en.join(" "));
    assert!(c[0]
        .words
        .windows(2)
        .all(|w| w[0].end <= w[1].start || w[0].end == w[1].start));
    // the first sentence is cut: its translation goes, and the rest moves back
    let first = p.takes[0].translations[0].cues[0].end;
    p.clips[0].cuts = vec![Cut::new(0, first, CutReason::Manual)];
    let c = go(&p);
    assert_eq!(joined(&c), en[1..].join(" "));
    assert!(c[0].start < 100 * MS);
    // small screens split the same translation further
    p.canvas.aspect = Aspect::Vertical;
    let c = go(&p);
    assert_eq!(joined(&c), en[1..].join(" "));
    assert!(c.iter().all(|c| c.words.len() <= 5));
    // what was said, and a language nobody translated to
    for lang in [None, Some("pt"), Some("pt-BR"), Some("fr"), Some(" ")] {
        p.captions.lang = lang.map(str::to_string);
        assert!(joined(&go(&p)).ends_with("Leva só um minuto."), "{lang:?}");
    }
}
#[test]
fn languages_without_spaces_wrap() {
    let ja = [
        "今日はタイムラインから直接ビデオを書き出す方法を紹介します。",
        "そして字幕を付けます。",
        "一分で終わります。",
    ];
    let mut p = translated("ja", &ja);
    p.captions.lang = Some("ja".into());
    let c = go(&p);
    assert_eq!(joined(&c).replace(' ', ""), ja.concat());
    assert!(c.iter().any(|c| c.lines.len() == 2), "{c:?}");
    assert!(c.iter().all(|c| !c.text().contains(' ')));
}

fn cue(start: Us, end: Us, words: &[&str], lines: &[usize]) -> Cue {
    Cue {
        start,
        end,
        words: words
            .iter()
            .map(|w| CueWord {
                text: w.to_string(),
                start,
                end,
            })
            .collect(),
        lines: lines.to_vec(),
    }
}
#[test]
fn subtitle_files_survive_any_text() {
    let c = [
        cue(0, 1_499_600, &["a", "<b>&", "c"], &[0, 2]),
        cue(2 * SEC, 3 * SEC, &["\n\n", " "], &[0]),
        cue(
            3_725 * SEC + 7 * MS,
            3_726 * SEC,
            &["x\n\n1\n00:00", "-->", "y"],
            &[0],
        ),
    ];
    assert_eq!(
        to_srt(&c),
        "1\n00:00:00,000 --> 00:00:01,500\na <b>&\nc\n\n2\n01:02:05,007 --> 01:02:06,000\nx\n1\n00:00 → y\n\n"
    );
    assert_eq!(
        to_vtt(&c),
        "WEBVTT\n\n00:00:00.000 --> 00:00:01.500\na &lt;b&gt;&amp;\nc\n\n01:02:05.007 --> 01:02:06.000\nx\n1\n00:00 --&gt; y\n\n"
    );
    assert_eq!(to_srt(&[]), "");
}
#[test]
fn hostile_words_and_translations() {
    let mut p = project(
        vec![
            Word::new("ok", i64::MIN, i64::MAX),
            Word::new("inverso", secs(3.0), secs(1.0)),
            Word::new(&"x".repeat(5000), secs(1.0), secs(1.0)),
            Word::new("\u{202E}\u{0}", secs(1.0), secs(2.0)),
            Word::new("dois\n\nnomes", secs(1.0), secs(1.5)),
        ],
        10.0,
    );
    p.takes[0].translations = vec![Translation {
        lang: "en".into(),
        cues: vec![
            TextCue {
                start: i64::MIN,
                end: i64::MAX,
                text: "far".into(),
            },
            TextCue {
                start: secs(2.0),
                end: secs(1.0),
                text: "word ".repeat(4000),
            },
            TextCue::default(),
        ],
    }];
    for lang in [None, Some("en".to_string())] {
        p.captions.lang = lang;
        for size in [0.0, f32::NAN, 1e9, 0.04] {
            p.captions.size = size;
            let c = go(&p);
            assert!(c.windows(2).all(|c| c[0].end <= c[1].start) && c.iter().all(|c| c.start < c.end));
            assert!(!to_srt(&c).contains("\n\n\n") && !to_vtt(&c).contains('\u{202E}'));
        }
    }
    transcript_cues(&p.takes[0]);
}
