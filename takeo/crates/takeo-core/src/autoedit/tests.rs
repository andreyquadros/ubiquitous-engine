use super::*;
use crate::captions;
use crate::geom::{Rect, Vec2};
use crate::ink::{BoardSpan, BoardStyle, InkPoint, InkStroke};
use crate::ops::EditOp;
use crate::telemetry::{Button, Click, CursorSample, KeyPress, Scroll};
use crate::time::{secs, subtract_ranges};

fn w(text: &str, a: f64, b: f64) -> Word {
    Word::new(text, secs(a), secs(b))
}
/// 0.3 s per word, 0.05 s apart.
fn say(text: &str, t0: f64) -> Vec<Word> {
    text.split(' ')
        .enumerate()
        .map(|(i, x)| w(x, t0 + i as f64 * 0.35, t0 + i as f64 * 0.35 + 0.3))
        .collect()
}
fn talk(t: &[(&str, f64)]) -> Vec<Word> {
    t.iter().flat_map(|(s, at)| say(s, *at)).collect()
}
fn project(lang: &str, words: Vec<Word>, dur: f64) -> Project {
    let take = Take {
        id: "t".into(),
        duration: secs(dur),
        camera: Some(MediaRef::new("camera.mp4")),
        transcript: (!lang.is_empty()).then(|| Transcript {
            lang: lang.into(),
            words,
        }),
        ..Default::default()
    };
    Project::from_take("Exportar um vídeo", take)
}
fn click(t: f64, x: f32, y: f32) -> Click {
    Click {
        t: secs(t),
        x,
        y,
        button: Button::Left,
        up: secs(t) + 80 * MS,
    }
}
/// A pointer that jumps between clicks a moment before each, recorded only when it moves.
fn hand(clicks: Vec<Click>) -> Telemetry {
    let mut cursor = vec![CursorSample { t: 0, x: 0.5, y: 0.5 }];
    for c in &clicks {
        let from = cursor[cursor.len() - 1];
        for k in 0..=10 {
            let q = k as f32 / 10.0;
            cursor.push(CursorSample {
                t: c.t - 300 * MS + k * 20 * MS,
                x: from.x + (c.x - from.x) * q,
                y: from.y + (c.y - from.y) * q,
            });
        }
    }
    Telemetry {
        cursor,
        clicks,
        ..Default::default()
    }
}
fn with(telemetry: Option<Telemetry>, levels: Option<LevelTrack>) -> HashMap<String, TakeAnalysis> {
    let analysis = TakeAnalysis {
        telemetry,
        levels,
        ..Default::default()
    };
    HashMap::from([("t".to_string(), analysis)])
}
fn only_cuts() -> AutoEditOptions {
    AutoEditOptions {
        zooms: false,
        opening_card: false,
        camera_layouts: false,
        ..Default::default()
    }
}
fn only_zooms() -> AutoEditOptions {
    AutoEditOptions {
        opening_card: false,
        camera_layouts: false,
        cut_silences: false,
        idle_speed: 1.0,
        ..Default::default()
    }
}
fn cuts(p: &Project) -> Vec<(f64, f64, CutReason)> {
    let c = p.clips.iter().find(|c| c.take_id().is_some()).unwrap();
    c.cuts
        .iter()
        .map(|c| (c.range.start as f64 / 1e6, c.range.end as f64 / 1e6, c.reason))
        .collect()
}
fn left(p: &Project) -> String {
    let mut p = p.clone();
    p.captions.max_lines = 1;
    let c = captions::cues(&p, &TimelineMap::new(&p));
    c.iter().map(|c| c.text()).collect::<Vec<_>>().join(" ")
}
fn cut(lang: &str, words: Vec<Word>, dur: f64) -> Project {
    let mut p = project(lang, words, dur);
    auto_edit(&mut p, &HashMap::new(), &only_cuts());
    p
}

// ------------------------------------------------------------------------------------------- cuts

#[test]
fn a_pause_is_shortened_not_erased() {
    let words = talk(&[("Abrimos o arquivo agora.", 0.2), ("Depois a gente salva.", 5.0)]);
    let mut p = project("pt", words, 7.0);
    let r = auto_edit(&mut p, &HashMap::new(), &only_cuts());
    let c = cuts(&p);
    assert_eq!((c.len(), r.silences_cut), (1, 1), "{c:?}");
    // 0.42 s of the 3.45 s stay, more of them after the sentence than before the next one
    let (after, before) = (c[0].0 - 1.55, 5.0 - c[0].1);
    assert!(
        (after + before - 0.42).abs() < 1e-6 && after > before,
        "{after} {before}"
    );
    assert_eq!(r.original, secs(7.0));
    assert_eq!(r.edited, TimelineMap::new(&p).duration);
}
#[test]
fn clicks_and_work_are_not_silence() {
    let words = talk(&[("Clique aqui agora.", 0.0), ("Pronto pessoal terminou.", 16.0)]);
    let mut p = project("pt", words, 17.2);
    let mut t = hand(vec![click(4.0, 0.5, 0.5)]);
    t.typing = (0..40).map(|i| secs(7.0) + i * 150 * MS).collect();
    let r = auto_edit(&mut p, &with(Some(t), None), &only_cuts());
    let gone = |t: f64| cuts(&p).iter().any(|c| t > c.0 && t < c.1);
    assert!(!gone(3.7) && !gone(4.0) && !gone(4.8), "{:?}", cuts(&p));
    assert!((7..13).all(|t| !gone(t as f64)), "{:?}", cuts(&p));
    assert!(gone(2.5) && gone(14.5), "{:?}", cuts(&p));
    assert_eq!(r.sped_up, 1);
    let s = p.clips[0].speeds[0];
    assert!(s.speed == 4.0 && s.origin == Origin::Auto && s.range.contains(secs(10.0)));
}
#[test]
fn a_drag_is_never_cut() {
    let words = talk(&[("Vou arrastar isto.", 0.0), ("Ficou muito melhor.", 9.0)]);
    let mut p = project("pt", words, 10.2);
    let mut c = click(3.0, 0.2, 0.2);
    c.up = secs(5.5);
    auto_edit(&mut p, &with(Some(hand(vec![c])), None), &only_cuts());
    assert!(
        cuts(&p).iter().all(|c| c.1 <= 2.6 || c.0 >= 6.4),
        "{:?}",
        cuts(&p)
    );
    assert!(!cuts(&p).is_empty());
}
#[test]
fn hesitations_go_and_words_that_look_like_them_stay() {
    let p = cut("en", talk(&[("Here uhhm, we um open uh the file.", 0.2)]), 3.2);
    assert_eq!(left(&p), "Here we open the file.");
    // "um" is an article in Portuguese and "é" a verb
    let text = "Este é um botão e hum ele abre um menu.";
    let p = cut("pt-BR", talk(&[(text, 0.2)]), 4.2);
    assert_eq!(left(&p), "Este é um botão e ele abre um menu.");
    // a filler word goes only when pauses isolate it
    let mut words = talk(&[("O menu,", 0.2)]);
    words.extend([
        w("tipo,", 1.2, 1.5),
        w("abre", 1.8, 2.1),
        w("tipo", 2.15, 2.4),
        w("isso.", 2.45, 2.8),
    ]);
    assert_eq!(left(&cut("pt", words, 3.0)), "O menu, abre tipo isso.");
    let p = cut("pt", vec![w("Hum?", 0.5, 0.9), w("Sim.", 1.0, 1.4)], 1.6);
    assert_eq!(left(&p), "Hum? Sim.");
    // and after a colon it is what was going to be told
    let secret = |colon: &str| {
        let mut words = talk(&[(colon, 0.2)]);
        words.extend([
            w("bueno,", 1.6, 2.0),
            w("bonito", 2.6, 3.0),
            w("y", 3.05, 3.15),
            w("barato.", 3.2, 3.7),
        ]);
        left(&cut("es", words, 4.0))
    };
    assert_eq!(secret("El secreto es:"), "El secreto es: bueno, bonito y barato.");
    assert_eq!(secret("Es rápido,"), "Es rápido, bonito y barato.");
}
#[test]
fn restarts_go_and_rhetoric_stays() {
    let go = |lang: &str, t: &[(&str, f64)]| {
        let words = talk(t);
        let end = words[words.len() - 1].end as f64 / 1e6 + 0.2;
        let mut p = project(lang, words, end);
        let r = auto_edit(&mut p, &HashMap::new(), &only_cuts());
        (left(&p), r.retakes_cut)
    };
    assert_eq!(
        go("pt", &[("eu quero eu quero mostrar isso", 0.1)]),
        ("eu quero mostrar isso".into(), 1)
    );
    assert_eq!(
        go("pt", &[("Aqui eu digito, aqui eu digito o nome.", 0.1)]),
        ("Aqui eu digito o nome.".into(), 1)
    );
    // three attempts of a whole sentence
    let s = "Hoje vamos exportar um vídeo.";
    assert_eq!(go("pt", &[(s, 0.1), (s, 2.1), (s, 4.1)]).0, s);
    // stopped in the middle of a word
    assert_eq!(
        go(
            "pt",
            &[
                ("vamos exportar o ví", 0.1),
                ("vamos exportar o vídeo agora", 2.5)
            ]
        )
        .0,
        "vamos exportar o vídeo agora"
    );
    for keep in [
        "Isso é muito muito bom",
        "Quero aprender mais. Quero aprender tudo.",
        "Clique no botão azul. Clique no botão verde.",
        "um dois três 10 10 quatro",
        "Vamos lá, vamos lá, gente",
        "Eu te amo, eu te amo, viu",
        "Eu te amo. Eu te amo muito.",
        // what was denied is not a first attempt
        "Não é um plano ruim, é um plano ruim pra você",
    ] {
        assert_eq!(go("pt", &[(keep, 0.1)]), (keep.into(), 0));
    }
    let keep = "It's not a bad plan here, a bad plan here is another thing";
    assert_eq!(go("en", &[(keep, 0.1)]), (keep.into(), 0));
}
#[test]
fn a_filler_said_during_a_click_stays() {
    let words = talk(&[("Clique hum aqui agora.", 0.2)]);
    let mut p = project("pt", words, 5.0);
    auto_edit(
        &mut p,
        &with(Some(hand(vec![click(0.7, 0.5, 0.5)])), None),
        &only_cuts(),
    );
    assert!(
        cuts(&p).iter().all(|c| c.2 != CutReason::Filler),
        "{:?}",
        cuts(&p)
    );
}
#[test]
fn options_turn_each_thing_off() {
    let words = talk(&[
        ("eu quero eu quero hum mostrar isso.", 0.1),
        ("Agora vamos continuar.", 9.0),
    ]);
    let mut p = project("pt", words, 10.5);
    let mut o = only_cuts();
    (o.remove_fillers, o.remove_retakes) = (false, false);
    let r = auto_edit(&mut p, &HashMap::new(), &o);
    assert_eq!((r.fillers_cut, r.retakes_cut, r.silences_cut), (0, 0, 1));
    (o.remove_fillers, o.remove_retakes, o.cut_silences) = (true, true, false);
    let r = auto_edit(&mut p, &HashMap::new(), &o);
    assert_eq!(
        (r.fillers_cut, r.retakes_cut, r.silences_cut, r.sped_up),
        (1, 1, 0, 1)
    );
    (o.remove_fillers, o.remove_retakes, o.idle_speed) = (false, false, 1.0);
    let r = auto_edit(&mut p, &HashMap::new(), &o);
    assert_eq!(r.edited, r.original);
    assert!(p.clips[0].cuts.is_empty() && p.clips[0].speeds.is_empty());
}

// ------------------------------------------------------------------------------- incomplete material

#[test]
fn without_speech_nothing_is_cut() {
    // no analysis at all
    let mut p = project("", vec![], 60.0);
    let r = auto_edit(&mut p, &HashMap::new(), &only_cuts());
    assert_eq!(r.edited, secs(60.0));
    // a silent demo: only the waiting goes faster
    let mut p = project("", vec![], 60.0);
    let t = hand(vec![click(5.0, 0.5, 0.5), click(30.0, 0.2, 0.5)]);
    let r = auto_edit(&mut p, &with(Some(t.clone()), None), &only_cuts());
    assert!(p.clips[0].cuts.is_empty());
    assert_eq!(r.sped_up, 3, "{:?}", p.clips[0].speeds);
    assert!(p.clips[0]
        .speeds
        .iter()
        .all(|s| !s.range.contains(secs(5.0)) && !s.range.contains(secs(30.0))));
    // telemetry without permission is empty, and that does not mean that nothing happened
    let mut p = project("", vec![], 60.0);
    let r = auto_edit(&mut p, &with(Some(Telemetry::default()), None), &only_cuts());
    assert_eq!(r.sped_up, 0);
    // transcribed, and nobody spoke: noise in the microphone is not speech
    let noise: Vec<f32> = (0..16000 * 60)
        .map(|i| {
            if (i / 16000) % 4 == 0 {
                (i as f32 * 0.3).sin() * 0.3
            } else {
                0.001
            }
        })
        .collect();
    let levels = Some(levels_from_pcm(&noise, 16000));
    let mut p = project("pt", vec![], 60.0);
    auto_edit(&mut p, &with(None, levels), &only_cuts());
    assert!(p.clips[0].cuts.is_empty());
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn noise(&mut self) -> f32 {
        (self.next() % 20_001) as f32 / 10_000.0 - 1.0
    }
}
/// A buzz with the syllable rhythm of a voice.
fn voice(rate: u32, dur: f64, said: &[(f64, f64)], noise: f32) -> Vec<f32> {
    let mut rng = Rng(9);
    (0..(dur * rate as f64) as usize)
        .map(|i| {
            let t = i as f64 / rate as f64;
            let v = if said.iter().any(|s| t >= s.0 && t < s.1) {
                let syllable = 0.35 + 0.65 * (t * 4.0 * std::f64::consts::PI).sin().abs();
                let buzz: f64 = (1..6)
                    .map(|h| (t * 140.0 * h as f64 * std::f64::consts::TAU).sin() / h as f64)
                    .sum();
                (buzz * syllable * 0.15) as f32
            } else {
                0.0
            };
            let hum = (t * 60.0 * std::f64::consts::TAU).sin() as f32 * noise;
            v + hum + rng.noise() * noise
        })
        .collect()
}
#[test]
fn levels_alone_find_the_pauses() {
    let said = [(1.0, 3.0), (3.4, 5.0), (9.0, 12.0), (12.8, 15.0)];
    for (rate, noise) in [(16000, 0.0005), (22050, 0.004), (48000, 0.012)] {
        let l = levels_from_pcm(&voice(rate, 18.0, &said, noise), rate);
        assert_eq!(l.db.len(), 1800);
        let mut p = project("", vec![], 18.0);
        let r = auto_edit(&mut p, &with(None, Some(l)), &only_cuts());
        for c in &p.clips[0].cuts {
            for s in said {
                let hit = c.range.intersect(&TimeRange::new(secs(s.0), secs(s.1)));
                assert!(
                    hit.map_or(0, |h| h.len()) <= 30 * MS,
                    "{rate} {noise}: {:?} eats {s:?}",
                    c.range
                );
            }
        }
        assert!(
            r.silences_cut >= 3 && r.edited < secs(12.5),
            "{rate} {noise}: {r:?}"
        );
        assert!(r.edited > secs(9.0));
    }
}
#[test]
fn the_offset_of_the_microphone_is_applied() {
    let l = levels_from_pcm(&voice(16000, 10.0, &[(1.0, 3.0), (6.0, 9.0)], 0.001), 16000);
    let mut p = project("", vec![], 12.0);
    p.takes[0].mic = Some(MediaRef {
        offset: secs(1.5),
        ..MediaRef::new("mic.wav")
    });
    auto_edit(&mut p, &with(None, Some(l)), &only_cuts());
    let middle = cuts(&p).into_iter().find(|c| c.0 > 3.0).unwrap();
    assert!(
        middle.0 > 4.5 && middle.0 < 4.8 && middle.1 > 7.2 && middle.1 < 7.5,
        "{middle:?}"
    );
}
#[test]
fn keyboard_noise_is_not_a_voice() {
    // every key is a loud tap; with no words nothing says that this is not speech, except the telemetry
    let taps: Vec<Us> = (0..12)
        .flat_map(|b| (0..15).map(move |k| secs(b as f64 * 5.0 + 1.0) + k * 130 * MS))
        .collect();
    let mut rng = Rng(3);
    let mut pcm: Vec<f32> = (0..16000 * 60).map(|_| rng.noise() * 0.0005).collect();
    for t in &taps {
        let at = (*t * 16 / 1000) as usize;
        for x in &mut pcm[at..at + 1200] {
            *x += rng.noise() * 0.3;
        }
    }
    let t = Telemetry {
        typing: taps,
        ..hand(vec![])
    };
    let levels = levels_from_pcm(&pcm, 16000);
    let mut p = project("", vec![], 60.0);
    auto_edit(&mut p, &with(Some(t), Some(levels)), &only_cuts());
    assert!(p.clips[0].cuts.is_empty(), "{:?}", cuts(&p));
}
#[test]
fn an_unusable_microphone_is_reported() {
    let mut rng = Rng(5);
    let pcm: Vec<f32> = (0..16000 * 20).map(|_| rng.noise() * 0.1).collect();
    let mut p = project("", vec![], 20.0);
    let r = auto_edit(
        &mut p,
        &with(None, Some(levels_from_pcm(&pcm, 16000))),
        &only_cuts(),
    );
    assert_eq!((r.edited, r.warnings.len()), (secs(20.0), 1));
}
#[test]
fn strange_audio_gives_finite_levels() {
    for (pcm, rate) in [
        (vec![], 16000),
        (vec![0.0; 16000], 16000),
        (vec![f32::NAN; 500], 48000),
        (vec![f32::INFINITY, f32::MIN, f32::MAX], 44100),
        (vec![0.5; 100], 0),
        (vec![0.5; 100], 7),
        (vec![0.1; 1], u32::MAX),
    ] {
        let l = levels_from_pcm(&pcm, rate);
        assert!(l.hop == LevelTrack::HOP && l.db.iter().all(|d| d.is_finite() && *d >= -90.0));
        let mut p = project("", vec![], 1.0);
        auto_edit(&mut p, &with(None, Some(l)), &AutoEditOptions::default());
    }
}

/// A camera, a microphone or the sound of the computer that began in the middle of the recording.
mod turned_on_late {
    use super::*;

    fn from(t: f64, path: &str) -> Option<MediaRef> {
        Some(MediaRef {
            offset: secs(t),
            ..MediaRef::new(path)
        })
    }
    fn spans(v: &[TimeRange]) -> Vec<(f64, f64)> {
        v.iter()
            .map(|r| (r.start as f64 / 1e6, r.end as f64 / 1e6))
            .collect()
    }
    fn hurried(p: &Project) -> Vec<(f64, f64)> {
        spans(&p.clips[0].speeds.iter().map(|s| s.range).collect::<Vec<_>>())
    }

    /// A minute of somebody who works for 40 seconds and only then turns the microphone on.
    fn demo(mic: bool, said: &[(&str, f64)], f: impl Fn(&mut Project, &mut TakeAnalysis)) -> Project {
        let mut p = project(if mic { "pt" } else { "" }, talk(said), 60.0);
        let clicks = [2.0, 12.0, 30.0, 39.5].map(|t| click(t, 0.5, 0.5));
        let mut a = with(Some(hand(clicks.to_vec())), None);
        let analysis = a.get_mut("t").unwrap();
        if mic {
            p.takes[0].mic = from(40.0, "mic.wav");
            let voice = said.iter().map(|(s, at)| {
                let end = say(s, *at).last().unwrap().end as f64 / 1e6;
                (at - 40.0, end - 40.0)
            });
            let pcm = super::voice(16000, 20.0, &voice.collect::<Vec<_>>(), 0.001);
            analysis.levels = Some(levels_from_pcm(&pcm, 16000));
        }
        f(&mut p, analysis);
        auto_edit(&mut p, &a, &only_cuts());
        p
    }

    #[test]
    fn before_the_microphone_nobody_speaks_and_nobody_is_silent() {
        let said = [
            ("Agora sim, já dá para ouvir.", 43.0),
            ("Esta aqui é a tela de vendas.", 46.5),
            ("Vamos continuar daqui então.", 55.0),
        ];
        let p = demo(true, &said, |_, _| {});
        // What was said is cut as always, from the moment there is something to listen to.
        let gone = cuts(&p);
        assert_eq!(gone.len(), 4, "{gone:?}");
        assert!(
            gone[0].0 > 40.4 && gone[0].1 > 42.7 && gone[0].1 < 43.0,
            "{gone:?}"
        );
        // Until then what goes faster is what does in a recording without microphone.
        let without = demo(false, &[], |_, _| {});
        assert_eq!(hurried(&p), hurried(&without)[..3]);
        // The same without knowing the words, and when nobody says a word.
        let deaf = demo(true, &said, |p, _| p.takes[0].transcript = None);
        assert_eq!(hurried(&deaf), hurried(&p));
        assert_eq!(cuts(&deaf).len(), 4);
        for (a, b) in cuts(&deaf).iter().zip(&gone) {
            assert!(
                a.0 > 40.0 && (a.0 - b.0).abs() < 0.3 && (a.1 - b.1).abs() < 0.3,
                "{a:?} {b:?}"
            );
        }
        let nobody = demo(true, &[], |_, _| {});
        assert_eq!((cuts(&nobody), hurried(&nobody)), (vec![], hurried(&without)));

        // What the computer was playing meanwhile is not hurried.
        let film = |p: &mut Project, a: &mut TakeAnalysis| {
            p.takes[0].system = Some(MediaRef::new("system.wav"));
            a.system = Some(playing(60.0, &[(14.0, 24.0)]));
        };
        let p = demo(true, &said, film);
        assert_eq!(hurried(&p), hurried(&demo(false, &[], film))[..3]);
        assert!(hurried(&p).iter().all(|r| r.1 < 14.0 || r.0 > 24.0));
    }

    #[test]
    fn whoever_is_already_talking_is_not_interrupted() {
        // The first word is half a second later, or was cut in two by the start.
        for first in [40.0, 40.5] {
            let p = demo(true, &[("Este é o painel de vendas.", first)], |p, _| {
                p.takes[0].duration = secs(42.5);
                p.clips[0].range.end = secs(42.5);
            });
            assert_eq!(cuts(&p), [], "{first}");
        }
    }

    #[test]
    fn a_share_of_what_was_heard_is_what_counts() {
        // Of the 20 seconds with a microphone 90% would go: likelier an error than a pause.
        let p = demo(true, &[("Pronto.", 50.0)], |_, _| {});
        assert_eq!(cuts(&p), []);
    }

    #[test]
    fn before_its_sound_the_computer_is_one_that_is_not_recorded() {
        let edited = |system: bool| {
            let words = talk(&[
                ("Vamos ver um vídeo.", 1.0),
                ("Ele mostra tudo de perto.", 4.0),
                ("É bem curto mesmo.", 7.0),
                ("Prestem muita atenção nele.", 10.0),
                ("Muito bom não é.", 30.0),
            ]);
            let mut p = project("pt", words, 34.0);
            let mut a = with(Some(hand(vec![click(3.0, 0.5, 0.5)])), None);
            if system {
                p.takes[0].system = from(18.0, "system.wav");
                a.get_mut("t").unwrap().system = Some(playing(16.0, &[(0.0, 6.0)]));
            }
            auto_edit(&mut p, &a, &only_cuts());
            cuts(&p)
        };
        // What it plays from 18 to 24 seconds stays; nothing else is different.
        let mut expected = edited(false);
        let long = expected
            .iter_mut()
            .max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)));
        let long = long.unwrap();
        assert!(long.0 < 14.0 && long.1 > 29.0, "{long:?}");
        let end = std::mem::replace(&mut long.1, 17.8);
        let at = expected.partition_point(|c| c.0 < 18.0);
        expected.insert(at, (24.2, end, CutReason::Silence));
        assert_eq!(edited(true), expected);
    }

    #[test]
    fn a_microphone_that_heard_nobody_is_told_once() {
        const MUTED: &str = "O microfone não captou nenhum som: ele podia estar mudo.";
        const NOISE: &str = "O microfone só captou ruído, nenhuma voz: talvez não fosse o microfone certo.";
        let heard = |db: f32, voice: Option<f32>| {
            let voice = voice.map_or(vec![], |v| vec![v; 6000]);
            LevelTrack {
                hop: LevelTrack::HOP,
                db: vec![db; 6000],
                voice,
            }
        };
        let told = |levels: LevelTrack, f: &dyn Fn(&mut Take)| {
            let mut p = project("", vec![], 60.0);
            p.takes[0].mic = Some(MediaRef::new("mic.wav"));
            f(&mut p.takes[0]);
            let a = with(None, Some(levels));
            let first = auto_edit(&mut p, &a, &AutoEditOptions::default()).warnings;
            assert_eq!(auto_edit(&mut p, &a, &AutoEditOptions::default()).warnings, first);
            first
        };
        let transcribed = |words: Vec<Word>| {
            move |t: &mut Take| {
                t.transcript = Some(Transcript {
                    lang: "pt".into(),
                    words: words.clone(),
                })
            }
        };
        assert_eq!(told(heard(-120.0, Some(0.0)), &|_| {}), [MUTED]);
        assert_eq!(told(heard(-90.0, None), &transcribed(vec![])), [MUTED]);
        // Devices click when they open.
        let mut opened = heard(-120.0, Some(0.0));
        opened.db[..20].fill(-15.0);
        assert_eq!(told(opened, &|_| {}), [MUTED]);
        assert_eq!(told(heard(-45.0, Some(0.1)), &|_| {}), [NOISE]);
        // The room of somebody who said nothing, very quiet.
        assert_eq!(told(heard(-74.0, Some(0.1)), &|_| {}), [NOISE]);
        // A fan is a voice to the detector, but one that is never louder nor quieter.
        assert_eq!(told(heard(-45.0, Some(0.9)), &|_| {}), [NOISE]);
        assert_eq!(told(heard(-45.0, None), &transcribed(vec![])), [NOISE]);
        // Nobody listened to it for a voice: the edit only says that it cannot tell.
        let unclear = told(heard(-45.0, None), &|_| {});
        assert!(unclear.len() == 1 && unclear != [NOISE], "{unclear:?}");

        let mut talking = heard(-30.0, Some(0.9));
        for i in (0..6000).filter(|i| i % 100 > 60) {
            (talking.db[i], talking.voice[i]) = (-55.0, 0.1);
        }
        assert_eq!(told(talking.clone(), &|_| {}), [""; 0]);
        // A chair that creaks once is not somebody.
        let mut creak = talking.clone();
        creak.voice[25..].fill(0.1);
        assert_eq!(told(creak, &|_| {}), [NOISE]);
        let words = transcribed(say("bom dia pessoal", 1.0));
        assert!(!told(heard(-45.0, Some(0.1)), &words).contains(&NOISE.to_string()));
        // Made without a microphone, or with one that had no time to hear anything.
        assert_eq!(told(heard(-120.0, Some(0.0)), &|t| t.mic = None), [""; 0]);
        let last_second = |t: &mut Take| t.mic = from(59.0, "mic.wav");
        assert_eq!(told(heard(-120.0, Some(0.0)), &last_second), [""; 0]);
        let last_minute = |t: &mut Take| t.mic = from(30.0, "mic.wav");
        assert_eq!(told(heard(-120.0, Some(0.0)), &last_minute), [MUTED]);

        // Among several recordings, which one.
        let mut p = project("", vec![], 60.0);
        let mut a = with(None, Some(talking));
        for (id, db) in [("u", -120.0), ("v", -45.0)] {
            let take = Take {
                id: id.into(),
                name: format!("Gravação {id}"),
                mic: Some(MediaRef::new("mic.wav")),
                ..p.takes[0].clone()
            };
            p.clips.push(Clip::take(id, 0, take.duration));
            p.takes.push(take);
            let levels = Some(heard(db, Some(0.1)));
            a.insert(id.into(), with(None, levels).remove("t").unwrap());
        }
        let muted = "O microfone não captou nenhum som em “Gravação u”: ele podia estar mudo.";
        let noise =
            "O microfone só captou ruído em “Gravação v”, nenhuma voz: talvez não fosse o microfone certo.";
        let r = auto_edit(&mut p, &a, &AutoEditOptions::default());
        assert_eq!(r.warnings, [muted, noise]);
        let r = edit_added(&mut p, "v", &a, &AutoEditOptions::default());
        assert_eq!(r.warnings, [noise]);
    }

    #[test]
    fn whoever_says_little_is_not_noise() {
        // Three sentences in four minutes, in a room where the detector hears a voice now and then.
        let said = [(20.0, 23.0), (110.0, 113.0), (200.0, 203.0)];
        let mut levels = LevelTrack {
            hop: LevelTrack::HOP,
            db: (0..24000).map(|i| -60.0 + (i % 5) as f32 * 0.5).collect(),
            voice: (0..24000)
                .map(|i| if i % 1700 < 40 { 0.6 } else { 0.1 })
                .collect(),
        };
        for s in said {
            let r = (s.0 * 100.0) as usize..(s.1 * 100.0) as usize;
            levels.db[r.clone()].fill(-25.0);
            levels.voice[r].fill(0.9);
        }
        let mut p = project("", vec![], 240.0);
        p.takes[0].mic = Some(MediaRef::new("mic.wav"));
        let r = auto_edit(&mut p, &with(None, Some(levels)), &only_cuts());
        assert!(
            !r.warnings.iter().any(|w| w.contains("ruído")),
            "{:?}",
            r.warnings
        );
        // What goes faster has no sound.
        for (a, b) in hurried(&p).into_iter().chain(cuts(&p).iter().map(|c| (c.0, c.1))) {
            assert!(said.iter().all(|s| b <= s.0 || a >= s.1), "{a} {b}");
        }
        assert!(!hurried(&p).is_empty());
    }

    /// Somebody who talks for 40 seconds and does something at these moments, with a camera from a moment on.
    fn lecture(camera: Option<f64>, clicks: Vec<Click>) -> Project {
        lecture_of(
            &|t| t.camera = camera.and_then(|at| from(at, "camera.mp4")),
            clicks,
        )
    }
    fn lecture_of(f: &dyn Fn(&mut Take), clicks: Vec<Click>) -> Project {
        let words = (0..16).flat_map(|i| say("e assim seguimos falando.", i as f64 * 2.5));
        let mut p = project("pt", words.collect(), 40.0);
        p.takes[0].screen = MediaRef::new("screen.mp4");
        f(&mut p.takes[0]);
        // The same sentence every time would be a restart.
        let o = AutoEditOptions {
            remove_retakes: false,
            talk_full: false,
            ..Default::default()
        };
        let a = with(Some(hand(clicks)), None);
        auto_edit(&mut p, &a, &o);
        let once = p.clone();
        auto_edit(&mut p, &a, &o);
        assert_eq!(p, once, "ids included");
        p
    }
    fn moments(p: &Project, full: bool) -> Vec<(f64, f64)> {
        let of = |s: &&CameraSpan| (s.layout == CameraLayout::Full) == full;
        let v = p.camera_spans.iter().filter(of).map(|s| s.span.range());
        spans(&v.collect::<Vec<_>>())
    }

    #[test]
    fn the_camera_has_no_moment_before_its_first_picture() {
        let clicks = || vec![click(18.0, 0.4, 0.4), click(20.0, 0.4, 0.4)];
        let of = |at: f64| moments(&lecture(Some(at), clicks()), true);
        let usual = of(0.0);
        let [hello, bye] = usual[..] else {
            panic!("{usual:?}")
        };
        assert!(hello.0 == 0.0 && hello.1 > 10.0 && bye.0 > 20.0 && bye.1 == 40.0);
        // A fraction of a second is what every camera takes.
        assert_eq!(of(0.3), usual);
        assert_eq!(of(4.0), [(4.0, hello.1), bye]);
        assert_eq!(of(hello.1 - 1.0), [bye]);
        assert_eq!(of(30.0), [(30.0, 40.0)]);
        assert_eq!(of(39.0), []);
        assert_eq!(of(100.0), []);

        // A picture that is not there takes no room from the zooms, before nor after the clicks.
        let zooms = |p: &Project| {
            let v = p.zooms.iter().map(|z| z.span.range()).collect::<Vec<_>>();
            spans(&v)
        };
        let early = || vec![click(12.0, 0.4, 0.4), click(26.0, 0.7, 0.4)];
        let never = lecture(None, early());
        assert_eq!(zooms(&never).len(), 2);
        assert_eq!(zooms(&lecture(Some(100.0), early())), zooms(&never));
        // One that begins with the greeting half said does not hold them back either.
        assert_eq!(
            zooms(&lecture(Some(4.0), early())),
            zooms(&lecture(Some(0.0), early()))
        );
    }

    #[test]
    fn a_camera_without_its_cable_has_no_moment() {
        let clicks = vec![click(18.0, 0.4, 0.4), click(20.0, 0.4, 0.4)];
        let of = |gaps: &[(f64, f64)]| {
            let unplugged = |t: &mut Take| {
                t.camera = from(0.0, "camera.mp4");
                let gaps = gaps.iter().map(|g| TimeRange::new(secs(g.0), secs(g.1)));
                t.camera_gaps = gaps.collect();
            };
            moments(&lecture_of(&unplugged, clicks.clone()), true)
        };
        let usual = of(&[]);
        let [hello, bye] = usual[..] else {
            panic!("{usual:?}")
        };
        assert_eq!(of(&[(hello.1, bye.0)]), usual);
        // Until the end, and for a while.
        assert_eq!(of(&[(bye.0 - 1.0, 40.0)]), [hello]);
        assert_eq!(of(&[(4.0, 7.0)]), [(0.0, 4.0), (7.0, hello.1), bye]);
        // What is left before it would only be a flash.
        assert_eq!(of(&[(1.0, 4.0)]), [(4.0, hello.1), bye]);
    }

    #[test]
    fn whoever_is_not_heard_yet_is_not_known_to_be_talking() {
        // Two minutes with one click, and a microphone that was turned on after half a minute.
        let sentence = "e assim seguimos falando mais deste mesmo assunto.";
        let words = (0..30).flat_map(|i| say(sentence, 30.0 + i as f64 * 3.0));
        let mut p = project("pt", words.collect(), 120.0);
        p.takes[0].mic = from(30.0, "mic.wav");
        let o = AutoEditOptions {
            remove_retakes: false,
            ..Default::default()
        };
        auto_edit(&mut p, &with(Some(hand(vec![click(110.0, 0.5, 0.5)])), None), &o);
        let v = moments(&p, true);
        assert!(!v.is_empty() && v.iter().all(|m| m.0 >= 30.0), "{v:?}");
    }

    #[test]
    fn a_camera_that_is_not_there_does_not_step_aside() {
        let clicks = [10.0, 38.0].map(|t| click(t, 0.93, 0.9));
        let of = |at: f64| moments(&lecture(Some(at), clicks.to_vec()), false);
        let [first, last] = of(0.0)[..] else {
            panic!("{:?}", of(0.0))
        };
        assert!(first.0 < 10.0 && first.1 > 10.0 && last.0 < 37.0 && last.1 > 38.0);
        assert_eq!(of(18.0), [last]);
        // It comes in already out of the way.
        assert_eq!(of(37.0), [(37.0, last.1)]);
        assert_eq!(of(100.0), []);
    }

    #[test]
    fn whatever_the_moments_nothing_is_made_up_before_them() {
        let mut rng = Rng(41);
        let (mut cut, mut filmed) = (0, 0);
        for round in 0..400 {
            let at = |r: &mut Rng| r.below(60) as f64 + r.below(100) as f64 / 100.0;
            let mut words = vec![];
            let mic = [0.0, 0.4, at(&mut rng), 90.0][rng.below(4) as usize];
            let mut t = mic + rng.below(30) as f64 / 10.0;
            while t < 55.0 {
                words.extend(say(["bem", "agora vamos ver isto."][rng.below(2) as usize], t));
                t += 2.0 + rng.below(90) as f64 / 10.0;
            }
            let mut p = project("pt", words, 60.0);
            let camera = [0.0, 0.4, at(&mut rng), 90.0][rng.below(4) as usize];
            p.takes[0].mic = from(mic, "mic.wav");
            p.takes[0].camera = from(camera, "camera.mp4");
            p.takes[0].system = from(at(&mut rng), "system.wav");
            if rng.below(2) == 0 {
                p.clips = vec![
                    Clip::take("t", secs(30.0), secs(60.0)),
                    Clip::take("t", 0, secs(30.0)),
                ];
            }
            let mut times: Vec<f64> = (0..rng.below(6)).map(|_| at(&mut rng)).collect();
            times.sort_by(f64::total_cmp);
            let clicks = times
                .iter()
                .map(|t| click(*t, rng.below(100) as f32 / 100.0, 0.9));
            let mut a = with(Some(hand(clicks.collect())), None);
            a.get_mut("t").unwrap().system = Some(playing(20.0, &[(0.0, 5.0)]));
            let told = auto_edit(&mut p, &a, &AutoEditOptions::default()).warnings;
            let once = p.clone();
            auto_edit(&mut p, &a, &AutoEditOptions::default());
            assert_eq!(p, once, "round {round}");
            assert_eq!(crate::ops::validate(&p), [""; 0], "round {round}");
            // Of a clip in which nothing was heard yet, nothing would go.
            assert!(mic < 60.0 || told.is_empty(), "round {round}: {told:?}");

            let late = |m: &Option<MediaRef>| m.as_ref().unwrap().late();
            for c in p.clips.iter().flat_map(|c| &c.cuts) {
                assert!(c.range.start >= late(&p.takes[0].mic), "round {round}: {c:?}");
                cut += 1;
            }
            for s in &p.camera_spans {
                assert!(s.span.start >= late(&p.takes[0].camera), "round {round}: {s:?}");
                filmed += 1;
            }
        }
        assert!(cut > 300 && filmed > 25, "{cut} {filmed}");
    }
}
#[test]
fn it_refuses_to_throw_almost_everything_away() {
    let words = talk(&[("Vou deixar rodando aqui.", 0.2)]);
    let mut p = project("pt", words, 120.0);
    let r = auto_edit(&mut p, &HashMap::new(), &only_cuts());
    assert!(p.clips[0].cuts.is_empty() && r.warnings.len() == 1);
    // but the wait is still made shorter
    assert_eq!(r.sped_up, 1);
    assert!(r.edited < secs(35.0) && r.edited > secs(25.0), "{}", r.edited);
}

// ------------------------------------------------------------------------------- respect for the person

fn rich() -> (Project, HashMap<String, TakeAnalysis>) {
    let words = talk(&[
        ("Olá pessoal hoje vou mostrar como exportar.", 0.3),
        ("Vamos hum clicar aqui.", 6.0),
        ("E agora salvar salvar o arquivo.", 14.0),
        ("Depois escolha a pasta.", 26.0),
        ("Muito obrigado e até a próxima aula pessoal.", 34.0),
    ]);
    let mut t = hand(vec![
        click(8.0, 0.2, 0.3),
        click(9.0, 0.25, 0.35),
        click(17.0, 0.8, 0.7),
        click(28.0, 0.3, 0.8),
    ]);
    t.typing = (0..30).map(|i| secs(18.0) + i * 180 * MS).collect();
    (project("pt", words, 38.0), with(Some(t), None))
}
fn everything() -> AutoEditOptions {
    AutoEditOptions {
        closing_card: true,
        music: true,
        ..Default::default()
    }
}
#[test]
fn running_twice_changes_nothing() {
    let (mut p, a) = rich();
    let first = auto_edit(&mut p, &a, &everything());
    assert!(first.zooms >= 1 && first.silences_cut >= 3 && first.fillers_cut == 1 && first.retakes_cut == 1);
    assert!(
        p.camera_spans.len() == 2 && p.music.len() == 1 && p.clips.len() == 3,
        "{first:?}"
    );
    let once = p.clone();
    assert_eq!(auto_edit(&mut p, &a, &everything()), first);
    assert_eq!(p, once, "ids included");
    // turned off, everything automatic disappears
    let off = AutoEditOptions {
        cut_silences: false,
        remove_fillers: false,
        remove_retakes: false,
        idle_speed: 1.0,
        zooms: false,
        opening_card: false,
        camera_layouts: false,
        ..Default::default()
    };
    auto_edit(&mut p, &a, &off);
    let (fresh, _) = rich();
    assert_eq!((&p.zooms, &p.camera_spans, &p.music), (&vec![], &vec![], &vec![]));
    assert_eq!(p.clips.len(), 1);
    assert!(p.clips[0].cuts.is_empty() && p.clips[0].speeds.is_empty() && p.clips[0].transition.is_none());
    assert_eq!(p.clips[0].range, fresh.clips[0].range);
    // Those of the AI too, and never what somebody made.
    p.zooms = [Origin::Ai, Origin::Manual]
        .map(|origin| Zoom {
            span: Span::take("t", secs(7.0), secs(10.0)),
            origin,
            ..Default::default()
        })
        .to_vec();
    auto_edit(&mut p, &a, &off);
    assert_eq!(
        p.zooms.iter().map(|z| z.origin).collect::<Vec<_>>(),
        [Origin::Manual]
    );
}
#[test]
fn what_the_person_decided_stays() {
    let (mut p, a) = rich();
    auto_edit(&mut p, &a, &everything());
    let i = 1;
    let restored = p.clips[i].cuts[1].clone();
    p.clips[i].cuts[1].dismissed = true;
    let mine = Cut::new(secs(30.0), secs(31.0), CutReason::Manual);
    p.clips[i].cuts.push(mine.clone());
    p.clips[i].speeds.push(SpeedSpan {
        range: TimeRange::new(secs(18.0), secs(23.0)),
        speed: 1.0,
        origin: Origin::Manual,
    });
    let zoom = Zoom {
        span: Span::take("t", secs(7.0), secs(10.0)),
        ..Default::default()
    };
    p.zooms.push(zoom.clone());
    let song = MusicTrack {
        path: "minha.mp3".into(),
        ..Default::default()
    };
    p.music.push(song.clone());
    auto_edit(&mut p, &a, &everything());

    let c = &p.clips[i];
    assert!(c.cuts.contains(&mine) && c.cuts.iter().any(|c| c.id == restored.id && c.dismissed));
    let active = |c: &&Cut| !c.dismissed && c.range.overlaps(&restored.range);
    assert!(c.cuts.iter().find(active).is_none(), "cut again");
    let on = |s: &&SpeedSpan| s.range.overlaps(&TimeRange::new(secs(18.0), secs(23.0)));
    assert_eq!(c.speeds.iter().filter(on).count(), 1);
    assert_eq!(p.music, [song]);
    assert!(p.zooms.contains(&zoom));
    let map = TimelineMap::new(&p);
    let theirs = map.resolve(&zoom.span)[0];
    for z in p.zooms.iter().filter(|z| z.origin == Origin::Auto) {
        let r = map.resolve(&z.span)[0];
        assert!(
            r.end + SEC <= theirs.start || theirs.end + SEC <= r.start,
            "{r:?} {theirs:?}"
        );
    }
}
#[test]
fn cards_say_only_what_was_written() {
    let o = AutoEditOptions {
        closing_card: true,
        ..Default::default()
    };
    let card = |p: &Project, i: usize| match &p.clips[i].source {
        ClipSource::Card { card } => card.clone(),
        ClipSource::Take { .. } => panic!("{i} is not a card"),
    };
    let (mut p, a) = rich();
    auto_edit(&mut p, &a, &o);
    assert_eq!(card(&p, 0).title, "Exportar um vídeo");
    assert_eq!(p.clips[1].transition, Some(CARD_TRANSITION));
    // the AI director names the video afterwards: the untouched card follows
    p.meta.title = "Exportar em 1 minuto".into();
    p.brand.name = "Canal do Zé".into();
    p.clips[1].transition = None;
    auto_edit(&mut p, &a, &o);
    assert_eq!(p.clips.len(), 3);
    assert_eq!(
        (card(&p, 0).title.as_str(), card(&p, 0).kicker.as_str()),
        ("Exportar em 1 minuto", "Canal do Zé")
    );
    assert_eq!(
        (card(&p, 2).title.as_str(), card(&p, 2).subtitle.as_str()),
        ("Canal do Zé", "Exportar em 1 minuto")
    );
    assert_eq!(p.clips[1].transition, None, "removed by the person");
    // edited by hand: never replaced, never doubled, even with the option off
    let ClipSource::Card { card: c } = &mut p.clips[0].source else {
        panic!()
    };
    c.title = "Do meu jeito".into();
    p.meta.title = "Outro".into();
    for on in [true, false] {
        auto_edit(
            &mut p,
            &a,
            &AutoEditOptions {
                opening_card: on,
                ..o.clone()
            },
        );
        assert_eq!((card(&p, 0).title.as_str(), p.clips.len()), ("Do meu jeito", 3));
    }
    // nobody named it: no card rather than an invented title
    let (mut p, a) = rich();
    p.name = Project::default().name;
    auto_edit(&mut p, &a, &o);
    assert_eq!(p.clips.len(), 1);
}
#[test]
fn the_opening_of_the_ai_stays_until_it_is_switched_off() {
    use crate::ops::{apply, apply_ai};
    let on = AutoEditOptions::default();
    let off = AutoEditOptions {
        opening_card: false,
        ..Default::default()
    };
    let write = |p: &Project, title: &str| EditOp::UpdateCard {
        id: p.clips[0].id.clone(),
        card: Card {
            title: title.into(),
            ..Default::default()
        },
    };
    let title = |p: &Project| match &p.clips[0].source {
        ClipSource::Card { card } => card.title.clone(),
        ClipSource::Take { .. } => String::new(),
    };
    let (mut p, a) = rich();
    auto_edit(&mut p, &a, &on);
    let op = write(&p, "Da IA");
    apply_ai(&mut p, &op).unwrap();
    // the AI may have no connection now: what it wrote is better than the name of the project
    auto_edit(&mut p, &a, &on);
    assert_eq!((title(&p).as_str(), opening_is_free(&p)), ("Da IA", true));
    let mut without = p.clone();
    auto_edit(&mut without, &a, &off);
    assert_eq!((title(&without).as_str(), without.clips.len()), ("", 1));
    assert_eq!(without.clips[0].transition, None);
    // one that it put in a video without opening
    let card = Card {
        title: "Outra".into(),
        ..Default::default()
    };
    let op = EditOp::InsertCard {
        index: 0,
        card,
        duration: 3 * SEC,
    };
    apply_ai(&mut without, &op).unwrap();
    assert!(opening_is_free(&without));
    auto_edit(&mut without, &a, &off);
    assert_eq!(without.clips.len(), 1);
    // changed by the person it is theirs
    let op = write(&p, "Minha");
    apply(&mut p, &op).unwrap();
    for o in [&on, &off] {
        auto_edit(&mut p, &a, o);
        assert_eq!((title(&p).as_str(), opening_is_free(&p)), ("Minha", false));
    }
}

// --------------------------------------------------------------------------------------------- camera

#[test]
fn the_camera_opens_and_closes_the_video() {
    opens_and_closes(&AutoEditOptions::default());
    opens_and_closes(&AutoEditOptions {
        talk_full: false,
        ..Default::default()
    });
}
fn opens_and_closes(o: &AutoEditOptions) {
    let (mut p, a) = rich();
    auto_edit(&mut p, &a, o);
    let map = TimelineMap::new(&p);
    let [hello, bye] = &p.camera_spans[..] else {
        panic!("{:?}", p.camera_spans)
    };
    assert!(hello.layout == CameraLayout::Full && bye.layout == CameraLayout::Full);
    let (h, b) = (map.resolve(&hello.span)[0], map.resolve(&bye.span)[0]);
    assert_eq!(h.start, map.clip_range(1).unwrap().start);
    assert!(
        hello.span.end <= secs(8.0) - 400 * MS,
        "back before the first action"
    );
    assert!(bye.span.start >= secs(29.0) && b.end == map.duration);
    for z in &p.zooms {
        let z = map.resolve(&z.span)[0];
        assert!(
            z.start >= h.end + 800 * MS && z.end <= b.start,
            "zoom under a full screen camera"
        );
    }
    // no camera, no telemetry, or a hand that works from the start: nothing to do
    let spans = |edit: &dyn Fn(&mut Project, &mut HashMap<String, TakeAnalysis>)| {
        let (mut p, mut a) = rich();
        edit(&mut p, &mut a);
        let r = auto_edit(&mut p, &a, o);
        let auto = p.camera_spans.iter().filter(|s| s.origin == Origin::Auto).count();
        assert_eq!(r.camera, auto);
        p.camera_spans.len()
    };
    assert_eq!(spans(&|p, _| p.takes[0].camera = None), 0);
    assert_eq!(spans(&|_, a| a.clear()), 0);
    assert_eq!(
        spans(&|_, a| {
            let t = a.get_mut("t").unwrap().telemetry.as_mut().unwrap();
            t.typing = (0..380).map(|i| i * 100 * MS).collect();
        }),
        0
    );
    // a layout chosen by the person at the start is not covered
    let taken = |p: &mut Project, _: &mut _| {
        p.camera_spans.push(CameraSpan {
            id: "mine".into(),
            span: Span::take("t", 0, secs(3.0)),
            layout: CameraLayout::Hidden,
            origin: Origin::Manual,
        })
    };
    assert_eq!(spans(&taken), 2);
}

// ---------------------------------------------------------------------------------------------- zooms

fn zooms(clicks: Vec<Click>, dur: f64) -> Vec<Zoom> {
    let mut p = project("", vec![], dur);
    auto_edit(&mut p, &with(Some(hand(clicks)), None), &only_zooms());
    p.zooms
}
fn at(z: &Zoom) -> Vec2 {
    match z.focus {
        ZoomFocus::Fixed { at } => at,
        ZoomFocus::FollowCursor => panic!("follows the cursor: {z:?}"),
    }
}
#[test]
fn a_zoom_arrives_before_the_click_and_can_be_read() {
    let z = &zooms(vec![click(10.0, 0.3, 0.4)], 30.0)[..];
    let [z] = z else { panic!("{z:?}") };
    assert!((z.scale - 1.8).abs() < 1e-4 && at(z).dist(Vec2::new(0.3, 0.4)) < 0.01);
    assert!(z.span.start + z.ease_in <= secs(10.0) - 300 * MS);
    assert!(z.span.end - z.ease_out >= secs(10.0) + SEC);
    assert_eq!(z.origin, Origin::Auto);
    let z = zooms(vec![click(10.0, 0.98, 0.02)], 30.0);
    assert!(at(&z[0]).dist(Vec2::new(0.98, 0.02)) < 0.01);
}
#[test]
fn the_scale_comes_from_how_spread_the_action_is() {
    let near = zooms(vec![click(10.0, 0.5, 0.5), click(11.0, 0.55, 0.52)], 30.0);
    let wide = zooms(vec![click(10.0, 0.3, 0.5), click(11.0, 0.75, 0.55)], 30.0);
    assert_eq!((near.len(), wide.len()), (1, 1));
    assert!((near[0].scale - 1.8).abs() < 1e-4);
    assert!(wide[0].scale < 1.5 && wide[0].scale >= 1.25, "{}", wide[0].scale);
    let half = 0.5 / wide[0].scale;
    if let ZoomFocus::Fixed { at } = wide[0].focus {
        assert!(at.x - half < 0.3 && at.x + half > 0.75);
    }
    // all over the screen without a rest
    let corners = [(0.05, 0.05), (0.95, 0.9), (0.1, 0.9), (0.9, 0.1)];
    let all = (0..16)
        .map(|i| click(8.0 + i as f64 * 1.2, corners[i % 4].0, corners[i % 4].1))
        .collect();
    assert_eq!(zooms(all, 40.0), []);
}
#[test]
fn it_leaves_before_the_action_moves_elsewhere() {
    let z = zooms(
        vec![
            click(10.0, 0.1, 0.1),
            click(13.2, 0.9, 0.9),
            click(24.0, 0.9, 0.9),
        ],
        40.0,
    );
    assert!(z.iter().all(|z| {
        let covers = |t: f64| z.span.range().contains(secs(t));
        !(covers(10.0) && covers(13.2))
    }));
    assert!(z[0].span.end <= secs(13.2), "{:?}", z[0].span);
    for w in z.windows(2) {
        assert!(w[1].span.start - w[0].span.end >= 1500 * MS);
    }
}
#[test]
fn close_zooms_become_one() {
    // 4 s apart in the same place: out and in again would be a yo-yo
    let z = zooms(
        (0..5).map(|i| click(8.0 + i as f64 * 4.0, 0.4, 0.4)).collect(),
        40.0,
    );
    assert_eq!(z.len(), 1);
    assert!(z[0].span.range().contains(secs(8.0)) && z[0].span.range().contains(secs(24.0)));
}
#[test]
fn the_ends_of_the_video_are_wide_and_the_stop_click_is_ignored() {
    let z = zooms(vec![click(3.5, 0.5, 0.5), click(29.6, 0.9, 0.05)], 30.0);
    assert!(z
        .iter()
        .all(|z| z.span.start >= secs(2.5) && z.span.end <= secs(29.0)));
    assert!(z.iter().all(|z| z.span.end < secs(20.0)), "{z:?}");
}
#[test]
fn typing_is_framed_where_the_person_clicked() {
    let mut p = project("", vec![], 40.0);
    let mut t = hand(vec![click(10.0, 0.25, 0.3)]);
    // the pointer gets out of the way
    t.cursor.push(CursorSample {
        t: secs(10.5),
        x: 0.9,
        y: 0.9,
    });
    t.typing = (0..40).map(|i| secs(11.0) + i * 200 * MS).collect();
    t.marks = vec![secs(30.0)];
    auto_edit(&mut p, &with(Some(t), None), &only_zooms());
    assert_eq!(p.zooms.len(), 2, "{:?}", p.zooms);
    let z = &p.zooms[0];
    assert!(z.span.range().contains(secs(18.8)), "{z:?}");
    assert!(at(z).dist(Vec2::new(0.25, 0.3)) < 0.01, "{z:?}");
    // a mark is an order, wherever the pointer is
    assert!(p.zooms[1].span.range().contains(secs(30.0)));
}
#[test]
fn a_whiteboard_opens_on_the_whole_picture() {
    let go = |clicks: &[f64], marks: &[f64]| {
        let mut t = hand(clicks.iter().map(|t| click(*t, 0.3, 0.4)).collect());
        t.marks = marks.iter().map(|t| secs(*t)).collect();
        t.boards = vec![BoardSpan {
            start: secs(20.0),
            end: secs(35.0),
            style: BoardStyle::White,
        }];
        let mut p = project("", vec![], 60.0);
        auto_edit(&mut p, &with(Some(t), None), &only_zooms());
        let spans = p.zooms.iter().map(|z| (z.span.start, z.span.end));
        spans.collect::<Vec<_>>()
    };
    // The last click leaves no time to be seen, and the zoom of the others is not lost for it.
    let z = go(&[14.0, 16.0, 19.0], &[]);
    assert!(
        z.len() == 1 && z[0].0 < secs(14.0) && z[0].1 <= secs(20.0),
        "{z:?}"
    );
    // What is drawn is not a series of clicks, and what comes next waits for the board to go.
    assert_eq!(go(&[24.0, 26.0], &[]), []);
    let z = go(&[36.5, 38.5], &[]);
    assert!(z.len() == 1 && z[0].0 >= secs(35.0), "{z:?}");
    // Unless the person asked for it.
    let z = go(&[], &[25.0]);
    assert!(
        z.len() == 1 && z[0].0 >= secs(20.0) && z[0].1 <= secs(35.0),
        "{z:?}"
    );
}
#[test]
fn zooms_are_measured_on_the_timeline() {
    // Between the click and the next sentence there is a pause that is cut and work that is sped up: in take
    // time the zoom lasts much longer than what the viewer sees, and what the viewer sees must be readable.
    let words = talk(&[
        ("Vamos preencher este campo aqui agora.", 0.2),
        (
            "Primeiro escolha com calma o campo que interessa e depois veja o que acontece.",
            3.0,
        ),
        ("E pronto acabou por aqui.", 40.0),
    ]);
    let mut p = project("pt", words, 60.0);
    let mut t = hand(vec![click(12.0, 0.3, 0.3)]);
    t.typing = (0..90).map(|i| secs(14.0) + i * 200 * MS).collect();
    let mut o = only_zooms();
    (o.cut_silences, o.idle_speed) = (true, 4.0);
    auto_edit(&mut p, &with(Some(t), None), &o);
    assert!(!p.clips[0].cuts.is_empty() && !p.clips[0].speeds.is_empty());
    let map = TimelineMap::new(&p);
    let [z] = &p.zooms[..] else {
        panic!("{:?}", p.zooms)
    };
    let seen = map.resolve(&z.span)[0];
    assert!(z.span.range().len() > 2 * seen.len(), "{seen:?} {:?}", z.span);
    assert!(seen.len() - z.ease_in - z.ease_out >= 1800 * MS - 10);
    let click = map.source_to_timeline("t", secs(12.0))[0];
    assert!(seen.start + z.ease_in + 390 * MS <= click);
}
#[test]
fn it_follows_the_pointer_only_when_it_leaves() {
    let mut p = project("", vec![], 40.0);
    let mut t = hand(vec![click(10.0, 0.2, 0.5), click(20.0, 0.2, 0.5)]);
    // around the second click the pointer explores the rest of the screen
    t.cursor.extend((0..80).map(|i| CursorSample {
        t: secs(20.1) + i * 20 * MS,
        x: 0.2 + (i as f32 / 10.0).min(1.0) * 0.7,
        y: 0.5,
    }));
    auto_edit(&mut p, &with(Some(t), None), &only_zooms());
    assert_eq!(p.zooms.len(), 2);
    assert!(matches!(p.zooms[0].focus, ZoomFocus::Fixed { .. }));
    assert_eq!(p.zooms[1].focus, ZoomFocus::FollowCursor);
}
#[test]
fn a_cropped_recording_is_framed_inside_the_crop() {
    let mut p = project("", vec![], 40.0);
    p.takes[0].crop = Rect::new(0.5, 0.5, 0.5, 0.5);
    let t = hand(vec![click(10.0, 0.1, 0.1), click(20.0, 0.98, 0.98)]);
    auto_edit(&mut p, &with(Some(t), None), &only_zooms());
    let [z] = &p.zooms[..] else {
        panic!("{:?}", p.zooms)
    };
    assert!(z.span.range().contains(secs(20.0)));
    assert!(at(z).dist(Vec2::new(0.98, 0.98)) < 0.01);
}
#[test]
fn a_stretch_used_twice_gets_its_zoom_once() {
    let mut p = project("", vec![], 40.0);
    let copy = Clip::take("t", 0, secs(40.0));
    p.clips.push(copy);
    let t = hand(vec![click(10.0, 0.3, 0.3)]);
    auto_edit(&mut p, &with(Some(t), None), &only_zooms());
    assert_eq!(p.zooms.len(), 1);
    assert_eq!(TimelineMap::new(&p).resolve(&p.zooms[0].span).len(), 2);
}

// -------------------------------------------------------------------------------------- hostile, large

#[test]
fn hostile_input_cannot_break_the_document() {
    let mut rng = Rng(77);
    let texts = [
        "",
        "um",
        "hum",
        "é",
        "vamos",
        "vamos",
        "lá.",
        "\u{202E}\n\t",
        "🎬",
        "10",
        "a b\nc",
        "...",
        "tipo",
        "ví",
        "vídeo",
        "日本語のテキスト。",
    ];
    let (mut cut_some, mut zoomed, mut refused) = (0, 0, 0);
    for round in 0..1500 {
        let dur = [0, 1, SEC, 20 * SEC, 60 * SEC, 300 * SEC][rng.below(6) as usize];
        // mostly plausible, sometimes absurd
        let time = |r: &mut Rng| match r.below(30) {
            0 => i64::MIN,
            1 => i64::MAX,
            2 => -SEC,
            3 => dur + SEC,
            _ => r.below(dur.max(1) as u64) as i64,
        };
        let coord = |r: &mut Rng| match r.below(25) {
            0 => f32::NAN,
            1 => f32::INFINITY,
            2 => -3.0,
            _ => r.below(1000) as f32 / 1000.0,
        };
        let mut p = project("pt", vec![], 1.0);
        p.takes[0].duration = dur;
        if rng.below(5) == 0 {
            p.takes[0].crop = Rect::new(coord(&mut rng), 0.0, coord(&mut rng), 1.0);
        }
        p.takes[0].mic = Some(MediaRef {
            offset: time(&mut rng),
            ..Default::default()
        });
        let words: Vec<Word> = (0..rng.below(60))
            .map(|_| {
                let a = time(&mut rng);
                let len = rng.below(600) as i64 * MS;
                let b = if rng.below(20) == 0 {
                    time(&mut rng)
                } else {
                    a.saturating_add(len)
                };
                Word::new(texts[rng.below(texts.len() as u64) as usize], a, b)
            })
            .collect();
        p.takes[0].transcript = (rng.below(4) > 0).then(|| Transcript {
            lang: ["pt", "en-US", "", "??"][rng.below(4) as usize].into(),
            words,
        });
        // several pieces of the same take, some reversed or out of it
        p.clips = (0..rng.below(4))
            .map(|_| {
                let (a, b) = (
                    rng.below(dur.max(1) as u64) as i64,
                    rng.below(2 * dur.max(1) as u64) as i64,
                );
                let mut c = Clip::take(if rng.below(9) == 0 { "none" } else { "t" }, a, b);
                for _ in 0..rng.below(3) {
                    let (a, b) = (
                        rng.below(dur.max(1) as u64) as i64,
                        rng.below(dur.max(1) as u64) as i64,
                    );
                    c.cuts.push(Cut {
                        dismissed: rng.below(2) == 0,
                        ..Cut::new(
                            a,
                            b,
                            [CutReason::Manual, CutReason::Silence, CutReason::Ai][rng.below(3) as usize],
                        )
                    });
                }
                if rng.below(3) == 0 {
                    c.speeds.push(SpeedSpan {
                        range: TimeRange::new(a, a + 2 * SEC),
                        speed: [0.0, f64::NAN, -1.0, 1e300, 2.0][rng.below(5) as usize],
                        origin: Origin::Manual,
                    });
                }
                c
            })
            .collect();
        let telemetry = (rng.below(4) > 0).then(|| Telemetry {
            cursor: (0..rng.below(200))
                .map(|_| CursorSample {
                    t: time(&mut rng),
                    x: coord(&mut rng),
                    y: coord(&mut rng),
                })
                .collect(),
            clicks: (0..rng.below(12))
                .map(|_| Click {
                    t: time(&mut rng),
                    x: coord(&mut rng),
                    y: coord(&mut rng),
                    button: Button::Right,
                    up: time(&mut rng),
                })
                .collect(),
            scrolls: (0..rng.below(5))
                .map(|_| Scroll {
                    t: time(&mut rng),
                    dy: coord(&mut rng),
                })
                .collect(),
            keys: (0..rng.below(5))
                .map(|_| KeyPress {
                    t: time(&mut rng),
                    keys: vec![],
                })
                .collect(),
            marks: (0..rng.below(3)).map(|_| time(&mut rng)).collect(),
            typing: (0..rng.below(40)).map(|_| time(&mut rng)).collect(),
            boards: (0..rng.below(8).saturating_sub(5))
                .map(|_| BoardSpan {
                    start: time(&mut rng),
                    end: time(&mut rng),
                    style: BoardStyle::Grid,
                })
                .collect(),
            ink: (0..rng.below(8).saturating_sub(5))
                .map(|_| InkStroke {
                    points: (0..rng.below(5))
                        .map(|_| InkPoint {
                            t: time(&mut rng),
                            x: coord(&mut rng),
                            y: coord(&mut rng),
                        })
                        .collect(),
                    erased: (rng.below(2) == 0).then(|| time(&mut rng)),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        });
        let levels = (rng.below(3) == 0).then(|| {
            let db: Vec<f32> = (0..rng.below(3000))
                .map(|i| match rng.below(40) {
                    0 => f32::NAN,
                    1 => f32::INFINITY,
                    _ if (i / 200) % 2 == 0 => -70.0 + rng.noise(),
                    _ => -20.0 + rng.noise(),
                })
                .collect();
            LevelTrack {
                hop: [0, -5, 10 * MS, i64::MAX][rng.below(4) as usize],
                voice: if rng.below(3) == 0 {
                    vec![0.9; db.len()]
                } else {
                    vec![0.1; 3]
                },
                db,
            }
        });
        let o = AutoEditOptions {
            min_silence: [0, -SEC, 700 * MS, i64::MAX, i64::MIN][rng.below(5) as usize],
            padding: [140 * MS, 0, i64::MIN, i64::MAX][rng.below(4) as usize],
            idle_speed: [4.0, f64::NAN, 1e300, -1.0][rng.below(4) as usize],
            zoom_scale: [1.8, f32::NAN, 0.0, 1e30, 1.07][rng.below(5) as usize],
            closing_card: rng.below(2) == 0,
            music: rng.below(2) == 0,
            talk_full: rng.below(4) > 0,
            talk_after: [8 * SEC, 0, i64::MIN, i64::MAX][rng.below(4) as usize],
            ..Default::default()
        };
        let before = p.clone();
        let mut a = with(telemetry.clone(), levels);
        a.get_mut("t").unwrap().moving = (0..rng.below(8).saturating_sub(5))
            .map(|_| TimeRange::new(time(&mut rng), time(&mut rng)))
            .collect();
        let r = auto_edit(&mut p, &a, &o);
        let map = TimelineMap::new(&p);
        cut_some += usize::from(r.silences_cut + r.fillers_cut + r.retakes_cut > 0);
        zoomed += usize::from(r.zooms > 0);
        refused += usize::from(!r.warnings.is_empty());

        let takes = |p: &Project| -> Vec<Clip> {
            p.clips
                .iter()
                .filter(|c| c.take_id().is_some())
                .cloned()
                .collect()
        };
        for (c, old) in takes(&p).iter().zip(takes(&before)) {
            assert_eq!(c.range, old.range);
            if c.take_id() == Some("none") {
                assert!(format!("{c:?}") == format!("{old:?}") || c.transition.is_some());
                continue;
            }
            for k in old
                .cuts
                .iter()
                .filter(|k| k.dismissed || k.reason.origin() != Origin::Auto)
            {
                assert!(c.cuts.contains(k), "round {round}");
            }
            let auto: Vec<&Cut> = c
                .cuts
                .iter()
                .filter(|k| !k.dismissed && k.reason.origin() == Origin::Auto)
                .collect();
            for w in auto.windows(2) {
                assert!(w[0].range.end <= w[1].range.start);
            }
            // of what the person's own cuts had left
            let theirs: Vec<TimeRange> = old
                .cuts
                .iter()
                .filter(|k| !k.dismissed && k.reason.origin() != Origin::Auto)
                .map(|k| k.range)
                .collect();
            let length = |v: Vec<TimeRange>| v.iter().map(|r| r.len()).sum::<Us>();
            let before = length(subtract_ranges(c.range, &theirs));
            let gone = auto
                .iter()
                .map(|k| length(subtract_ranges(k.range, &theirs)))
                .sum::<Us>();
            assert!(gone * 100 <= before * 75, "round {round}: {gone} of {before}");
            for k in &auto {
                assert!(!k.range.is_empty() && k.range.start >= c.range.start && k.range.end <= c.range.end);
                assert!(!old
                    .cuts
                    .iter()
                    .any(|d| d.dismissed && d.range.intersect(&k.range).is_some()));
                for q in telemetry.iter().flat_map(|t| &t.clicks) {
                    let real = q.x.is_finite() && q.y.is_finite() && q.t < dur - SEC;
                    assert!(
                        !(real && k.range.contains(q.t)),
                        "round {round}: {:?} cuts a click",
                        k.range
                    );
                }
            }
            for s in c.speeds.iter().filter(|s| s.origin == Origin::Auto) {
                assert!(s.speed > 1.0 && s.speed <= Clip::MAX_SPEED && !s.range.is_empty());
                assert!(!auto.iter().any(|k| k.range.overlaps(&s.range)));
            }
        }
        let last = p.zooms.iter().filter(|z| z.origin == Origin::Auto);
        for z in last {
            assert!(z.scale.is_finite() && (1.0..=6.0).contains(&z.scale), "{z:?}");
            assert!(z.span.start < z.span.end && z.span.start >= 0);
            assert!(!map.resolve(&z.span).is_empty());
            if let ZoomFocus::Fixed { at } = z.focus {
                assert!(
                    (0.0..=1.0).contains(&at.x) && (0.0..=1.0).contains(&at.y),
                    "{z:?}"
                );
            }
        }
        let mut ids: Vec<&Id> = p.clips.iter().map(|c| &c.id).collect();
        ids.extend(p.zooms.iter().map(|z| &z.id));
        ids.extend(p.clips.iter().flat_map(|c| &c.cuts).map(|c| &c.id));
        let n = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), n);
        let cues = captions::cues(&p, &map);
        assert!(cues.iter().all(|c| c.start < c.end && c.end <= map.duration));
        assert!(
            cues.windows(2).all(|c| c[0].end <= c[1].start),
            "round {round}: {cues:#?}"
        );
        let once = p.clone();
        assert_eq!(auto_edit(&mut p, &a, &o), r, "round {round}");
        // through text, because a NaN written by hand differs from itself
        assert!(format!("{p:?}") == format!("{once:?}"), "round {round}");
    }
    assert!(
        cut_some > 200 && zoomed > 100 && refused > 20,
        "{cut_some} {zoomed} {refused}"
    );
}

/// Prints the times of one hour; run with `--release -- --nocapture one_hour` to measure. The limit is loose
/// because this also runs without optimisation on a busy machine.
#[test]
fn one_hour_is_quick() {
    let mut rng = Rng(1);
    let (mut words, mut at) = (vec![], 0.5);
    while at < 3590.0 {
        for i in 0..rng.below(14) + 3 {
            let len = 0.15 + rng.below(30) as f64 / 100.0;
            let text = [
                "vamos", "abrir", "o", "arquivo", "hum", "de", "vídeo", "e", "salvar",
            ][rng.below(9) as usize];
            words.push(w(
                &if i % 9 == 8 {
                    format!("{text}.")
                } else {
                    text.into()
                },
                at,
                at + len,
            ));
            at += len + 0.05;
        }
        at += rng.below(30) as f64 / 10.0;
    }
    let mut t = Telemetry {
        cursor: (0..3600 * 120)
            .map(|i| {
                let k = i as f32 / 900.0;
                let still = (i / 1200) % 2 == 0;
                CursorSample {
                    t: i * SEC / 120,
                    x: if still { 0.4 } else { 0.5 + 0.4 * k.sin() },
                    y: if still { 0.4 } else { 0.5 + 0.4 * (k * 1.3).cos() },
                }
            })
            .collect(),
        ..Default::default()
    };
    t.clicks = (0..1500)
        .map(|i| {
            click(
                1.0 + i as f64 * 2.4,
                rng.below(100) as f32 / 100.0,
                rng.below(100) as f32 / 100.0,
            )
        })
        .collect();
    t.typing = (0..12_000)
        .map(|i| (i / 40) * 12 * SEC + (i % 40) * 150 * MS)
        .collect();
    let mut db = vec![-65.0f32; 360_000];
    for w in &words {
        db[(w.start / 10_000) as usize..(w.end / 10_000) as usize].fill(-20.0);
    }
    let levels = LevelTrack {
        hop: LevelTrack::HOP,
        db,
        voice: vec![],
    };
    let mut p = project("pt", words, 3600.0);
    let a = with(Some(t), Some(levels));
    let clock = std::time::Instant::now();
    let r = auto_edit(&mut p, &a, &everything());
    let edit = clock.elapsed();
    let map = TimelineMap::new(&p);
    let clock = std::time::Instant::now();
    let cues = captions::cues(&p, &map);
    println!(
        "auto_edit {edit:?}, cues {:?} ({}), {r:?}",
        clock.elapsed(),
        cues.len()
    );
    assert!(r.silences_cut > 100 && r.zooms > 50 && cues.len() > 500);
    assert!(edit.as_secs() < 20 && clock.elapsed().as_secs() < 20);
}

#[test]
fn a_slide_show_takes_the_whole_canvas_and_drawings_become_elements() {
    use crate::telemetry::FullscreenChange;
    let change = |t: f64, on| FullscreenChange { t: secs(t), on };
    let stroke = |a: f64, b: f64| InkStroke {
        points: [(a, 0.1), (b, 0.9)]
            .map(|(t, x)| InkPoint {
                t: secs(t),
                x,
                y: 0.5,
            })
            .to_vec(),
        ..Default::default()
    };
    let tel = Telemetry {
        fullscreen: vec![
            change(5.0, true),
            change(20.0, false),
            change(21.0, true), // back at once: one moment
            change(30.0, false),
            change(40.0, true),
            change(41.0, false), // passing by
            change(55.0, true),  // until the end
        ],
        ink: vec![stroke(10.0, 12.0), stroke(46.0, 47.0)],
        boards: vec![BoardSpan {
            start: secs(45.0),
            end: secs(50.0),
            style: BoardStyle::White,
        }],
        ..hand(vec![click(3.0, 0.5, 0.5)])
    };
    let a = with(Some(tel), None);
    let mut p = project("", vec![], 60.0);
    auto_edit(&mut p, &a, &only_cuts());
    let full: Vec<_> = p.full_spans.iter().map(|f| (f.span.start, f.span.end)).collect();
    // The whiteboard too.
    let expected = [(5.0, 30.0), (45.0, 50.0), (55.0, 60.0)];
    assert_eq!(full, expected.map(|(a, b)| (secs(a), secs(b))));
    assert_eq!(p.overlays.len(), 3);
    assert!(
        crate::ops::validate(&p).is_empty(),
        "{:?}",
        crate::ops::validate(&p)
    );

    let again = p.clone();
    auto_edit(&mut p, &a, &only_cuts());
    assert_eq!(p, again);

    // What the person changed is theirs: neither replaced nor doubled.
    let mut mine = p
        .overlays
        .iter()
        .find(|o| matches!(o.kind, OverlayKind::Ink { .. }))
        .unwrap()
        .clone();
    mine.opacity = 0.5;
    let mut p2 = p.clone();
    let overlay = Box::new(mine.clone());
    crate::ops::apply(&mut p2, &crate::ops::EditOp::PutOverlay { overlay }).unwrap();
    auto_edit(&mut p2, &a, &only_cuts());
    assert_eq!(p2.overlays.len(), 3);
    assert_eq!(
        p2.overlays
            .iter()
            .filter(|o| o.id == mine.id && o.opacity == 0.5)
            .count(),
        1
    );
}

#[test]
fn a_drawing_made_in_silence_is_not_cut() {
    let mut words = say("vou desenhar aqui o caminho que o pedido faz", 1.0);
    words.extend(say("e agora continuamos daqui com a segunda parte da aula", 10.0));
    let mut tel = hand(vec![]);
    let ranges = |tel: &Telemetry| {
        let mut p = project("pt", words.clone(), 14.0);
        auto_edit(&mut p, &with(Some(tel.clone()), None), &only_cuts());
        p.clips[0].cuts.iter().map(|c| c.range).collect::<Vec<_>>()
    };
    let during = TimeRange::new(secs(5.0), secs(9.0));
    assert!(ranges(&tel).iter().any(|r| r.intersect(&during).is_some()));
    tel.ink = vec![InkStroke {
        points: (0..40)
            .map(|i| InkPoint {
                t: secs(5.0 + i as f64 * 0.1),
                x: i as f32 / 40.0,
                y: 0.5,
            })
            .collect(),
        ..Default::default()
    }];
    let cuts = ranges(&tel);
    assert!(cuts.iter().all(|r| r.intersect(&during).is_none()), "{cuts:?}");
}
#[test]
fn numbers_and_doubles_of_the_grammar_are_not_restarts() {
    for (lang, text) in [
        ("pt", "O código é nove nove oito oito zero um."),
        ("pt", "Agora a versão dois ponto zero ponto zero ponto um saiu."),
        ("pt", "Ligue zero ponto zero um zero ponto zero um agora."),
        ("en", "dial nine nine one now"),
        ("en", "page sixteen sixteen is the code"),
        ("en", "the key is B B seven"),
        ("fr", "Maintenant vous vous connectez au site."),
        ("de", "Das ist die die wir brauchen."),
        ("es", "Se para para pensar."),
        ("pl", "numer to dwa dwa osiem"),
    ] {
        assert_eq!(left(&cut(lang, talk(&[(text, 0.1)]), 6.0)), text);
    }
    // Repeating a whole sentence that has a number in it is still a restart, and so is a stutter.
    let s = "Hoje vamos ver dois jeitos.";
    assert_eq!(left(&cut("pt", talk(&[(s, 0.1), (s, 2.2)]), 4.5)), s);
    assert_eq!(
        left(&cut("fr", talk(&[("je je clique ici", 0.1)]), 2.0)),
        "je clique ici"
    );
}
#[test]
fn a_real_word_between_pauses_is_not_a_filler() {
    let slow = |text: &str| -> Vec<Word> {
        text.split(' ')
            .enumerate()
            .map(|(i, x)| w(x, 0.2 + i as f64 * 0.5, 0.5 + i as f64 * 0.5))
            .collect()
    };
    for (lang, text) in [
        ("pt", "O resultado é dez reais."),
        ("pt", "Primeiro, clique aí e espere."),
        ("en", "Turn right now please."),
        ("es", "Abra este archivo."),
    ] {
        assert_eq!(left(&cut(lang, slow(text), 3.5)), text);
    }
    assert_eq!(
        left(&cut("pt", slow("O menu, tipo, abre assim."), 3.5)),
        "O menu, abre assim."
    );
}
/// Levels of the computer's own sound: silent except in these stretches, in seconds.
fn playing(dur: f64, on: &[(f64, f64)]) -> LevelTrack {
    let mut db = vec![-120.0f32; (dur * 100.0) as usize];
    for (a, b) in on {
        db[(a * 100.0) as usize..(b * 100.0) as usize].fill(-30.0);
    }
    LevelTrack {
        hop: LevelTrack::HOP,
        db,
        voice: vec![],
    }
}
#[test]
fn what_the_computer_plays_is_neither_cut_nor_hurried() {
    let edited = |words: Vec<Word>, dur: f64, on: &[(f64, f64)]| {
        let lang = if words.is_empty() { "" } else { "pt" };
        let mut p = project(lang, words, dur);
        p.takes[0].system = Some(MediaRef::new("system.wav"));
        let t = hand(vec![click(1.0, 0.5, 0.5), click(dur - 3.0, 0.5, 0.5)]);
        let mut a = with(Some(t), None);
        a.get_mut("t").unwrap().system = Some(playing(dur, on));
        auto_edit(&mut p, &a, &only_cuts());
        let c = &p.clips[0];
        let mut changed: Vec<TimeRange> = c.cuts.iter().map(|c| c.range).collect();
        changed.extend(c.speeds.iter().map(|s| s.range));
        changed
    };
    let touches =
        |v: &[TimeRange], a: f64, b: f64| v.iter().any(|r| r.overlaps(&TimeRange::new(secs(a), secs(b))));
    // "listen to this", twenty seconds of a clip, and the narrator again
    let words = talk(&[("Escutem isto aqui.", 0.2), ("Muito bom não é.", 34.0)]);
    let v = edited(words, 36.0, &[(3.0, 23.0)]);
    assert!(!touches(&v, 3.0, 23.0), "{v:?}");
    assert!(touches(&v, 25.0, 33.0), "the silence after it still goes: {v:?}");
    // a call without a microphone
    let v = edited(vec![], 60.0, &[(3.0, 20.0), (20.5, 40.0)]);
    assert!(!touches(&v, 3.0, 40.0), "{v:?}");
    assert!(touches(&v, 42.0, 55.0), "{v:?}");
}
#[test]
fn the_greeting_does_not_cover_the_slides() {
    use crate::telemetry::FullscreenChange;
    let words: Vec<Word> = (0..16)
        .flat_map(|i| say("e assim seguimos falando.", i as f64 * 2.5))
        .collect();
    let spans = |changes: &[(f64, bool)], o: &AutoEditOptions| {
        let mut p = project("pt", words.clone(), 40.0);
        let mut t = hand(vec![click(18.0, 0.5, 0.5)]);
        t.fullscreen = changes
            .iter()
            .map(|(t, on)| FullscreenChange { t: secs(*t), on: *on })
            .collect();
        auto_edit(&mut p, &with(Some(t), None), o);
        p.camera_spans.iter().map(|s| s.span.range()).collect::<Vec<_>>()
    };
    // The same sentence every time would be a restart.
    for talk_full in [true, false] {
        let o = AutoEditOptions {
            remove_retakes: false,
            talk_full,
            ..Default::default()
        };
        assert_eq!(spans(&[], &o).len(), 2);
        assert_eq!(spans(&[(0.0, true)], &o), []);
        // also when the slides stay inside their window
        let framed = AutoEditOptions {
            full_screen: false,
            ..o.clone()
        };
        assert_eq!(spans(&[(0.0, true)], &framed), []);
        // hello, the slides, goodbye
        let v = spans(&[(8.0, true), (32.0, false)], &o);
        let [hello, bye] = v[..] else { panic!("{v:?}") };
        assert!(hello.start == 0 && hello.end <= secs(8.0), "{hello:?}");
        assert!(bye.start >= secs(32.0) && bye.end == secs(40.0), "{bye:?}");
    }
}
#[test]
fn slides_shown_for_a_moment_are_not_covered_either() {
    use crate::telemetry::FullscreenChange;
    let words: Vec<Word> = (0..8)
        .flat_map(|i| say("e assim seguimos falando.", i as f64 * 2.5))
        .collect();
    let mut p = project("pt", words, 20.0);
    let mut t = hand(vec![]);
    let change = |t: f64, on| FullscreenChange { t: secs(t), on };
    t.fullscreen = vec![change(9.0, true), change(11.2, false)];
    t.cursor.push(CursorSample { t: 1, x: 0.5, y: 0.5 });
    let a = with(Some(t), None);
    for talk_full in [true, false] {
        let o = AutoEditOptions {
            remove_retakes: false,
            talk_full,
            ..Default::default()
        };
        auto_edit(&mut p, &a, &o);
        let slides = TimeRange::new(secs(9.0), secs(11.2));
        assert!(!p.camera_spans.is_empty());
        assert!(
            p.camera_spans.iter().all(|s| !s.span.range().overlaps(&slides)),
            "{:?}",
            p.camera_spans
        );
    }
}
#[test]
fn the_camera_leaves_the_corner_where_something_is_clicked() {
    use crate::scene::{Draw, SceneContext, TelemetryMap, Video};
    fn find<'a>(v: &'a [Draw], path: &str) -> Option<&'a Video> {
        v.iter().find_map(|d| match d {
            Draw::Video(v) if v.source.path == path && v.blur == 0.0 => Some(v),
            Draw::Group(g) => find(&g.layers, path),
            _ => None,
        })
    }
    let edit = |clicks: Vec<Click>, layout: CameraLayout| {
        let mut p = project("", vec![], 40.0);
        p.takes[0].screen = MediaRef::new("screen.mp4");
        p.camera.layout = layout;
        let t = hand(clicks);
        let a = with(Some(t.clone()), None);
        auto_edit(&mut p, &a, &AutoEditOptions::default());
        let once = p.clone();
        auto_edit(&mut p, &a, &AutoEditOptions::default());
        assert_eq!(p, once, "ids included");
        let telemetry = TelemetryMap::from([("t".to_string(), std::sync::Arc::new(t))]);
        let ctx = SceneContext::new(std::sync::Arc::new(p.clone()), &telemetry);
        (p, ctx)
    };
    // Where the camera is at a moment of the recording, and whether it is over a point of the screen.
    let camera = |ctx: &SceneContext, at: f64, x: f32, y: f32| {
        let t = ctx.map.source_to_timeline("t", secs(at))[0];
        let f = ctx.frame(t, 1280, 720, false);
        let (s, c) = (
            find(&f.layers, "screen.mp4").unwrap(),
            find(&f.layers, "camera.mp4").unwrap(),
        );
        let q = s.rect.at(Vec2::new((x - s.uv.x) / s.uv.w, (y - s.uv.y) / s.uv.h));
        (c.rect.center(), c.rect.contains(q))
    };
    let corner = |corner| CameraLayout::Corner { corner };
    let free = CameraLayout::Free {
        at: Vec2::new(0.9, 0.85),
    };
    for (layout, x, y) in [
        (corner(Corner::BottomRight), 0.93, 0.90),
        (corner(Corner::BottomLeft), 0.07, 0.90),
        (corner(Corner::TopRight), 0.93, 0.10),
        (corner(Corner::TopLeft), 0.07, 0.10),
        (free, 0.93, 0.90),
    ] {
        let clicks = vec![click(10.0, x, y), click(12.0, 0.1, 0.5), click(25.0, x, y)];
        let (_, ctx) = edit(clicks, layout);
        let home = camera(&ctx, 2.0, x, y);
        assert!(home.1, "{layout:?}: the test proves nothing");
        for at in [9.8, 10.0, 11.0, 25.0, 26.0] {
            assert!(!camera(&ctx, at, x, y).1, "{layout:?} at {at}");
        }
        assert_eq!(
            camera(&ctx, 19.0, x, y).0,
            home.0,
            "{layout:?}: back between them"
        );
    }
    let (p, _) = edit(vec![click(10.0, 0.4, 0.4)], corner(Corner::BottomRight));
    assert_eq!(p.camera_spans, [], "a click elsewhere does not move it");
}
#[test]
fn a_name_given_by_the_program_is_not_a_title() {
    let (mut p, a) = rich();
    p.name = "Gravação 23 dez 2026 14h05".into();
    p.auto_name = p.name.clone();
    auto_edit(&mut p, &a, &AutoEditOptions::default());
    assert_eq!(p.clips.len(), 1);
    crate::ops::apply(
        &mut p,
        &crate::ops::EditOp::Rename {
            name: "Minha aula".into(),
        },
    )
    .unwrap();
    auto_edit(&mut p, &a, &AutoEditOptions::default());
    assert!(matches!(&p.clips[0].source, ClipSource::Card { card } if card.title == "Minha aula"));
}

#[test]
fn a_recording_that_was_added_does_not_redo_the_others() {
    let (mut p, mut a) = rich();
    auto_edit(&mut p, &a, &everything());
    let closing = p.clips.last().unwrap().clone();
    assert!(closing.take_id().is_none() && !p.zooms.is_empty());
    // What the person took away is not brought back by recording more.
    p.captions.enabled = false;
    p.zooms.clear();
    p.camera_spans.clear();
    p.clips[1].cuts.clear();
    let before = p.clone();

    let mut take = p.takes[0].clone();
    a.insert("added".into(), a[&take.id].clone());
    take.id = "added".into();
    p.clips.push(Clip::take(&take.id, 0, take.duration));
    p.takes.push(take);
    let report = edit_added(&mut p, "added", &a, &everything());

    let n = before.clips.len();
    assert_eq!(p.clips[..n - 1], before.clips[..n - 1]);
    assert_eq!(p.clips[n + 1..], [] as [Clip; 0]);
    assert_eq!(p.clips[n], closing, "the end comes after it");
    let new = &p.clips[n - 1];
    assert_eq!((new.take_id(), new.cuts.is_empty()), (Some("added"), false));
    assert_eq!(report.original, new.range.len());
    assert!(!p.zooms.is_empty() && !p.camera_spans.is_empty());
    let anchors = p
        .zooms
        .iter()
        .map(|z| &z.span)
        .chain(p.camera_spans.iter().map(|c| &c.span));
    for span in anchors {
        assert_eq!(span.anchor, crate::model::Anchor::Take { take: "added".into() });
    }
    assert_eq!(
        (p.captions, p.music, p.overlays),
        (before.captions, before.music, before.overlays)
    );
}

// -------------------------------------------------------------------------------------- only talking

/// Someone who talks from one instant to the other: sentences of 2.75 s, one every 3 s.
fn lecture(from: f64, to: f64) -> Vec<Word> {
    (0..((to - from) / 3.0) as usize)
        .flat_map(|i| {
            say(
                "e assim seguimos falando mais deste mesmo assunto.",
                from + i as f64 * 3.0,
            )
        })
        .collect()
}
fn talking() -> AutoEditOptions {
    AutoEditOptions {
        // The same sentence every time would be a restart.
        remove_retakes: false,
        opening_card: false,
        ..Default::default()
    }
}
/// When the camera has the whole picture by itself, in seconds of the recording.
fn full(p: &Project) -> Vec<(f64, f64)> {
    let auto = p.camera_spans.iter();
    auto.filter(|s| s.origin == Origin::Auto && s.layout == CameraLayout::Full)
        .map(|s| (s.span.start as f64 / 1e6, s.span.end as f64 / 1e6))
        .collect()
}
/// A minute of talk with a click at 10 s and another at 40 s.
fn lesson() -> (Project, Telemetry) {
    let clicks = vec![click(10.0, 0.3, 0.3), click(40.0, 0.7, 0.6)];
    (project("pt", lecture(0.0, 60.0), 60.0), hand(clicks))
}

#[test]
fn the_camera_comes_while_the_person_only_talks() {
    let (mut p, t) = lesson();
    let a = with(Some(t), None);
    let r = auto_edit(&mut p, &a, &talking());
    // Until just before the pointer leaves for the click; then from the start of a sentence to the end of another.
    // The screen stays long enough to be looked at.
    assert_eq!(full(&p), [(0.0, 8.4), (15.0, 35.75), (42.0, 60.0)]);
    assert_eq!(r.camera, 3);
    // Each click still has its zoom, on a screen that is all there.
    let zooms: Vec<TimeRange> = p.zooms.iter().map(|z| z.span.range()).collect();
    assert_eq!(zooms.len(), 2, "{zooms:?}");
    for (z, at) in zooms.iter().zip([10.0, 40.0]) {
        assert!(z.contains(secs(at)));
        for (from, to) in full(&p) {
            assert!(z.end <= secs(from) || z.start >= secs(to) + 700 * MS, "{z:?}");
        }
    }
    let once = p.clone();
    auto_edit(&mut p, &a, &talking());
    assert_eq!(p, once, "ids included");
    // It is an option of the camera's changes of place.
    for o in [
        AutoEditOptions {
            camera_layouts: false,
            ..talking()
        },
        AutoEditOptions {
            talk_full: false,
            ..talking()
        },
    ] {
        auto_edit(&mut p, &a, &o);
        assert!(
            full(&p).iter().all(|(from, to)| *from == 0.0 || *to == 60.0),
            "{:?}",
            full(&p)
        );
    }
}
#[test]
fn where_to_look_for_a_screen_that_moves_by_itself() {
    let (p, t) = lesson();
    let a = TakeAnalysis {
        telemetry: Some(t),
        ..Default::default()
    };
    let look = |a: &TakeAnalysis, o: &AutoEditOptions| still_stretches(&p.takes[0], a, o);
    let at = |a, b| TimeRange::new(secs(a), secs(b));
    assert_eq!(
        look(&a, &talking()),
        [at(0.0, 9.6), at(10.98, 39.6), at(40.98, 60.0)]
    );
    let longer = AutoEditOptions {
        talk_after: secs(20.0),
        ..talking()
    };
    assert_eq!(look(&a, &longer).len(), 3, "the ends deserve the camera for less");
    for off in [
        AutoEditOptions {
            camera_layouts: false,
            ..talking()
        },
        AutoEditOptions {
            talk_full: false,
            ..talking()
        },
    ] {
        assert_eq!(look(&a, &off), []);
    }
    assert_eq!(
        look(&TakeAnalysis::default(), &talking()),
        [],
        "nobody knows what was done"
    );
}
#[test]
fn it_stays_for_as_long_as_the_person_only_talks() {
    let (mut p, _) = lesson();
    let a = with(Some(hand(vec![click(130.0, 0.5, 0.5)])), None);
    p.takes[0].transcript.as_mut().unwrap().words = lecture(0.0, 180.0);
    p.takes[0].duration = secs(180.0);
    p.clips[0].range.end = secs(180.0);
    auto_edit(&mut p, &a, &talking());
    assert_eq!(full(&p), [(0.0, 125.75), (132.0, 180.0)]);
    let greeting_only = AutoEditOptions {
        talk_full: false,
        ..talking()
    };
    auto_edit(&mut p, &a, &greeting_only);
    let v = full(&p);
    assert!(v.len() == 2 && v[0].1 <= 15.0 && v[1].0 >= 165.0, "{v:?}");
}
#[test]
fn a_moment_is_measured_in_the_finished_video() {
    let edit = |words: Vec<Word>, clicks: &[f64], after: f64| {
        let mut p = project("pt", words, 60.0);
        let t = hand(clicks.iter().map(|t| click(*t, *t as f32 / 60.0, 0.5)).collect());
        let o = AutoEditOptions {
            talk_after: secs(after),
            ..talking()
        };
        auto_edit(&mut p, &with(Some(t), None), &o);
        full(&p)
    };
    // Something is done every 12 s.
    let often = [3.0, 15.0, 27.0, 39.0, 51.0, 58.0];
    assert_eq!(edit(lecture(0.0, 60.0), &often, 11.0), []);
    assert_eq!(edit(lecture(0.0, 60.0), &often, 8.0).len(), 4);
    // 33 s without touching anything, of which the cuts leave 15.
    let words = [lecture(0.0, 15.0), lecture(33.0, 60.0)].concat();
    let v = edit(words.clone(), &[6.0, 40.0], 17.0);
    assert!(v.len() == 2 && v[0].1 < 6.0 && v[1].0 > 40.0, "{v:?}");
    let v = edit(words, &[6.0, 40.0], 13.0);
    assert!(v.len() == 3 && v[1].0 < 12.5 && v[1].1 > 35.0, "{v:?}");
}
#[test]
fn a_nudge_of_the_pointer_does_not_end_a_moment() {
    // There and back.
    let edit = |moves: &[(f64, f64, f32)]| {
        let (mut p, mut t) = lesson();
        for (from, to, far) in moves {
            t.cursor.extend((0..=20).map(|i| CursorSample {
                t: secs(from + (to - from) * i as f64 / 20.0),
                x: 0.3 + far * (std::f32::consts::PI * i as f32 / 20.0).sin(),
                y: 0.3,
            }));
        }
        t.cursor.sort_by_key(|c| c.t);
        auto_edit(&mut p, &with(Some(t), None), &talking());
        full(&p)
    };
    let whole = [(0.0, 8.4), (15.0, 35.75), (42.0, 60.0)];
    assert_eq!(edit(&[(22.0, 22.4, 0.04)]), whole);
    assert_eq!(edit(&[(21.0, 21.4, 0.03), (23.0, 23.5, 0.05)]), whole);
    // Across the screen, or a hand that does not rest.
    let v = edit(&[(22.0, 22.4, 0.5)]);
    assert_eq!(v, [(0.0, 8.4), (15.0, 20.75), (27.0, 35.75), (42.0, 60.0)]);
    let fidgets: Vec<_> = (0..5).map(|i| (21.0 + i as f64, 21.3 + i as f64, 0.04)).collect();
    let v = edit(&fidgets);
    assert_eq!(v, [(0.0, 8.4), (15.0, 19.75), (27.0, 35.75), (42.0, 60.0)]);
    // With no time to rest between one and the next, the pointer is what the person is busy with.
    let always: Vec<_> = (0..8)
        .map(|i| (11.0 + 3.5 * i as f64, 11.3 + 3.5 * i as f64, 0.04))
        .collect();
    assert_eq!(edit(&always), [(0.0, 8.4), (42.0, 60.0)]);
}
#[test]
fn a_moment_of_the_person_wins_over_an_automatic_one() {
    // Placed before the automatic edit, and stretched over one of its moments afterwards.
    let (mut p, t) = lesson();
    let mut mine = CameraSpan {
        id: "mine".into(),
        span: Span::take("t", secs(10.0), secs(12.0)),
        layout: CameraLayout::Hidden,
        origin: Origin::Manual,
    };
    p.camera_spans = vec![mine.clone()];
    auto_edit(&mut p, &with(Some(t), None), &talking());
    assert!(full(&p).contains(&(15.0, 35.75)), "{:?}", full(&p));
    mine.span.end = secs(20.0);
    crate::ops::apply(&mut p, &EditOp::PutCameraSpan { span: mine }).unwrap();
    let ctx = crate::scene::SceneContext::new(Arc::new(p), &HashMap::new());
    assert_eq!(ctx.camera_at(secs(18.0)), CameraLayout::Hidden);
    assert_eq!(ctx.camera_at(secs(25.0)), CameraLayout::Full);
}

#[test]
fn the_camera_gives_way_to_what_is_put_on_the_screen_later() {
    let zoom = |from: f64, to: f64| EditOp::PutZoom {
        zoom: Zoom {
            span: Span::take("t", secs(from), secs(to)),
            ..Default::default()
        },
    };
    let edit = |p: &mut Project, from: f64, to: f64| {
        let ops = uncover(p, &TimelineMap::new(p), &zoom(from, to));
        ops.iter().for_each(|o| crate::ops::apply(p, o).unwrap());
        full(p)
    };
    let (mut whole, t) = lesson();
    let a = with(Some(t), None);
    auto_edit(&mut whole, &a, &talking());
    assert_eq!(full(&whole), [(0.0, 8.4), (15.0, 35.75), (42.0, 60.0)]);
    // The screen is all back half a second before, and stays for a while after.
    let mut p = whole.clone();
    let mut now = edit(&mut p, 21.0, 25.0);
    now.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(now, [(0.0, 8.4), (15.0, 19.8), (25.7, 35.75), (42.0, 60.0)]);
    // Still automatic: the next automatic edit plans them again, around what was put or as before.
    auto_edit(&mut p, &a, &talking());
    assert_eq!(full(&p), full(&whole));
    // A moment too short to be worth it goes away, and where the camera is small nothing changes.
    assert_eq!(edit(&mut whole.clone(), 17.0, 34.0), [(0.0, 8.4), (42.0, 60.0)]);
    let mut p = whole.clone();
    edit(&mut p, 10.0, 14.0);
    assert_eq!(p, whole);
    // What hides a part of the screen, or goes over everything, needs nothing.
    let gives = |space, kind| {
        let overlay = Box::new(Overlay {
            span: Span::take("t", secs(21.0), secs(25.0)),
            space,
            kind,
            ..Default::default()
        });
        !uncover(&whole, &TimelineMap::new(&whole), &EditOp::PutOverlay { overlay }).is_empty()
    };
    let (text, blur) = (
        Overlay::default().kind,
        OverlayKind::Redact {
            rect: Rect::UNIT,
            mode: RedactMode::Blur,
        },
    );
    assert!(gives(Space::Screen, text.clone()) && !gives(Space::Canvas, text));
    assert!(!gives(Space::Screen, blur));

    // One made by hand gives way too, still by hand. What was put over it goes on winning.
    let hand = |id: &str, from: f64, to: f64, layout| CameraSpan {
        id: id.into(),
        span: Span::take("t", secs(from), secs(to)),
        layout,
        origin: Origin::Manual,
    };
    let corner = CameraLayout::Corner {
        corner: Corner::TopLeft,
    };
    let mut p = project("pt", lecture(0.0, 60.0), 60.0);
    p.camera_spans = vec![
        hand("a", 5.0, 50.0, CameraLayout::Full),
        hand("b", 30.0, 40.0, corner),
    ];
    edit(&mut p, 10.0, 12.0);
    let map = TimelineMap::new(&p);
    let shown = |t: f64| {
        let on = |s: &&CameraSpan| map.resolve(&s.span)[0].contains(secs(t));
        p.camera_spans.iter().rfind(on).map(|s| (s.layout, s.origin))
    };
    let of = |layout| Some((layout, Origin::Manual));
    assert_eq!(
        [shown(6.0), shown(20.0), shown(45.0)],
        [of(CameraLayout::Full); 3]
    );
    assert_eq!((shown(11.0), shown(35.0)), (None, of(corner)));
}

#[test]
fn what_has_to_be_seen_is_not_hidden() {
    use crate::telemetry::FullscreenChange;
    type Edit<'a> = &'a dyn Fn(&mut Project, &mut Telemetry, &mut TakeAnalysis);
    let edit = |change: Edit| {
        let (mut p, mut t) = lesson();
        let mut a = TakeAnalysis::default();
        change(&mut p, &mut t, &mut a);
        a.telemetry = Some(t);
        auto_edit(&mut p, &HashMap::from([("t".to_string(), a)]), &talking());
        full(&p)
    };
    let whole = [(0.0, 8.4), (15.0, 35.75), (42.0, 60.0)];
    let span = || Span::take("t", secs(21.0), secs(25.0));
    let by_hand = |layout| CameraSpan {
        id: "mine".into(),
        span: span(),
        layout,
        origin: Origin::Manual,
    };
    let arrow = |space, origin| Overlay {
        span: span(),
        space,
        origin,
        ..Default::default()
    };
    let shown: [(&str, Edit); 10] = [
        ("sound", &|p, _, a| {
            p.takes[0].system = Some(MediaRef::new("system.wav"));
            a.system = Some(playing(60.0, &[(21.0, 25.0)]));
        }),
        ("a picture that changes", &|_, _, a| {
            a.moving = vec![TimeRange::new(secs(21.0), secs(25.0))]
        }),
        ("slides", &|_, t, _| {
            let change = |t, on| FullscreenChange { t: secs(t), on };
            t.fullscreen = vec![change(21.0, true), change(25.0, false)];
        }),
        ("the whiteboard", &|_, t, _| {
            t.boards = vec![BoardSpan {
                start: secs(21.0),
                end: secs(25.0),
                style: BoardStyle::White,
            }]
        }),
        ("a drawing that was not erased yet", &|_, t, _| {
            let point = |t, x| InkPoint {
                t: secs(t),
                x,
                y: 0.5,
            };
            t.ink = vec![InkStroke {
                points: vec![point(21.0, 0.2), point(21.5, 0.4)],
                erased: Some(secs(25.0)),
                ..Default::default()
            }]
        }),
        ("a zoom asked for while recording", &|_, t, _| {
            t.marks = vec![secs(23.0)]
        }),
        ("a zoom made by hand", &|p, _, _| {
            p.zooms = vec![Zoom {
                span: span(),
                ..Default::default()
            }]
        }),
        ("something an AI put on the screen", &|p, _, _| {
            p.overlays = vec![arrow(Space::Screen, Origin::Ai)]
        }),
        ("another place for the camera", &|p, _, _| {
            p.camera_spans = vec![by_hand(CameraLayout::Hidden)]
        }),
        ("the words", &|p, _, _| {
            let words = &mut p.takes[0].transcript.as_mut().unwrap().words;
            for (w, new) in words
                .iter_mut()
                .filter(|w| w.start >= secs(21.0))
                .zip(["como", "podem", "ver"])
            {
                w.text = new.into();
            }
        }),
    ];
    for (what, change) in shown {
        let v = edit(change);
        assert_eq!((v.len(), v[0], v[3]), (4, whole[0], whole[2]), "{what}: {v:?}");
        // The screen is all there when it starts and until it ends.
        assert!(v[1].1 + 0.7 <= 23.0 && v[2].0 >= 25.0, "{what}: {v:?}");
        assert!(
            what.contains("zoom asked") || v[1].1 + 0.7 <= 21.0,
            "{what}: {v:?}"
        );
    }
    // A zoom of the AI goes away when they are switched off, and nothing is left of the room it had.
    let (mut p, t) = lesson();
    p.zooms = vec![Zoom {
        span: span(),
        origin: Origin::Ai,
        ..Default::default()
    }];
    let telemetry = Some(t);
    let a = TakeAnalysis {
        telemetry,
        ..Default::default()
    };
    let (a, off) = (
        HashMap::from([("t".to_string(), a)]),
        AutoEditOptions {
            zooms: false,
            ..talking()
        },
    );
    auto_edit(&mut p, &a, &off);
    let once = p.clone();
    auto_edit(&mut p, &a, &off);
    assert!(p.zooms.is_empty() && full(&once) == full(&p), "{:?}", full(&once));
    // Neither the beep of a message nor a title over the picture, and what is blurred is not there to be seen.
    let nothing: [(&str, Edit); 3] = [
        ("a beep", &|p, _, a| {
            p.takes[0].system = Some(MediaRef::new("system.wav"));
            a.system = Some(playing(60.0, &[(22.0, 22.6)]));
        }),
        ("a title", &|p, _, _| {
            p.overlays = vec![arrow(Space::Canvas, Origin::Ai)]
        }),
        ("a blur", &|p, _, _| {
            p.overlays = vec![Overlay {
                kind: OverlayKind::Redact {
                    rect: Rect::new(0.1, 0.1, 0.2, 0.1),
                    mode: RedactMode::Blur,
                },
                ..arrow(Space::Screen, Origin::Manual)
            }]
        }),
    ];
    for (what, change) in nothing {
        assert_eq!(edit(change), whole, "{what}");
    }
    // What the person did with the camera there is their answer for the whole moment.
    let v = edit(&|p, _, _| p.camera_spans = vec![by_hand(CameraLayout::Full)]);
    assert_eq!(v, [whole[0], whole[2]]);
}
#[test]
fn words_that_point_at_the_screen() {
    let points = |text: &str| {
        let p = project("pt", say(text, 1.0), 30.0);
        !speech::plan(&p.takes[0], &TakeAnalysis::default(), &talking())
            .to_see
            .is_empty()
    };
    for text in [
        "E, como vocês podem ver, ele abriu.",
        "Aqui na tela aparece o nome.",
        "Repare que o preço mudou.",
        "Agora olhem a segunda linha.",
        "Nesse gráfico o azul é o ano passado.",
        "Aqui temos três opções.",
        "Dá pra ver a diferença?",
        "O botão fica no canto superior direito.",
        "A gente pode ver que subiu.",
        "Isso aqui é o núcleo da célula.",
        "No mapa, o rio passa pelo norte.",
        "Essas imagens são de 1930.",
        "Dá uma olhada no total.",
        "O nome aparece aqui.",
        "Aqui em cima fica o título.",
        "Nessa coluna estão os valores.",
        "As you can see, it works.",
        "Now look at the second line.",
        "This chart shows the sales.",
        "It is in the top right corner.",
        "The total is right here.",
        "Como pueden ver, ya está abierto.",
        "Miren esta línea.",
        "En la pantalla aparece el nombre.",
        "En esta columna están los valores.",
    ] {
        assert!(points(text), "{text}");
    }
    for text in [
        "Olá pessoal, eu estou aqui para falar de história.",
        "Olha só, gente, hoje o assunto é outro.",
        "Neste vídeo eu vou contar como tudo começou.",
        "Deixe o seu comentário aqui embaixo e se inscreva.",
        "Se você está vendo este vídeo, bem vindo.",
        "A gente se vê na próxima aula.",
        "Isso aqui eu aprendi com a minha avó.",
        "Até aqui, tudo bem.",
        "O código penal diz outra coisa.",
        "No texto de hoje eu falo de amor.",
        "Hello everyone, I am here to talk about history.",
        "See you in the next lesson.",
        "Hola a todos, aquí empieza la historia.",
    ] {
        assert!(!points(text), "{text}");
    }
    // For the sentence and a little after it, not for the rest of what is said.
    let words = [
        lecture(0.0, 9.0),
        say("como vocês podem ver.", 9.0),
        lecture(12.0, 30.0),
    ]
    .concat();
    let p = project("pt", words, 30.0);
    let plan = speech::plan(&p.takes[0], &TakeAnalysis::default(), &talking());
    assert_eq!(plan.to_see, [TimeRange::new(secs(9.0), secs(12.35))]);
}
#[test]
fn the_camera_goes_straight_from_the_whole_picture_to_the_other_corner() {
    let (mut p, mut t) = lesson();
    p.takes[0].screen = MediaRef::new("screen.mp4");
    p.zooms.clear();
    t.clicks[0] = click(10.0, 0.93, 0.9);
    let o = AutoEditOptions {
        zooms: false,
        ..talking()
    };
    auto_edit(&mut p, &with(Some(hand(t.clicks)), None), &o);
    let mut v: Vec<_> = p
        .camera_spans
        .iter()
        .map(|s| (s.span.start, s.span.end, s.layout))
        .collect();
    v.sort_by_key(|s| s.0);
    let aside = CameraLayout::Corner {
        corner: Corner::BottomLeft,
    };
    let at = |a, b, l| (secs(a), secs(b), l);
    assert_eq!(
        v,
        [
            at(0.0, 8.4, CameraLayout::Full),
            at(8.4, 15.0, aside),
            at(15.0, 35.75, CameraLayout::Full),
            at(42.0, 60.0, CameraLayout::Full),
        ]
    );
}
/// Whatever was recorded, a moment hides nothing that is done, stops in no word and lasts.
#[test]
fn a_moment_never_hides_what_is_done() {
    let mut rng = Rng(5);
    let mut found = 0;
    for round in 0..400 {
        let dur = 30.0 + rng.below(150) as f64;
        let (stops, mut words, mut at) = (rng.below(2) == 0, vec![], rng.below(30) as f64 / 10.0);
        while at < dur - 1.0 {
            let n = rng.below(14) + 1;
            for i in 0..n {
                let end = at + 0.1 + rng.below(50) as f64 / 100.0;
                let last = stops && i + 1 == n;
                words.push(w(if last { "assunto." } else { "assunto" }, at, end.min(dur)));
                at = end + rng.below(10) as f64 / 100.0;
            }
            at += rng.below(25) as f64 / 10.0;
        }
        words.retain(|w| w.end > w.start);
        let last_word = words.last().unwrap().end;

        // What is done, and when exactly.
        let mut t = hand(vec![]);
        let mut a = TakeAnalysis::default();
        let mut seen: Vec<TimeRange> = vec![];
        for _ in 0..rng.below(9) {
            let at = secs(rng.below((dur * 100.0) as u64 - 300) as f64 / 100.0);
            let r = TimeRange::new(at, at + 1 + rng.below(3000) as Us * MS);
            match rng.below(6) {
                0 => t
                    .typing
                    .extend((0..=(r.len() / (200 * MS))).map(|i| at + i * 200 * MS)),
                1 => t.scrolls.push(Scroll { t: at, dy: 1.0 }),
                2 => a.moving.push(r),
                3 => t.cursor.extend((0..=10).map(|i| CursorSample {
                    t: at + r.len() * i / 10,
                    x: 0.2 + 0.06 * i as f32,
                    y: 0.5,
                })),
                _ => t.clicks.push(click(at as f64 / 1e6, 0.4, 0.5)),
            }
            let instant = !matches!(a.moving.last(), Some(m) if *m == r);
            seen.push(if instant { TimeRange::new(at, at + 1) } else { r });
        }
        a.moving.sort_by_key(|r| r.start);
        t.cursor.sort_by_key(|c| c.t);
        a.telemetry = Some(t);
        let mut p = project("pt", words.clone(), dur);
        if rng.below(3) == 0 {
            // Taken out by hand, between two words.
            let gone = words[words.len() / 2].start;
            let on = words[words.len() * 3 / 4].start;
            p.clips = vec![Clip::take("t", 0, gone), Clip::take("t", on, secs(dur))];
        }
        let o = AutoEditOptions {
            cut_silences: rng.below(4) > 0,
            talk_after: secs(3.0 + rng.below(10) as f64),
            ..talking()
        };
        let a = HashMap::from([("t".to_string(), a)]);
        auto_edit(&mut p, &a, &o);
        let map = TimelineMap::new(&p);
        let spans: Vec<TimeRange> = full(&p)
            .iter()
            .map(|(a, b)| TimeRange::new(secs(*a), secs(*b)))
            .collect();
        found += spans.len();
        // At a cut made by hand, and at the end, the picture changes at once.
        let clips = map.segments.chunk_by(|a, b| a.clip == b.clip);
        let ends: Vec<Us> = clips.map(|c| c[c.len() - 1].out.end).collect();
        let shown: Vec<TimeRange> = p
            .camera_spans
            .iter()
            .filter(|s| s.layout == CameraLayout::Full)
            .flat_map(|s| map.resolve(&s.span))
            .collect();
        for m in &shown {
            assert!(m.len() >= MIN_FULL, "round {round}: {m:?}");
            for s in seen.iter().filter(|s| s.start < last_word) {
                // On the timeline, with the time that the picture takes to change.
                let left = map.resolve(&Span::take("t", s.start, s.end));
                let at_once = ends.contains(&m.end);
                let back = TimeRange::new(m.start, m.end + if at_once { 0 } else { 700 * MS });
                // What the cuts left of it may be nothing to speak of.
                let kept: Us = left.iter().map(|l| l.len()).sum();
                let hidden = left.iter().any(|l| l.overlaps(&back)) && kept >= s.len().min(250 * MS);
                assert!(!hidden, "round {round}: {s:?} is under {m:?}");
            }
        }
        for s in shown.windows(2) {
            let apart = s[1].start - s[0].end;
            assert!(
                apart >= 5 * SEC || apart == 0 && ends.contains(&s[0].end),
                "round {round}: {shown:?}"
            );
        }
        for (s, w) in spans.iter().flat_map(|s| words.iter().map(move |w| (s, w))) {
            let inside = |t: Us| w.start < t && t < w.end && t != 0 && t != secs(dur);
            assert!(
                !inside(s.start) && !inside(s.end),
                "round {round}: {s:?} cuts {w:?}"
            );
        }
        let once = p.clone();
        auto_edit(&mut p, &a, &o);
        assert_eq!(p, once, "round {round}");
    }
    assert!(found > 400, "{found}");
}
/// When the camera has the whole picture, on the timeline.
fn alone(p: &Project) -> Vec<TimeRange> {
    let map = TimelineMap::new(p);
    let full = p.camera_spans.iter().filter(|s| s.layout == CameraLayout::Full);
    let v: Vec<_> = full.flat_map(|s| map.resolve(&s.span)).collect();
    merge_ranges(v, 0)
}
#[test]
fn it_does_not_come_and_go_from_one_piece_to_the_next() {
    // Two recordings. In each the hand goes to the button that stops it, right after the last word.
    let mut p = project("pt", lecture(0.0, 60.0), 62.0);
    let mut t = hand(vec![]);
    t.cursor.extend((0..=20).map(|i| CursorSample {
        t: secs(59.9 + 0.05 * i as f64),
        x: 0.5 + 0.02 * i as f32,
        y: 0.5 - 0.02 * i as f32,
    }));
    let mut a = with(Some(t), None);
    a.insert("u".into(), a["t"].clone());
    let second = Take {
        id: "u".into(),
        ..p.takes[0].clone()
    };
    p.clips.push(Clip::take("u", 0, second.duration));
    p.takes.push(second);
    auto_edit(&mut p, &a, &talking());
    assert_eq!(alone(&p), [TimeRange::new(0, TimelineMap::new(&p).duration)]);
    // Nor on both sides of a title between them.
    p.clips.insert(1, Clip::card(Card::default(), secs(3.0)));
    auto_edit(&mut p, &a, &talking());
    let map = TimelineMap::new(&p);
    let title = map.segments.iter().find(|s| s.take.is_none()).unwrap().out;
    let around = [
        TimeRange::new(0, title.start),
        TimeRange::new(title.end, map.duration),
    ];
    assert_eq!(alone(&p), around);

    // Ten seconds taken out by hand, and a click right after or right before them.
    for at in [31.0, 19.0] {
        let mut p = project("pt", lecture(0.0, 60.0), 60.0);
        p.clips = vec![
            Clip::take("t", 0, secs(20.0)),
            Clip::take("t", secs(30.0), secs(60.0)),
        ];
        auto_edit(
            &mut p,
            &with(Some(hand(vec![click(at, 0.4, 0.4)])), None),
            &talking(),
        );
        let [a, b] = alone(&p)[..] else {
            panic!("{:?}", alone(&p))
        };
        assert!(b.start - a.end >= 5 * SEC, "{a:?} {b:?}");
    }
}
#[test]
fn what_is_shown_in_silence_after_the_last_word_is_seen() {
    let edit = |clicks: &[f64]| {
        let mut p = project("pt", lecture(0.0, 42.0), 60.0);
        let t = hand(clicks.iter().map(|t| click(*t, *t as f32 / 60.0, 0.5)).collect());
        auto_edit(&mut p, &with(Some(t), None), &talking());
        full(&p)
    };
    // The hand that goes to the button that stops the recording, and nothing else.
    assert_eq!(edit(&[59.5]), [(0.0, 60.0)]);
    let v = edit(&[45.0, 57.0]);
    assert!(v.len() == 1 && v[0].1 <= 44.0, "{v:?}");
}
#[test]
fn who_keeps_pointing_at_the_screen_is_explaining_it() {
    let words = |at: &[f64]| {
        let mut v = lecture(0.0, 90.0);
        for at in at {
            v.retain(|w| w.end <= secs(*at) || w.start >= secs(at + 3.0));
            v.extend(say("como vocês podem ver.", *at));
        }
        v.sort_by_key(|w| w.start);
        v
    };
    let edit = |at: &[f64]| {
        let mut p = project("pt", words(at), 90.0);
        auto_edit(
            &mut p,
            &with(Some(hand(vec![click(5.0, 0.5, 0.5)])), None),
            &talking(),
        );
        full(&p)
    };
    // Every 12 s: the camera waits for the end of the explanation.
    let v = edit(&[9.0, 21.0, 33.0, 45.0]);
    assert!(v.last().unwrap().0 >= 47.0, "{v:?}");
    assert!(v.iter().all(|(from, to)| *to < 9.0 || *from >= 47.0), "{v:?}");
    // Once, and again much later.
    let v = edit(&[9.0, 69.0]);
    assert!(v.iter().any(|(from, to)| *from < 20.0 && *to > 60.0), "{v:?}");
}
