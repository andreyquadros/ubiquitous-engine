//! Voice detector and Whisper. Runs only inside the worker process.

use crate::plan::{chunks, stretches, Chunk, Stretch, FRAME, RATE};
use crate::words::{unheard, words, Token};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::{Path, PathBuf};
use takeo_core::model::{Transcript, Word};
use whisper_rs::{
    DtwMode, DtwModelPreset, DtwParameters, FullParams, SamplingStrategy, WhisperContext,
    WhisperContextParameters, WhisperState, WhisperVadContext, WhisperVadContextParams,
};

pub(crate) type Result<T, E = String> = std::result::Result<T, E>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Job {
    pub model: PathBuf,
    pub vad: PathBuf,
    /// 16 kHz mono, 32-bit floats, little endian, nothing else in the file.
    pub samples: PathBuf,
    pub lang: Option<String>,
    pub gpu: bool,
    pub threads: usize,
}

pub(crate) fn run(job: &Job, progress: &mut dyn FnMut(f32)) -> Result<Transcript> {
    /// Share of the voice detector in the bar.
    const VAD: f32 = 0.05;
    let mut audio = Audio::open(&job.samples)?;
    let probs = voice(&job.vad, &mut audio, &mut |p| progress(p * VAD))?;
    let total = audio.len;
    let plan = chunks(&stretches(&probs, total), total);
    drop(probs);
    let asked = job.lang.as_deref().and_then(code);
    if plan.is_empty() {
        // Whisper is not even loaded: asked about silence, it answers with sentences of its training.
        return Ok(Transcript {
            lang: asked.unwrap_or("").to_string(),
            words: vec![],
        });
    }

    let ctx = load(&job.model, job.gpu)?;
    let mut state = ctx
        .create_state()
        .map_err(|e| format!("falta de memória ({e})"))?;
    let lang = match asked {
        Some(l) => l,
        None => detect(&mut state, &plan, &mut audio, job.threads)?,
    };
    let mut ear = Ear {
        ctx: &ctx,
        state,
        audio,
        lang,
        threads: job.threads,
    };
    let mut out: Vec<Word> = vec![];
    for (i, c) in plan.iter().enumerate() {
        out.extend(ear.listen(c, prompt(lang))?);
        progress(VAD + (1.0 - VAD) * (i + 1) as f32 / plan.len() as f32);
    }
    Ok(Transcript {
        lang: lang.to_string(),
        words: out,
    })
}

// ----------------------------------------------------------------------------------------------- audio

struct Audio {
    file: File,
    len: usize,
    raw: Vec<u8>,
}
impl Audio {
    fn open(path: &Path) -> Result<Self> {
        let file = File::open(path).map_err(|e| e.to_string())?;
        let len = file.metadata().map_err(|e| e.to_string())?.len() / 4;
        Ok(Self {
            file,
            len: len as usize,
            raw: vec![],
        })
    }
    /// The recording stays on disk: an hour of it does not go through the memory at once.
    fn read(&mut self, r: Range<usize>, out: &mut [f32]) -> Result<()> {
        self.raw.resize(out.len() * 4, 0);
        self.file
            .seek(SeekFrom::Start(r.start as u64 * 4))
            .and_then(|_| self.file.read_exact(&mut self.raw))
            .map_err(|e| format!("não foi possível ler o áudio ({e})"))?;
        for (o, b) in out.iter_mut().zip(self.raw.chunks_exact(4)) {
            *o = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        }
        Ok(())
    }
}

/// Probability of speech of each `FRAME`. On the processor also when there is a GPU: it is cheap, and the GPU path
/// of this model aborts on some drivers.
fn voice(model: &Path, audio: &mut Audio, progress: &mut dyn FnMut(f32)) -> Result<Vec<f32>> {
    /// Frames per block, and those of the previous block that let the detector's memory settle again.
    const BLOCK: usize = 2000;
    const WARM: usize = 64;
    let mut p = WhisperVadContextParams::new();
    p.set_use_gpu(false);
    p.set_n_threads(1);
    let path = model.to_str().ok_or("pasta temporária com nome inválido")?;
    let mut vad = WhisperVadContext::new(path, p).map_err(|e| format!("detector de voz: {e}"))?;
    let frames = audio.len.div_ceil(FRAME);
    let mut out = Vec::with_capacity(frames);
    while out.len() < frames {
        let warm = out.len().min(WARM);
        let start = (out.len() - warm) * FRAME;
        let end = ((out.len() + BLOCK) * FRAME).min(audio.len);
        let mut buf = vec![0.0; end - start];
        audio.read(start..end, &mut buf)?;
        vad.detect_speech(&buf)
            .map_err(|e| format!("detector de voz: {e}"))?;
        let new = vad.probabilities().get(warm..).unwrap_or_default();
        if new.is_empty() {
            return Err("o detector de voz não respondeu".into());
        }
        out.extend_from_slice(new);
        progress(out.len() as f32 / frames as f32);
    }
    Ok(out)
}

// --------------------------------------------------------------------------------------------- whisper

struct Ear<'a> {
    ctx: &'a WhisperContext,
    state: WhisperState,
    audio: Audio,
    lang: &'static str,
    threads: usize,
}
impl Ear<'_> {
    fn hear(&mut self, c: &Chunk, prompt: Option<&str>) -> Result<Vec<Word>> {
        let heard = c.audio(|r, buf| self.audio.read(r, buf))?;
        self.state
            .full(params(self.lang, prompt, self.threads), &heard)
            .map_err(|e| format!("a transcrição falhou ({e})"))?;
        collect(&self.state, self.ctx, c, self.lang)
    }

    /// Whisper jumps over sentences now and then, and always when the same one is said again, which is just what
    /// the search for retakes needs to see. Heard by themselves the phrases come out right. The first answer goes:
    /// its words may have been given the time of a sentence that was jumped over.
    fn listen(&mut self, c: &Chunk, prompt: Option<&str>) -> Result<Vec<Word>> {
        let words = self.hear(c, prompt)?;
        let missing = unheard(&c.speech, &words);
        if missing.is_empty() {
            return Ok(words);
        }
        let together = |a: &Stretch, b: &Stretch| !a.closes || !(missing.contains(a) || missing.contains(b));
        let parts: Vec<_> = c.speech.chunk_by(together).collect();
        if parts.len() == 1 {
            return Ok(words);
        }
        let mut out = vec![];
        for part in parts {
            // Each part has fewer phrases than the whole, so this ends.
            for c in chunks(part, self.audio.len) {
                let words = self.listen(&c, None)?;
                // A cough also gets an answer, but not a confident one.
                let sure = words.iter().map(|w| w.confidence).sum::<f32>() / words.len().max(1) as f32;
                if sure >= 0.5 || !part.iter().any(|s| missing.contains(s)) {
                    out.extend(words);
                }
            }
        }
        Ok(out)
    }
}

fn load(model: &Path, gpu: bool) -> Result<WhisperContext> {
    let preset =
        preset(model).ok_or("o arquivo do modelo de voz está danificado; remova-o e baixe de novo")?;
    let mut p = WhisperContextParameters::default();
    p.use_gpu(gpu);
    // With flash attention there are no attention weights to look at, and word times are silently not computed.
    p.flash_attn(false);
    p.dtw_parameters(DtwParameters {
        mode: DtwMode::ModelPreset { model_preset: preset },
        dtw_mem_size: 128 << 20,
    });
    WhisperContext::new_with_params(model, p).map_err(|e| {
        format!("não foi possível abrir o modelo de voz ({e}); se continuar, remova-o e baixe de novo")
    })
}

/// Which attention heads follow the words depends on the model, which is recognised by its dimensions.
fn preset(model: &Path) -> Option<DtwModelPreset> {
    let mut b = [0u8; 48];
    File::open(model).ok()?.read_exact(&mut b).ok()?;
    let n = |i: usize| i32::from_le_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]]);
    if n(0) != 0x6767_6d6c {
        return None;
    }
    let (vocabulary, width, text_layers) = (n(1), n(3), n(9));
    let v3 = vocabulary == 51866;
    Some(match (width, text_layers) {
        (384, 4) => DtwModelPreset::Tiny,
        (512, 6) => DtwModelPreset::Base,
        (768, 12) => DtwModelPreset::Small,
        (1024, 24) => DtwModelPreset::Medium,
        (1280, 4) if v3 => DtwModelPreset::LargeV3Turbo,
        (1280, 32) if v3 => DtwModelPreset::LargeV3,
        _ => return None,
    })
}

/// Whisper's own code of a BCP 47 language; `None` when it does not know it, and then it is detected.
fn code(lang: &str) -> Option<&'static str> {
    let l = lang.split(['-', '_']).next()?.trim().to_ascii_lowercase();
    let l = match l.as_str() {
        "nb" => "no",
        "fil" => "tl",
        "iw" => "he",
        "in" => "id",
        "cmn" => "zh",
        l if l.is_empty() || l.contains('\0') => return None,
        l => l,
    };
    // Whisper also accepts the English name; its table gives back the code.
    whisper_rs::get_lang_id(l).and_then(whisper_rs::get_lang_str)
}

/// One answer for the whole recording. Deciding again for each piece turns a phrase with foreign words into another
/// language; deciding by the first seconds trusts a "OK, let's go".
fn detect(
    state: &mut WhisperState,
    plan: &[Chunk],
    audio: &mut Audio,
    threads: usize,
) -> Result<&'static str> {
    let mut sum = vec![0f32; whisper_rs::get_lang_max_id() as usize + 1];
    let third = plan.len().div_ceil(3);
    for part in plan.chunks(third) {
        let spoken = |c: &&Chunk| c.speech.iter().map(|s| s.end - s.start).sum::<usize>();
        let Some(c) = part.iter().max_by_key(spoken) else {
            continue;
        };
        let heard = c.audio(|r, buf| audio.read(r, buf))?;
        let fail = |e| format!("a detecção do idioma falhou ({e})");
        state.pcm_to_mel(&heard, threads).map_err(fail)?;
        let (_, probs) = state.lang_detect(0, threads).map_err(fail)?;
        // A piece with more speech knows better.
        let weight = (spoken(&c) as f32 / RATE as f32).min(10.0);
        sum.iter_mut().zip(probs).for_each(|(s, p)| *s += p * weight);
    }
    let best = (0..sum.len())
        .max_by(|a, b| sum[*a].total_cmp(&sum[*b]))
        .unwrap_or(0);
    whisper_rs::get_lang_str(best as i32).ok_or_else(|| "idioma desconhecido".into())
}

/// Whisper tidies up what it hears. Shown a sentence full of hesitations it writes them down, and only what is
/// written down can be cut. English only: in Portuguese every sentence that was tried made it mishear real words
/// ("nenhum" became "nem em um").
fn prompt(lang: &str) -> Option<&'static str> {
    (lang == "en").then_some("Um, uh, so, like, hmm, you know, I mean, uh, yeah.")
}

fn params(lang: &'static str, prompt: Option<&str>, threads: usize) -> FullParams<'static, 'static> {
    let mut p = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    p.set_n_threads(threads as i32);
    p.set_language(Some(lang));
    p.set_translate(false);
    p.set_print_progress(false);
    p.set_print_realtime(false);
    p.set_print_timestamps(false);
    p.set_print_special(false);
    // The rough times, for the tokens without a better one.
    p.set_token_timestamps(true);
    // A sentence repeated by mistake in one window would be repeated in the next ones too.
    p.set_no_context(true);
    // "(música)", "[risos]".
    p.set_suppress_nst(true);
    if let Some(t) = prompt {
        p.set_initial_prompt(t);
    }
    p
}

fn collect(state: &WhisperState, ctx: &WhisperContext, c: &Chunk, lang: &str) -> Result<Vec<Word>> {
    // From here on the vocabulary has marks of time and of control.
    let special = ctx.token_eot();
    let mut raw = vec![];
    for s in state.as_iter() {
        for i in 0..s.n_tokens() {
            let Some(t) = s.get_token(i) else { continue };
            let d = t.token_data();
            if d.id < special {
                raw.push((
                    t.to_bytes().map_err(|e| e.to_string())?.to_vec(),
                    d,
                    s.segment_index(),
                ));
            }
        }
    }
    let tokens: Vec<_> = raw
        .iter()
        .map(|(bytes, d, segment)| Token {
            bytes,
            p: d.p,
            segment: *segment as usize,
            dtw: d.t_dtw,
            t0: d.t0,
            t1: d.t1,
        })
        .collect();
    if tokens.iter().any(|t| t.dtw < 0) {
        eprintln!("some tokens have no precise time");
    }
    Ok(words(&tokens, c, lang))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_as_the_settings_write_them() {
        assert_eq!(code("pt-BR"), Some("pt"));
        assert_eq!(code("EN_us"), Some("en"));
        assert_eq!(code("nb-NO"), Some("no"));
        assert_eq!(code("zh-Hant-TW"), Some("zh"));
        for l in ["", "xx", "tlh", "pt\0", "-", "auto"] {
            assert_eq!(code(l), None, "{l:?}");
        }
    }

    #[test]
    fn a_file_that_is_not_a_model_is_refused_before_whisper_sees_it() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("m.bin");
        for content in [
            &b""[..],
            &[0; 10],
            &[0; 4096],
            b"<html>not a model at all, only a login page</html>",
        ] {
            std::fs::write(&f, content).unwrap();
            assert!(load(&f, false).is_err());
        }
        // Whisper's magic number with absurd sizes.
        let mut b = 0x6767_6d6c_i32.to_le_bytes().to_vec();
        b.resize(4096, 0x7f);
        std::fs::write(&f, b).unwrap();
        assert!(load(&f, false).is_err());
    }

    /// A model made for the build machine would crash on the others.
    #[test]
    #[cfg(target_arch = "x86_64")]
    fn ggml_was_built_for_every_haswell_and_nothing_newer() {
        let info = whisper_rs::print_system_info();
        for has in ["AVX2 = 1", "FMA = 1", "F16C = 1", "BMI2 = 1"] {
            assert!(info.contains(has), "{info}");
        }
        assert!(!info.contains("AVX512") && !info.contains("AVX_VNNI"), "{info}");
    }
}
