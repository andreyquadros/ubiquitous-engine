//! From a raw recording to a finished video with one click.

use crate::project::label;
use crate::{sound_cache, Error, ProjectDir, Result};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use takeo_ai::{Ai, AiConfig, AiError, DirectorOptions};
use takeo_core::autoedit::{self, AutoEditOptions, AutoEditReport, TakeAnalysis};
use takeo_core::model::*;
use takeo_core::ops;
use takeo_core::telemetry::Telemetry;
use takeo_core::time::Us;
use takeo_core::timeline::TimelineMap;
use takeo_media::audio::{self, AudioSource};
use takeo_media::MediaError;
use takeo_speech::SpeechError;

#[derive(Debug, Clone, PartialEq, Default)]
pub enum Transcriber {
    #[default]
    Off,
    /// Model id of `takeo-speech`.
    Local(String),
    /// OpenAI or Groq, with the key in the config.
    Cloud(AiConfig),
}
#[derive(Debug, Clone, Default)]
pub struct AutoRequest {
    pub options: AutoEditOptions,
    pub transcriber: Transcriber,
    pub lang: Option<String>,
    /// `None` skips the AI director; the video still comes out edited.
    pub ai: Option<(AiConfig, DirectorOptions)>,
    pub models_dir: PathBuf,
    /// Take that was added to a project that already has its edit: only it is edited, without the director, and the
    /// rest stays as it is.
    pub only: Option<Id>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Analyzing,
    Transcribing,
    Editing,
    Directing,
}
#[derive(Debug, Clone, PartialEq)]
pub struct AutoOutcome {
    pub project: Project,
    pub report: AutoEditReport,
    /// What the director says it did; empty without it.
    pub summary: String,
    /// Steps that failed without stopping the others (no key, no connection...), ready to show.
    pub warnings: Vec<String>,
}

/// Transcribes, edits and (with a key) directs. Never fails because of the AI or the transcription: those
/// become warnings. The only errors are being cancelled ([`Error::Cancelled`]) and a project without recordings.
///
/// A take that already has a transcript keeps it, corrections included; clear it to transcribe again.
pub fn auto_edit(
    dir: &ProjectDir,
    p: &Project,
    req: &AutoRequest,
    progress: &mut dyn FnMut(Stage, f32),
    cancel: &AtomicBool,
) -> Result<AutoOutcome> {
    let mut p = p.clone();
    let mut warnings: Vec<String> = vec![];
    let used: Vec<usize> = (0..p.takes.len())
        .filter(|i| p.clips.iter().any(|c| c.take_id() == Some(&p.takes[*i].id)))
        .filter(|i| req.only.as_ref().is_none_or(|t| *t == p.takes[*i].id))
        .collect();
    if used.is_empty() {
        anyhow::bail!("o projeto não tem nenhuma gravação para editar");
    }
    let stop = || match cancel.load(Ordering::Relaxed) {
        true => Err(Error::Cancelled),
        false => Ok(()),
    };

    progress(Stage::Analyzing, 0.0);
    let telemetry: HashMap<Id, Telemetry> =
        dir.telemetry(&p, &mut |w| warnings.push(w)).into_iter().collect();
    let mut analyses: HashMap<Id, TakeAnalysis> = HashMap::new();
    let mut voices: Vec<Option<(Box<dyn AudioSource>, Us)>> = vec![];
    for (n, i) in used.iter().enumerate() {
        stop()?;
        let t = &p.takes[*i];
        let mut analysis = TakeAnalysis {
            telemetry: telemetry.get(&t.id).cloned(),
            ..Default::default()
        };
        let mut measure = |m: &MediaRef, voice: bool| -> Result<_, Error> {
            let r = open_sound(dir, &m.path, cancel).and_then(|mut s| {
                let levels = audio::levels_track(&mut *s, voice, cancel)?;
                Ok((s, levels))
            });
            match r {
                Ok(r) => Ok(Some(r)),
                Err(MediaError::Cancelled) => Err(Error::Cancelled),
                Err(e) => {
                    warnings.push(format!("O som de “{}” não pôde ser analisado: {e}.", label(t)));
                    Ok(None)
                }
            }
        };
        let mut voice = None;
        if let Some(m) = voice_track(t) {
            if let Some((s, levels)) = measure(m, true)? {
                analysis.levels = Some(levels);
                voice = Some((s, m.offset));
            }
        }
        // What will not be heard in the video needs no room in it.
        if let Some(m) = t.system.as_ref().filter(|_| p.audio.system_volume > 0.0) {
            analysis.system = measure(m, false)?.map(|(_, levels)| levels);
        }
        voices.push(voice);
        analyses.insert(t.id.clone(), analysis);
        progress(Stage::Analyzing, (n + 1) as f32 / used.len() as f32);
    }

    let todo: Vec<(usize, Box<dyn AudioSource>, Us)> = used
        .iter()
        .zip(voices)
        .filter(|(i, _)| p.takes[**i].transcript.is_none())
        .filter_map(|(i, v)| v.map(|(s, offset)| (*i, s, offset)))
        .collect();
    if req.transcriber != Transcriber::Off && !todo.is_empty() {
        progress(Stage::Transcribing, 0.0);
        let count = todo.len() as f32;
        for (n, (i, mut sound, offset)) in todo.into_iter().enumerate() {
            stop()?;
            let samples = match audio::speech_16k(&mut *sound, cancel) {
                Ok(s) => s,
                Err(MediaError::Cancelled) => return Err(Error::Cancelled.into()),
                Err(e) => {
                    warnings.push(format!(
                        "O som de “{}” não pôde ser lido: {e}.",
                        label(&p.takes[i])
                    ));
                    continue;
                }
            };
            let words = transcribe(
                req,
                &samples,
                &mut |k| progress(Stage::Transcribing, (n as f32 + k.clamp(0.0, 1.0)) / count),
                cancel,
            )?;
            match words {
                Ok(t) => p.takes[i].transcript = Some(on_take(t, offset, p.takes[i].duration)),
                Err(why) => {
                    warnings.push(why);
                    // The same thing would happen to the others.
                    break;
                }
            }
        }
        progress(Stage::Transcribing, 1.0);
    }

    stop()?;
    progress(Stage::Editing, 0.0);
    let mut report = match &req.only {
        Some(take) => autoedit::edit_added(&mut p, take, &analyses, &req.options),
        None => autoedit::auto_edit(&mut p, &analyses, &req.options),
    };
    warnings.append(&mut report.warnings.clone());
    ops::repair(&mut p);
    progress(Stage::Editing, 1.0);

    let mut summary = String::new();
    if let Some((config, options)) = req.ai.as_ref().filter(|_| req.only.is_none()) {
        stop()?;
        progress(Stage::Directing, 0.0);
        let ai = Ai::new(config.clone());
        match ai.direct_with(&p, &report, &telemetry, options, &mut ops::apply_ai, cancel) {
            Ok(d) => {
                for r in &d.rejected {
                    tracing::info!("the director's proposal was refused: {r}");
                }
                let mut directed = p.clone();
                let mut lost = 0;
                for op in &d.ops {
                    if let Err(e) = ops::apply_ai(&mut directed, op) {
                        tracing::warn!(error = %e, ?op, "an edit of the director does not apply");
                        lost += 1;
                    }
                }
                if lost > 0 {
                    warnings.push(format!(
                        "{lost} sugestões da IA não couberam na edição e ficaram de fora."
                    ));
                }
                p = directed;
                summary = d.summary;
                report.edited = recorded_time(&p);
                report.zooms = p.zooms.iter().filter(|z| z.origin != Origin::Manual).count();
            }
            Err(AiError::Cancelled) => return Err(Error::Cancelled.into()),
            Err(e) => warnings.push(format!("A IA não participou da edição: {e}.")),
        }
        progress(Stage::Directing, 1.0);
    }
    stop()?;
    Ok(AutoOutcome {
        project: p,
        report,
        summary,
        warnings,
    })
}

/// Time of the video that shows recordings; cards do not count.
fn recorded_time(p: &Project) -> Us {
    TimelineMap::new(p)
        .segments
        .iter()
        .filter(|s| s.take.is_some())
        .map(|s| s.out.len())
        .sum()
}

/// Where the person's voice is: the microphone or, in an imported video, its own sound. What the computer was
/// playing is not the person speaking.
fn voice_track(t: &Take) -> Option<&MediaRef> {
    t.mic
        .as_ref()
        .or_else(|| Some(&t.screen).filter(|s| s.has_audio))
        .or_else(|| t.camera.as_ref().filter(|c| c.has_audio))
}
fn open_sound(dir: &ProjectDir, path: &str, cancel: &AtomicBool) -> Result<Box<dyn AudioSource>, MediaError> {
    audio::open(&dir.resolve(path), Some(&sound_cache(dir, path)), cancel)
}

/// The outer error is being cancelled; the inner one, what to tell the person.
fn transcribe(
    req: &AutoRequest,
    samples: &[f32],
    progress: &mut dyn FnMut(f32),
    cancel: &AtomicBool,
) -> Result<Result<Transcript, String>, Error> {
    let lang = req.lang.as_deref().map(str::trim).filter(|l| !l.is_empty());
    match &req.transcriber {
        Transcriber::Off => Ok(Err(String::new())),
        Transcriber::Local(id) => {
            let Some(model) = takeo_speech::installed(&req.models_dir, id) else {
                return Ok(Err(
                    "Sem legendas: o modelo de voz ainda não foi baixado. Baixe-o nas configurações e refaça a edição."
                        .into(),
                ));
            };
            match takeo_speech::transcribe(&model, samples, lang, progress, cancel) {
                Ok(t) => Ok(Ok(t)),
                Err(SpeechError::Cancelled) => Err(Error::Cancelled),
                Err(e) => Ok(Err(format!("Sem legendas: a transcrição falhou ({e})."))),
            }
        }
        Transcriber::Cloud(config) => match Ai::new(config.clone()).transcribe(samples, lang, cancel) {
            Ok(t) => Ok(Ok(t)),
            Err(AiError::Cancelled) => Err(Error::Cancelled),
            Err(e) => Ok(Err(format!("Sem legendas: a transcrição na nuvem falhou ({e})."))),
        },
    }
}

/// From the time of the sound file to take time, without what falls outside.
fn on_take(mut t: Transcript, offset: Us, duration: Us) -> Transcript {
    t.words.retain_mut(|w| {
        w.start = (w.start + offset).clamp(0, duration);
        w.end = (w.end + offset).clamp(0, duration);
        w.end > w.start
    });
    t.words.sort_by_key(|w| w.start);
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    use takeo_core::time::{MS, SEC};

    #[test]
    fn words_move_from_the_microphone_to_the_take() {
        let heard = Transcript {
            lang: "pt".into(),
            words: vec![
                Word::new("antes", 0, 100 * MS),
                Word::new("oi", 300 * MS, 700 * MS),
                Word::new("fim", 9 * SEC, 11 * SEC),
            ],
        };
        let on = |offset: Us, duration: Us| -> Vec<(String, Us, Us)> {
            let t = on_take(heard.clone(), offset, duration);
            t.words.into_iter().map(|w| (w.text, w.start, w.end)).collect()
        };
        assert_eq!(
            on(-200 * MS, 10 * SEC),
            [
                ("oi".into(), 100 * MS, 500 * MS),
                ("fim".into(), 8800 * MS, 10 * SEC)
            ]
        );
        // Turned on after five minutes, and stopped with the recording in the middle of the last word.
        let late = 300 * SEC;
        assert_eq!(
            on(late, late + 10 * SEC),
            [
                ("antes".into(), late, late + 100 * MS),
                ("oi".into(), late + 300 * MS, late + 700 * MS),
                ("fim".into(), late + 9 * SEC, late + 10 * SEC)
            ]
        );
    }
    #[test]
    fn the_voice_is_not_what_the_computer_plays() {
        let mut t = Take {
            system: Some(MediaRef::new("sistema.wav")),
            screen: MediaRef::new("tela.mp4"),
            ..Default::default()
        };
        assert!(voice_track(&t).is_none());
        t.screen.has_audio = true;
        assert_eq!(voice_track(&t).unwrap().path, "tela.mp4");
        t.mic = Some(MediaRef::new("voz.wav"));
        assert_eq!(voice_track(&t).unwrap().path, "voz.wav");
    }
}
