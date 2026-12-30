//! From a raw recording to a finished video with one click.

use crate::project::label;
use crate::{camera, sound_cache, Error, ProjectDir, Result};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;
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
    let unwritten = |t: &Take| t.transcript.is_none() && voice_track(t).is_some();
    let transcribing = req.transcriber != Transcriber::Off && used.iter().any(|i| unwritten(&p.takes[*i]));
    let filmed = used.iter().any(|i| p.takes[*i].camera.is_some());
    // Looking at the pictures takes minutes and the sounds a moment. With a transcription it is done meanwhile.
    let sounds = if filmed && !transcribing { 0.1 } else { 1.0 };
    let mut analyses: HashMap<Id, TakeAnalysis> = HashMap::new();
    let mut todo: Vec<(usize, Voice)> = vec![];
    for (n, i) in used.iter().enumerate() {
        stop()?;
        let t = &p.takes[*i];
        let told = &mut |k: f32| progress(Stage::Analyzing, sounds * (n as f32 + k) / used.len() as f32);
        let (mut analysis, voice) = listen(dir, &p, t, true, told, &mut warnings, cancel)?;
        analysis.telemetry = telemetry.get(&t.id).cloned();
        analyses.insert(t.id.clone(), analysis);
        if transcribing && t.transcript.is_none() {
            todo.extend(voice.map(|v| (*i, v)));
        }
        progress(Stage::Analyzing, sounds * (n + 1) as f32 / used.len() as f32);
    }

    let seen = AtomicU32::new(0);
    let look = &mut |k: f32| seen.store(k.to_bits(), Ordering::Relaxed);
    let looked = || f32::from_bits(seen.load(Ordering::Relaxed));
    let (words, seen) = std::thread::scope(|s| {
        let eyes = s.spawn(|| camera::watch(dir, &p, &analyses, &req.options, look, cancel));
        // Both have to end: what is shown is the one that is further behind.
        let words = write_down(
            req,
            &p,
            todo,
            &mut |k| progress(Stage::Transcribing, k.min(looked())),
            &mut warnings,
            cancel,
        )?;
        while !eyes.is_finished() {
            match transcribing {
                true => progress(Stage::Transcribing, looked()),
                false => progress(Stage::Analyzing, sounds + (1.0 - sounds) * looked()),
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let seen = eyes.join().unwrap_or_else(|_| {
            tracing::error!("looking at the pictures panicked");
            Ok(Default::default())
        });
        Ok::<_, Error>((words, seen?))
    })?;
    for (i, t) in words {
        p.takes[i].transcript = Some(t);
    }
    for t in &mut p.takes {
        if let Some(faces) = seen.faces.get(&t.id) {
            t.faces = Some(faces.clone());
        }
    }
    for (id, moving) in seen.moving {
        analyses.entry(id).or_default().moving = moving;
    }
    warnings.extend(seen.warnings);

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
        let options = allowed(options, &req.options);
        match ai.direct_with(&p, &report, &telemetry, &options, &mut ops::apply_ai, cancel) {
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
                let full = |s: &&CameraSpan| s.origin != Origin::Manual && s.layout == CameraLayout::Full;
                report.camera = p.camera_spans.iter().filter(full).count();
                let ours =
                    |o: &&Overlay| o.origin != Origin::Manual && matches!(o.kind, OverlayKind::Highlight(_));
                report.highlights = p.overlays.iter().filter(ours).count();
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

/// The voice of a take, with its `MediaRef::offset`.
type Voice = (Box<dyn AudioSource>, Us);

/// What the sounds of a take tell, and the voice itself to be transcribed; without `voice` only what the computer
/// played.
pub(crate) fn listen(
    dir: &ProjectDir,
    p: &Project,
    t: &Take,
    voice: bool,
    progress: &mut dyn FnMut(f32),
    warnings: &mut Vec<String>,
    cancel: &AtomicBool,
) -> Result<(TakeAnalysis, Option<Voice>), Error> {
    let mut measure = |m: &MediaRef, voice: bool, told: &mut dyn FnMut(f32)| -> Result<_, Error> {
        let r = open_sound(dir, &m.path, cancel).and_then(|mut s| {
            let levels = audio::levels_track(&mut *s, voice, told, cancel)?;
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
    let mut analysis = TakeAnalysis::default();
    let mut said = None;
    let spoken = voice_track(t).filter(|_| voice);
    // What will not be heard in the video needs no room in it.
    let played = t.system.as_ref().filter(|_| p.audio.system_volume > 0.0);
    // Looking for a voice takes ten times as long as the level alone.
    let first = match (spoken, played) {
        (Some(_), Some(_)) => 0.9,
        (Some(_), None) => 1.0,
        _ => 0.0,
    };
    if let Some(m) = spoken {
        if let Some((s, levels)) = measure(m, true, &mut |k| progress(first * k))? {
            analysis.levels = Some(levels);
            said = Some((s, m.offset));
        }
    }
    if let Some(m) = played {
        let told = &mut |k| progress(first + (1.0 - first) * k);
        analysis.system = measure(m, false, told)?.map(|(_, levels)| levels);
    }
    Ok((analysis, said))
}

/// The words of these takes, given by their place in the project. What fails is a warning.
fn write_down(
    req: &AutoRequest,
    p: &Project,
    todo: Vec<(usize, Voice)>,
    progress: &mut dyn FnMut(f32),
    warnings: &mut Vec<String>,
    cancel: &AtomicBool,
) -> Result<Vec<(usize, Transcript)>, Error> {
    let mut out = vec![];
    let count = todo.len() as f32;
    for (n, (i, (mut sound, offset))) in todo.into_iter().enumerate() {
        progress(n as f32 / count);
        let take = &p.takes[i];
        let samples = match audio::speech_16k(&mut *sound, cancel) {
            Ok(s) => s,
            Err(MediaError::Cancelled) => return Err(Error::Cancelled),
            Err(e) => {
                warnings.push(format!("O som de “{}” não pôde ser lido: {e}.", label(take)));
                continue;
            }
        };
        let words = transcribe(
            req,
            &samples,
            &mut |k| progress((n as f32 + k.clamp(0.0, 1.0)) / count),
            cancel,
        )?;
        match words {
            Ok(t) => out.push((i, on_take(t, offset, take.duration))),
            Err(why) => {
                warnings.push(why);
                // The same thing would happen to the others.
                break;
            }
        }
    }
    Ok(out)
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
                    "Sem legendas nem destaques animados no que ainda não foi transcrito: o modelo de voz ainda não foi baixado. Baixe-o nas configurações e refaça a edição."
                        .into(),
                ));
            };
            match takeo_speech::transcribe(&model, samples, lang, progress, cancel) {
                Ok(t) => Ok(Ok(t)),
                Err(SpeechError::Cancelled) => Err(Error::Cancelled),
                Err(e) => Ok(Err(format!(
                    "Sem legendas nem destaques animados no que ainda não foi transcrito: a transcrição falhou ({e})."
                ))),
            }
        }
        Transcriber::Cloud(config) => match Ai::new(config.clone()).transcribe(samples, lang, cancel) {
            Ok(t) => Ok(Ok(t)),
            Err(AiError::Cancelled) => Err(Error::Cancelled),
            Err(e) => Ok(Err(format!(
                "Sem legendas nem destaques animados no que ainda não foi transcrito: a transcrição na nuvem falhou ({e})."
            ))),
        },
    }
}

/// What the person switched off in the automatic edit is off for the model that reviews it too.
fn allowed(director: &DirectorOptions, edit: &AutoEditOptions) -> DirectorOptions {
    DirectorOptions {
        titles: director.titles && edit.opening_card,
        zooms: director.zooms && edit.zooms,
        highlights: director.highlights && edit.highlights,
        ..director.clone()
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
    fn the_model_does_nothing_that_was_switched_off() {
        let all = DirectorOptions {
            instructions: "mais dinâmico".into(),
            ..Default::default()
        };
        let edit = AutoEditOptions::default();
        assert_eq!(allowed(&all, &edit), all);
        type Off = (fn(&mut AutoEditOptions), fn(&mut DirectorOptions));
        let each: [Off; 3] = [
            (|e| e.zooms = false, |d| d.zooms = false),
            (|e| e.highlights = false, |d| d.highlights = false),
            (|e| e.opening_card = false, |d| d.titles = false),
        ];
        for (off, seen) in each {
            let (mut edit, mut wanted) = (edit.clone(), all.clone());
            off(&mut edit);
            seen(&mut wanted);
            assert_eq!(allowed(&all, &edit), wanted);
            // And what the model was not allowed to do is not allowed by the edit.
            assert_eq!(allowed(&wanted, &AutoEditOptions::default()), wanted);
        }
    }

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
