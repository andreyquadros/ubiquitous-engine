//! Cloud transcription. The voice goes up as WAV in pieces under the upload limit, cut where it is quiet, and the
//! words come back with the time of their piece added.

use crate::client::Client;
use crate::http::{Fail, Response};
use crate::json::{clean, text, token};
use crate::{provider, AiError, Result};
use serde_json::Value;
use std::sync::atomic::AtomicBool;
use takeo_core::model::{Transcript, Word};
use takeo_core::time::{Us, MS, SEC};

const RATE: usize = 16_000;
/// Ten minutes of 16-bit mono are 19 MB; the providers accept 25 MB.
const PIECE: usize = 10 * 60 * RATE;
/// How far back to look for a quiet point.
const SEARCH: usize = 60 * RATE;

pub(crate) fn transcribe(
    client: &Client,
    samples: &[f32],
    lang: Option<&str>,
    cancel: &AtomicBool,
) -> Result<Transcript> {
    let Some(default) = provider::speech_model(client.provider) else {
        return Err(AiError::Unsupported(provider::label(client.provider)));
    };
    let model = if client.model.contains("whisper") {
        client.model.as_str()
    } else {
        default
    };
    // `pt-BR` is refused: the services want ISO 639-1.
    let lang: Option<String> = lang
        .map(|l| l.split(['-', '_']).next().unwrap_or("").trim().to_lowercase())
        .filter(|l| (2..=3).contains(&l.len()) && l.chars().all(|c| c.is_ascii_lowercase()));
    let mut out = Transcript {
        lang: lang.clone().unwrap_or_default(),
        words: vec![],
    };
    for r in pieces(samples, PIECE, SEARCH) {
        let piece = &samples[r.clone()];
        // On silence these models invent sentences, and the upload would be paid for nothing.
        if rms(piece) < 1e-4 {
            continue;
        }
        let mut fields = vec![
            ("model", model),
            ("response_format", "verbose_json"),
            ("timestamp_granularities[]", "word"),
            ("timestamp_granularities[]", "segment"),
        ];
        if let Some(l) = &lang {
            fields.push(("language", l));
        }
        let body = multipart(&fields, &wav(piece));
        let req = client.request("/audio/transcriptions", Some(body));
        let v = client
            .http
            .run(&req, cancel, |r: &Response| {
                serde_json::from_slice::<Value>(&r.body)
                    .map_err(|e| Fail::fatal(AiError::BadAnswer(client.http.redact(&e.to_string()))))
            })
            .map_err(|f| f.error)?;
        let offset = r.start as Us * SEC / RATE as Us;
        let length = piece.len() as Us * SEC / RATE as Us;
        let words = read(&v, length)?;
        if out.lang.is_empty() {
            out.lang = code(text(&v, "language"));
        }
        out.words.extend(words.into_iter().map(|w| Word {
            start: w.start + offset,
            end: w.end + offset,
            ..w
        }));
    }
    Ok(out)
}

fn rms(s: &[f32]) -> f32 {
    let sum: f64 = s
        .iter()
        .filter(|v| v.is_finite())
        .map(|v| (*v as f64).powi(2))
        .sum();
    (sum / s.len().max(1) as f64).sqrt() as f32
}

/// Divides at the quietest 300 ms of the last stretch of each piece, so that no word is cut in half.
fn pieces(samples: &[f32], max: usize, search: usize) -> Vec<std::ops::Range<usize>> {
    const WINDOW: usize = RATE * 3 / 10;
    const STEP: usize = RATE / 100;
    let (mut out, mut at) = (vec![], 0);
    while samples.len() - at > max {
        let limit = at + max;
        let from = limit - search.min(max / 2);
        let quiet = (from..limit.saturating_sub(WINDOW).max(from + 1))
            .step_by(STEP)
            .min_by(|a, b| {
                let level = |i: usize| rms(&samples[i..(i + WINDOW).min(limit)]);
                level(*a).total_cmp(&level(*b))
            })
            .map_or(limit, |i| (i + WINDOW / 2).min(limit));
        out.push(at..quiet);
        at = quiet;
    }
    if at < samples.len() {
        out.push(at..samples.len());
    }
    out
}

fn wav(samples: &[f32]) -> Vec<u8> {
    let size = (samples.len() * 2) as u32;
    let mut b = Vec::with_capacity(44 + samples.len() * 2);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + size).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&1u16.to_le_bytes()); // mono
    b.extend_from_slice(&(RATE as u32).to_le_bytes());
    b.extend_from_slice(&(RATE as u32 * 2).to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&size.to_le_bytes());
    for s in samples {
        // `as` turns NaN into 0 and saturates.
        b.extend_from_slice(&((s * 32767.0).round() as i16).to_le_bytes());
    }
    b
}

/// The fields are constants, a model name and a checked language: only the file is arbitrary, and a boundary with a
/// random part cannot appear in it.
fn multipart(fields: &[(&str, &str)], file: &[u8]) -> (String, Vec<u8>) {
    let boundary = takeo_core::model::new_id("takeo-form");
    let mut b = Vec::with_capacity(file.len() + 1024);
    for (k, v) in fields {
        let v = clean(v, 200);
        b.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n").as_bytes(),
        );
    }
    b.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"audio.wav\"\r\n\
             Content-Type: audio/wav\r\n\r\n"
        )
        .as_bytes(),
    );
    b.extend_from_slice(file);
    b.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={boundary}"), b)
}

struct Segment {
    text: String,
    start: Us,
    end: Us,
    noise: bool,
}

/// Words of a `verbose_json` answer, in the time of the piece.
fn read(v: &Value, length: Us) -> Result<Vec<Word>> {
    let time = |v: &Value, k: &str| -> Option<Us> {
        let s = v.get(k)?.as_f64().filter(|s| s.is_finite())?;
        Some(((s.clamp(0.0, 1e6) * SEC as f64).round() as Us).min(length))
    };
    let number = |v: &Value, k: &str| v.get(k).and_then(Value::as_f64).unwrap_or(0.0);
    let list = |k: &str| v.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
    let segments: Vec<Segment> = list("segments")
        .iter()
        .filter_map(|s| {
            Some(Segment {
                text: text(s, "text").to_string(),
                start: time(s, "start")?,
                end: time(s, "end")?,
                // The rule of the original implementation for "there was no speech here".
                noise: number(s, "no_speech_prob") > 0.6 && number(s, "avg_logprob") < -1.0,
            })
        })
        .collect();
    let mut words: Vec<Word> = list("words")
        .iter()
        .filter_map(|w| {
            let t = clean(text(w, "word"), 80);
            (!t.is_empty()).then_some(Word::new(&t, time(w, "start")?, time(w, "end")?))
        })
        .collect();
    if words.is_empty() {
        // Without word times, each segment is divided by the length of its words: good enough for captions.
        words = segments.iter().flat_map(spread).collect();
    }
    let said = clean(text(v, "text"), usize::MAX);
    if words.is_empty() && !token(&said).is_empty() {
        return Err(AiError::BadAnswer("a transcrição veio sem os tempos".into()));
    }
    let spoken: Vec<&str> = if segments.is_empty() {
        said.split_whitespace().collect()
    } else {
        segments.iter().flat_map(|s| s.text.split_whitespace()).collect()
    };
    let mut words = punctuate(words, &spoken);
    words.retain(|w| {
        let m = (w.start + w.end) / 2;
        !segments.iter().any(|s| s.noise && m >= s.start && m < s.end)
    });
    // Times that go back or have no length would break everything that searches by time.
    let mut last = 0;
    for w in &mut words {
        w.start = w.start.max(last).min(length);
        w.end = w.end.max(w.start + 20 * MS);
        last = w.end;
    }
    for s in segments.iter().filter(|s| !s.noise) {
        if let Some(w) = words.iter_mut().rev().find(|w| (w.start + w.end) / 2 < s.end) {
            w.ends_segment = true;
        }
    }
    Ok(words)
}

fn spread(s: &Segment) -> Vec<Word> {
    let words: Vec<&str> = s.text.split_whitespace().collect();
    let total: usize = words.iter().map(|w| w.chars().count()).sum::<usize>().max(1);
    let at = |n: usize| s.start + (s.end - s.start) * n as Us / total as Us;
    let mut done = 0;
    words
        .iter()
        .map(|w| {
            let from = done;
            done += w.chars().count();
            Word {
                confidence: 0.5,
                ..Word::new(&clean(w, 80), at(from), at(done))
            }
        })
        .collect()
}

/// The list of words comes without punctuation and the text comes without times. Walks both and gives each word
/// the way it is written in the text; what does not match keeps its own.
fn punctuate(words: Vec<Word>, spoken: &[&str]) -> Vec<Word> {
    let spoken: Vec<(&str, String)> = spoken
        .iter()
        .map(|s| (*s, token(s)))
        .filter(|s| !s.1.is_empty())
        .collect();
    let mut out: Vec<Word> = Vec::with_capacity(words.len());
    let (mut i, mut j) = (0, 0);
    while i < words.len() {
        // "guarda-chuva" and "4.5" are one word in the text and may be several in the list.
        let hit = (j..(j + 8).min(spoken.len())).find_map(|k| {
            let mut joined = String::new();
            (i..(i + 5).min(words.len())).find_map(|e| {
                joined.push_str(&token(&words[e].text));
                (joined == spoken[k].1).then_some((k, e))
            })
        });
        match hit {
            Some((k, e)) => {
                out.push(Word {
                    text: clean(spoken[k].0, 80),
                    end: words[e].end,
                    ..words[i].clone()
                });
                (i, j) = (e + 1, k + 1);
            }
            None => {
                out.push(words[i].clone());
                i += 1;
            }
        }
    }
    out
}

/// OpenAI answers with the English name of the language.
fn code(name: &str) -> String {
    let n = name.trim().to_lowercase();
    let known = [
        ("portuguese", "pt"),
        ("english", "en"),
        ("spanish", "es"),
        ("french", "fr"),
        ("german", "de"),
        ("italian", "it"),
        ("dutch", "nl"),
        ("polish", "pl"),
        ("russian", "ru"),
        ("ukrainian", "uk"),
        ("turkish", "tr"),
        ("japanese", "ja"),
        ("korean", "ko"),
        ("chinese", "zh"),
        ("arabic", "ar"),
        ("hindi", "hi"),
        ("catalan", "ca"),
        ("galician", "gl"),
        ("romanian", "ro"),
        ("swedish", "sv"),
        ("norwegian", "no"),
        ("danish", "da"),
        ("finnish", "fi"),
        ("greek", "el"),
        ("czech", "cs"),
        ("hungarian", "hu"),
        ("hebrew", "he"),
        ("indonesian", "id"),
        ("vietnamese", "vi"),
        ("thai", "th"),
    ];
    match known.iter().find(|k| k.0 == n) {
        Some(k) => k.1.into(),
        None if n.len() == 2 => n,
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pieces_are_joined_at_silence_and_cover_everything() {
        let mut s = vec![0.5f32; RATE * 25];
        // Quiet from 8.0 s to 8.5 s.
        s[RATE * 8..RATE * 8 + RATE / 2].fill(0.0);
        let p = pieces(&s, RATE * 10, RATE * 4);
        assert_eq!(p.first().unwrap().start, 0);
        assert_eq!(p.last().unwrap().end, s.len());
        assert!(p.windows(2).all(|w| w[0].end == w[1].start));
        assert!(p.iter().all(|r| !r.is_empty() && r.len() <= RATE * 10));
        assert!((RATE * 8..RATE * 8 + RATE / 2).contains(&p[0].end), "{:?}", p[0]);
        assert_eq!(pieces(&s[..100], RATE * 10, RATE), vec![0..100]);
        assert!(pieces(&[], RATE, RATE).is_empty());
    }
    #[test]
    fn a_piece_fits_the_upload_limit() {
        const { assert!(44 + PIECE * 2 + 4096 < 25_000_000) };
    }
    #[test]
    fn wav_header_and_hostile_samples() {
        let b = wav(&[0.0, 1.0, -9.0, f32::NAN]);
        assert_eq!(b.len(), 52);
        assert_eq!(&b[..4], b"RIFF");
        assert_eq!(u32::from_le_bytes([b[4], b[5], b[6], b[7]]), 44);
        assert_eq!(&b[46..48], &32767i16.to_le_bytes());
        assert_eq!(&b[48..50], &i16::MIN.to_le_bytes());
        assert_eq!(&b[50..52], &[0, 0]);
    }
    #[test]
    fn words_get_the_punctuation_of_the_text() {
        let v = json!({
            "language": "portuguese",
            "text": "Olá, abra o guarda-chuva. Versão 4.5!",
            "words": [
                {"word": "Olá", "start": 0.0, "end": 0.4}, {"word": "abra", "start": 0.5, "end": 0.8},
                {"word": "ahn", "start": 0.8, "end": 0.9},
                {"word": "o", "start": 0.9, "end": 1.0}, {"word": "guarda", "start": 1.0, "end": 1.3},
                {"word": "chuva", "start": 1.3, "end": 1.6}, {"word": "Versão", "start": 2.0, "end": 2.3},
                {"word": "4", "start": 2.3, "end": 2.4}, {"word": "5", "start": 2.4, "end": 2.6},
            ],
            "segments": [
                {"start": 0.0, "end": 1.6, "text": " Olá, abra o guarda-chuva.", "no_speech_prob": 0.01, "avg_logprob": -0.2},
                {"start": 2.0, "end": 2.6, "text": " Versão 4.5!", "no_speech_prob": 0.01, "avg_logprob": -0.2},
            ],
        });
        let w = read(&v, 3 * SEC).unwrap();
        let t: Vec<&str> = w.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(t, ["Olá,", "abra", "ahn", "o", "guarda-chuva.", "Versão", "4.5!"]);
        assert_eq!((w[4].start, w[4].end), (SEC, 1600 * MS));
        let ends: Vec<bool> = w.iter().map(|w| w.ends_segment).collect();
        assert_eq!(ends, [false, false, false, false, true, false, true]);
    }
    #[test]
    fn broken_times_noise_and_missing_words() {
        let v = json!({"text": "a b c", "words": [
            {"word": "a", "start": 1.0, "end": 0.5}, {"word": "b", "start": 0.2, "end": 0.3},
            {"word": "c", "start": 99.0, "end": 1e300}, {"word": "d"}, {"word": 3, "start": 1, "end": 2},
        ]});
        let w = read(&v, 2 * SEC).unwrap();
        assert_eq!(w.len(), 3);
        assert!(w.iter().all(|w| w.end > w.start));
        assert!(w.windows(2).all(|w| w[1].start >= w[0].end));
        // Invented over silence.
        let v = json!({"text": "Legendas por Fulano", "segments": [
            {"start": 0.0, "end": 2.0, "text": "Legendas por Fulano", "no_speech_prob": 0.9, "avg_logprob": -1.4}]});
        assert!(read(&v, 2 * SEC).unwrap().is_empty());
        // Only segments: the times are shared out.
        let v = json!({"text": "um dois", "segments": [{"start": 1.0, "end": 2.0, "text": " um dois"}]});
        let w = read(&v, 2 * SEC).unwrap();
        assert_eq!((w.len(), w[0].start, w[1].end), (2, SEC, 2 * SEC));
        assert!(read(&json!({"text": "sem tempos"}), SEC).is_err());
        assert!(read(&json!({}), SEC).unwrap().is_empty());
    }
}
