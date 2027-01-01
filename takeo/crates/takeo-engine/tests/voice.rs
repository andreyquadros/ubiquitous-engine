//! From the sound of a voice to its animated main points: a voice of this computer reads a text, the recogniser of the
//! app writes it down and the automatic edit chooses. This program is its own worker, hence the `main` of its own.
//!
//! Needs a model, like the test of the same name in `takeo-speech`: `TAKEO_SPEECH_MODELS` names a folder with
//! `ggml-base-q5_1.bin`, and with `TAKEO_SPEECH_DOWNLOAD=1` it is downloaded there first. Without it, or without a
//! voice for a language that the recogniser understands, there is nothing to test, and the program says so. In
//! `TAKEO_SPEECH_VOICES="pt en"` go the languages that have to be tested here.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::Instant;
use takeo_core::model::*;
use takeo_core::time::{TimeRange, Us, MS, SEC};
use takeo_engine::{auto_edit, finish_recording, AutoRequest, NewProject, ProjectDir, Transcriber};
use takeo_media::audio::{self, RATE};
use takeo_media::{create_encoder, EncoderConfig, Nv12Frame, VideoCodec};

const MODEL: &str = "base-q5_1";
/// Between two sentences.
const PAUSE: Us = 900 * MS;

/// What is read, and which of the sentences somebody editing would put on the screen, with the lines to be seen there.
struct Talk {
    lang: &'static str,
    said: &'static [&'static str],
    shown: [(usize, HighlightLook, &'static [&'static str]); 3],
}
const TALKS: &[Talk] = &[
    Talk {
        lang: "pt",
        said: &[
            "Oi, gente! Hoje eu vou mostrar o nosso relatório de vendas.",
            "O prazo de entrega era de 30 dias e agora é de 2 dias.",
            "Esse gráfico se atualiza sozinho, então ninguém precisa mexer em nada.",
            "Quem é da equipe abre o mesmo link e vê a mesma coisa.",
            "O resultado foi muito bom: as vendas cresceram 38% em três meses.",
            "Antes a gente fazia tudo na mão, copiando de um lugar para o outro.",
            "Quando vinha alguma mudança, era preciso começar de novo.",
            "Para fazer igual, são três passos: abrir o relatório, escolher o período e conferir os números.",
            "Se aparecer alguma dúvida, pode me chamar.",
        ],
        shown: [
            (1, HighlightLook::Compare, &["30 dias", "2 dias"]),
            (4, HighlightLook::Number, &["38%"]),
            (
                7,
                HighlightLook::List,
                &["Abrir o relatório", "Escolher o período", "Conferir os números"],
            ),
        ],
    },
    Talk {
        lang: "en",
        said: &[
            "Hi everyone! Today I want to show you our sales report.",
            "The delivery time was 30 days and now it is 2 days.",
            "This chart updates itself, so nobody has to touch anything.",
            "Everyone on the team opens the same link and sees the same thing.",
            "The result was very good: our sales increased 38% in three months.",
            "Before that we did everything by hand, copying from one place to another.",
            "Whenever something changed, we had to start again.",
            "To do the same, there are three steps: open the report, choose the period and check the numbers.",
            "If you have any questions, just ask me.",
        ],
        shown: [
            (1, HighlightLook::Compare, &["30 days", "2 days"]),
            (4, HighlightLook::Number, &["38%"]),
            (
                7,
                HighlightLook::List,
                &["Open the report", "Choose the period", "Check the numbers"],
            ),
        ],
    },
    Talk {
        lang: "es",
        said: &[
            "¡Hola a todos! Hoy les voy a mostrar nuestro informe de ventas.",
            "El plazo de entrega era de 30 días y ahora es de 2 días.",
            "Este gráfico se actualiza solo, así que nadie tiene que tocar nada.",
            "Todo el equipo abre el mismo enlace y ve lo mismo.",
            "El resultado fue muy bueno: las ventas crecieron un 38% en tres meses.",
            "Antes hacíamos todo a mano, copiando de un lugar a otro.",
            "Cuando había algún cambio, teníamos que empezar de nuevo.",
            "Para hacer lo mismo, son tres pasos: abrir el informe, elegir la fecha y revisar los números.",
            "Si aparece alguna duda, me pueden llamar.",
        ],
        shown: [
            (1, HighlightLook::Compare, &["30 días", "2 días"]),
            (4, HighlightLook::Number, &["38%"]),
            (
                7,
                HighlightLook::List,
                &["Abrir el informe", "Elegir la fecha", "Revisar los números"],
            ),
        ],
    },
];

fn main() {
    if let Some(code) = takeo_speech::worker_main(std::env::args_os()) {
        std::process::exit(code);
    }
    // `cargo test -- --list` and filters of other test programs.
    if std::env::args().skip(1).any(|a| a == "--list") {
        return;
    }
    let Some(models) = std::env::var_os("TAKEO_SPEECH_MODELS").map(PathBuf::from) else {
        println!("voice: SKIPPED, TAKEO_SPEECH_MODELS is not set");
        return;
    };
    if std::env::var_os("TAKEO_SPEECH_DOWNLOAD").is_some_and(|v| v == "1") {
        takeo_speech::download(&models, MODEL, &mut |_, _| {}, &AtomicBool::new(false)).expect("the model");
    }
    if takeo_speech::installed(&models, MODEL).is_none() {
        println!("voice: SKIPPED, {MODEL} is not in {}", models.display());
        return;
    }
    let needed = std::env::var("TAKEO_SPEECH_VOICES").unwrap_or_default();
    let mut wrong = vec![];
    for talk in TALKS {
        let start = Instant::now();
        println!("voice::{}", talk.lang);
        match main_points(talk, &models) {
            Err(why) => {
                println!("voice::{}: SKIPPED, {why}", talk.lang);
                if needed.split_whitespace().any(|l| l == talk.lang) {
                    wrong.push(format!("{}: {why}", talk.lang));
                }
            }
            Ok(e) if e.is_empty() => println!("voice::{}: ok ({:.1?})", talk.lang, start.elapsed()),
            Ok(e) => wrong.push(format!("{}: {}", talk.lang, e.join("; "))),
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// What is wrong with the main points of a talk, or why nothing can be said about them here.
fn main_points(talk: &Talk, models: &Path) -> Result<Vec<String>, &'static str> {
    let tmp = tempfile::tempdir().unwrap();
    let dir = ProjectDir::create(tmp.path(), "Voz").unwrap();
    let (mut sound, mut places) = (vec![], vec![]);
    let silence = |t: Us| vec![0f32; audio::us_to_frames(t) as usize * 2];
    sound.extend(silence(SEC));
    for (i, line) in talk.said.iter().enumerate() {
        let to = tmp.path().join(format!("{i}.wav"));
        speak(talk.lang, line, &to).ok_or("this computer has no voice for it")?;
        let from = sound.len();
        sound.extend(takeo_media::decode_audio(&to).unwrap());
        let time = |n: usize| audio::frames_to_us(n as i64 / 2);
        places.push(TimeRange::new(time(from), time(sound.len())));
        sound.extend(silence(PAUSE));
    }
    audio::write_wav(&dir.resolve("take-1-mic.wav"), &sound).unwrap();
    let duration = sound.len() as i64 / 2 * SEC / RATE as i64;
    still(&dir.resolve("take-1-screen.mp4"), duration);
    let take = Take {
        id: "t1".into(),
        screen: MediaRef::new("take-1-screen.mp4"),
        mic: Some(MediaRef::new("take-1-mic.wav")),
        duration,
        ..Default::default()
    };
    let p = finish_recording(&dir, None, take, &NewProject::default()).unwrap();
    let request = AutoRequest {
        transcriber: Transcriber::Local(MODEL.into()),
        models_dir: models.into(),
        ..Default::default()
    };
    let done = auto_edit(&dir, &p, &request, &mut |_, _| {}, &AtomicBool::new(false)).unwrap();
    assert_eq!(done.warnings, [""; 0]);

    // Nobody's words: they are above. What a real recogniser makes of them is worth reading when this fails.
    let heard = done.project.takes[0].transcript.as_ref().unwrap();
    println!("voice::{}: heard as {:?}", talk.lang, heard.lang);
    let mut line = String::new();
    for w in &heard.words {
        line += &format!("{} [{} {:.2}] ", w.text, w.start / MS, w.confidence);
        if w.ends_segment {
            println!("  {}", std::mem::take(&mut line));
        }
    }
    println!("  {line}");
    let all: Vec<(Us, &Highlight)> = done
        .project
        .overlays
        .iter()
        .filter_map(|o| match &o.kind {
            OverlayKind::Highlight(h) => Some((o.span.start, h)),
            _ => None,
        })
        .collect();
    for (at, h) in &all {
        println!(
            "  shown at {}: {:?} {:?} {:?} {:?}",
            at / MS,
            h.look,
            h.kicker,
            h.text,
            h.detail
        );
    }
    let told = words(&talk.said.join(" "));
    let got: Vec<String> = heard.words.iter().flat_map(|w| words(&w.text)).collect();
    let right = told.iter().filter(|w| got.contains(w)).count();
    println!("  understood: {right} words of {}", told.len());
    if right * 10 < told.len() * 9 {
        return Err("the recogniser does not understand this voice");
    }

    let mut wrong = vec![];
    if heard.lang != talk.lang {
        wrong.push(format!("the language is {:?}", heard.lang));
    }
    let mut good = 0;
    // It comes a moment before the words, and the words are heard where they were put.
    let at = |i: usize, t: &Us| (places[i].start - SEC..places[i].end).contains(t);
    for (i, look, lines) in &talk.shown {
        let said = talk.said[*i];
        let there = places[*i].start - 300 * MS..places[*i].end;
        let there: Vec<&Word> = (heard.words.iter())
            .filter(|w| there.contains(&w.start))
            .collect();
        let got: Vec<String> = there.iter().flat_map(|w| words(&w.text)).collect();
        // A word that a recogniser doubts takes its main point away, as it should.
        let clear = got == words(said) && there.iter().all(|w| w.confidence >= 0.5);
        let Some((_, h)) = all.iter().find(|(t, _)| at(*i, t)) else {
            match clear {
                true => wrong.push(format!("heard well and not shown: {said:?}")),
                false => println!("  not shown, for it was not heard well: {said:?}"),
            }
            continue;
        };
        let same = |(a, b): (&str, &&str)| words(a) == words(b);
        if h.look == *look && h.text.lines().count() == lines.len() && h.text.lines().zip(*lines).all(same) {
            good += 1;
        } else if clear {
            wrong.push(format!("heard well and shown as {:?}: {said:?}", h.text));
        } else {
            println!("  shown as {:?}, for it was not heard well: {said:?}", h.text);
        }
        // What was said, or was heard in its place with certainty. Never another number.
        let number = |w: &String| w.contains(|c: char| c.is_ascii_digit());
        let sure = |w: &String| {
            let mut sure = there.iter().filter(|t| t.confidence >= 0.5);
            sure.any(|t| words(&t.text).contains(w))
        };
        for w in words(&[&*h.kicker, &h.text, &h.detail].join(" ")) {
            if !words(said).contains(&w) && (number(&w) || !sure(&w)) {
                wrong.push(format!(
                    "nobody said {w:?}: {:?} {:?} {:?}",
                    h.kicker, h.text, h.detail
                ));
            }
        }
    }
    println!("  shown as they should be: {good} of {}", talk.shown.len());
    // With one word in ten heard wrong, each of them can have one.
    if good == 0 && right * 20 >= told.len() * 19 {
        wrong.push("no main point is shown as it should be".into());
    }
    for (_, h) in all.iter().filter(|(t, _)| !talk.shown.iter().any(|s| at(s.0, t))) {
        wrong.push(format!("shown and no main point: {:?}", h.text));
    }
    Ok(wrong)
}

/// The words of a text, without what surrounds them. "Três passos" is heard as "3 passos" too.
fn words(text: &str) -> Vec<String> {
    let text = plain(text);
    let parts = text.split(|c: char| !c.is_alphanumeric() && c != '%');
    let figure = |w| match w {
        "tres" | "three" => "3",
        "dois" | "dos" | "two" => "2",
        w => w,
    };
    let parts = parts.filter(|w| !w.is_empty()).map(figure);
    parts.map(str::to_string).collect()
}
/// Without accents: a recogniser writes "relatorio" too, and in Spanish "periodo" is as right as "período".
fn plain(text: &str) -> String {
    let bare = |c| match c {
        'á' | 'â' | 'ã' => 'a',
        'é' | 'ê' => 'e',
        'í' => 'i',
        'ó' | 'ô' | 'õ' => 'o',
        'ú' => 'u',
        c => c,
    };
    text.to_lowercase().chars().map(bare).collect()
}

/// Grey, small and with few pictures: only the sound matters.
fn still(path: &Path, length: Us) {
    const SIZE: (u32, u32) = (320, 180);
    const FPS: i64 = 5;
    let n = (SIZE.0 * SIZE.1) as usize;
    let grey = Nv12Frame {
        width: SIZE.0,
        height: SIZE.1,
        pts: 0,
        y: vec![110; n],
        y_stride: SIZE.0,
        uv: vec![128; n / 2],
        uv_stride: SIZE.0,
        color: Default::default(),
    };
    let mut enc = create_encoder(&EncoderConfig {
        path: path.into(),
        width: SIZE.0,
        height: SIZE.1,
        fps: FPS as u32,
        codec: VideoCodec::H264,
        bitrate: 200_000,
        audio: false,
    })
    .unwrap();
    for i in 0..length * FPS / SEC {
        let pts = i * SEC / FPS;
        enc.push_video(&Nv12Frame { pts, ..grey.clone() }).unwrap();
    }
    enc.finish().unwrap();
}

/// `text` read aloud into `to`, or `None` without a voice for the language. A voice that is there and fails is not the
/// same as none.
#[cfg(target_os = "macos")]
fn speak(lang: &str, text: &str, to: &Path) -> Option<()> {
    // The good ones first; the others with a country in the name are voices of the nineties.
    const VOICES: [(&str, &[&str]); 3] = [
        ("pt", &["Luciana", "Joana"]),
        ("en", &["Samantha", "Daniel"]),
        ("es", &["Paulina", "Mónica"]),
    ];
    let known = Command::new("say").args(["-v", "?"]).output().unwrap();
    assert!(known.status.success(), "{known:?}");
    let known = String::from_utf8_lossy(&known.stdout).into_owned();
    let has = |v: &&&str| known.lines().any(|l| l.split_whitespace().next() == Some(v));
    let Some(voice) = VOICES.iter().find(|v| v.0 == lang)?.1.iter().find(has) else {
        println!("{known}");
        return None;
    };
    let form = ["--file-format=WAVE", "--data-format=LEI16@22050", "-o"];
    let mut say = Command::new("say");
    let made = say.args(["-v", voice]).args(form).arg(to).arg(text).status();
    assert!(made.unwrap().success(), "{voice}: {text}");
    Some(())
}
#[cfg(target_os = "windows")]
fn speak(lang: &str, text: &str, to: &Path) -> Option<()> {
    /// Of the script, when there is no voice.
    const NONE: i32 = 3;
    // Everything through the environment: nothing to quote.
    const READ: &str = "
        $ErrorActionPreference = 'Stop'
        Add-Type -AssemblyName System.Speech
        $s = New-Object System.Speech.Synthesis.SpeechSynthesizer
        $all = $s.GetInstalledVoices() | % { $_.VoiceInfo }
        $v = $all | ? { $_.Culture.TwoLetterISOLanguageName -eq $env:SAY_LANG }
        if (!$v) { $all | % { Write-Host $_.Name $_.Culture }; exit 3 }
        $s.SelectVoice(@($v)[0].Name)
        $s.SetOutputToWaveFile($env:SAY_TO)
        $s.Speak($env:SAY_TEXT)
        $s.Dispose()";
    let made = Command::new("powershell")
        .args(["-NoProfile", "-Command", READ])
        .env("SAY_LANG", lang)
        .env("SAY_TO", to)
        .env("SAY_TEXT", text)
        .status()
        .unwrap();
    assert!(made.success() || made.code() == Some(NONE), "{made}: {text}");
    made.success().then_some(())
}
#[cfg(target_os = "linux")]
fn speak(lang: &str, text: &str, to: &Path) -> Option<()> {
    if lang != "en" {
        return None;
    }
    // Of its voices, the one of which the recogniser is surest.
    let mut flite = Command::new("flite");
    let made = flite.args(["-voice", "awb", "-t", text, "-o"]).arg(to).status();
    // Not installed.
    let made = made.ok()?;
    assert!(made.success(), "{made}: {text}");
    Some(())
}
