//! The recording itself, on a thread of its own: the interface may be slow, hidden or busy and nothing is lost.

use super::{clean::clean, Phase, Shared};
use crate::settings::Settings;
use crate::widgets::Tone;
use crossbeam_channel::{Receiver, RecvTimeoutError};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use takeo_capture::{CaptureError, InkEvent, RecordConfig, Recording, Source};
use takeo_core::model::{MediaRef, Project, Take};
use takeo_core::telemetry::Telemetry;
use takeo_core::time::Us;
use takeo_engine::ProjectDir;

/// While it exists, the folder has a recording that did not end.
pub const MARKER: &str = "recording.json";

pub enum Job {
    Start {
        req: Box<Request>,
        at: Instant,
    },
    Pause,
    Resume,
    Mark,
    Draw(InkEvent),
    /// The person pressed something in one of our windows.
    Press,
    Stop,
    /// Before it starts: gives up. While recording: throws it away.
    Discard,
    /// The program is closing: saves what is running and ends the thread.
    End,
}
pub struct Request {
    pub source: Source,
    pub fps: u32,
    pub camera: Option<String>,
    pub mic: Option<String>,
    pub system_audio: bool,
    /// Receives the take at its end; without one, a project is created.
    pub project: Option<ProjectDir>,
    pub name: String,
    pub settings: Settings,
}
pub enum Event {
    Finished {
        dir: ProjectDir,
        project: Box<Project>,
        /// What went wrong without losing the recording, ready to show.
        note: Option<String>,
    },
    /// The recording is on the disk but could not become a project.
    Failed { dir: ProjectDir, why: String },
}

pub fn run(sh: &Arc<Shared>, rx: &Receiver<Job>) {
    while let Ok(job) = rx.recv() {
        let ended = match job {
            Job::Start { req, at } => session(sh, rx, *req, at),
            Job::End => true,
            _ => false,
        };
        if ended {
            return;
        }
    }
}

/// True when the thread must end.
fn session(sh: &Arc<Shared>, rx: &Receiver<Job>, req: Request, at: Instant) -> bool {
    // The countdown runs here so that it is right even if no window is being drawn.
    loop {
        match rx.recv_deadline(at) {
            Ok(Job::Stop | Job::Discard) => {
                sh.back_to_setup(None);
                return false;
            }
            Ok(Job::End) | Err(RecvTimeoutError::Disconnected) => return true,
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout) => break,
        }
    }
    sh.set_phase(Phase::Starting);
    let started = match begin(sh, &req) {
        Ok(s) => s,
        Err(e) => {
            sh.back_to_setup(Some((Tone::Bad, super::explain(&e))));
            return false;
        }
    };
    let Started {
        dir,
        project,
        prefix,
        mut rec,
    } = started;
    let fresh = project.is_none();
    sh.set_phase(Phase::Recording);

    let mut presses: Vec<Us> = vec![];
    let mut shown = Instant::now() - Duration::from_secs(1);
    let (mut keep, mut stopped_by, mut end) = (true, None, false);
    loop {
        match rx.recv_timeout(Duration::from_millis(80)) {
            Ok(j @ (Job::Pause | Job::Resume)) => {
                let pause = matches!(j, Job::Pause);
                report(sh, if pause { rec.pause() } else { rec.resume() });
                // A status from just before may have put the button back.
                sh.set_status(rec.status());
            }
            Ok(Job::Mark) => rec.mark(),
            Ok(Job::Draw(e)) => rec.draw(e),
            Ok(Job::Press) => presses.push(rec.status().elapsed),
            Ok(Job::Stop) => break,
            Ok(Job::End) | Err(RecvTimeoutError::Disconnected) => {
                end = true;
                break;
            }
            Ok(Job::Discard) => {
                keep = false;
                break;
            }
            Ok(Job::Start { .. }) | Err(RecvTimeoutError::Timeout) => {}
        }
        // Drawing sends hundreds of events a second: the numbers of the bar do not need that.
        if shown.elapsed() > Duration::from_millis(80) {
            shown = Instant::now();
            let s = rec.status();
            let failure = s.failure.clone();
            sh.set_status(s);
            if failure.is_some() {
                stopped_by = failure;
                break;
            }
        }
    }
    sh.set_phase(Phase::Saving);
    if !keep {
        drop(rec);
        discard(&dir, &prefix, fresh);
        sh.back_to_setup(None);
        return false;
    }
    // What is still on the screen now is in the video until its last moment.
    rec.draw(InkEvent::Clear);
    let take = rec.stop().map_err(|e| super::explain(&e)).or_else(|why| {
        rescue(&dir.dir, &prefix)
            .ok_or(why)
            .inspect(|_| tracing::warn!("take rescued"))
    });
    let event = take
        .and_then(|take| {
            tidy(&dir, &take, &presses, &req.settings);
            // `{:#}` shows the reason too, not only the step that failed.
            sh.platform
                .add_take(&dir, project, take, &req.settings)
                .map_err(|e| format!("{e:#}"))
        })
        .map(|p| Event::Finished {
            dir: dir.clone(),
            project: Box::new(p),
            note: stopped_by,
        })
        .unwrap_or_else(|why| Event::Failed {
            dir: dir.clone(),
            why,
        });
    if matches!(event, Event::Finished { .. }) {
        let _ = std::fs::remove_file(dir.dir.join(MARKER));
    }
    sh.send(event);
    end
}

struct Started {
    dir: ProjectDir,
    /// The one that receives the take.
    project: Option<Project>,
    prefix: String,
    rec: Box<dyn Recording>,
}
fn begin(sh: &Shared, req: &Request) -> Result<Started, CaptureError> {
    let be = |e: anyhow::Error| CaptureError::Backend(format!("{e:#}"));
    let (dir, project) = match &req.project {
        Some(d) => {
            let (d, p) = sh.platform.open_project(&d.dir).map_err(be)?;
            (d, Some(p))
        }
        None => (
            sh.platform
                .create_project(&req.settings.projects, &req.name)
                .map_err(be)?,
            None,
        ),
    };
    let prefix = next_prefix(&dir.dir);
    let mark = serde_json::json!({ "prefix": prefix, "name": req.name });
    let rec = std::fs::write(dir.dir.join(MARKER), mark.to_string())
        .map_err(CaptureError::from)
        .and_then(|()| {
            sh.platform.start(RecordConfig {
                source: req.source.clone(),
                fps: req.fps,
                camera: req.camera.clone(),
                mic: req.mic.clone(),
                system_audio: req.system_audio,
                dir: dir.dir.clone(),
                prefix: prefix.clone(),
            })
        });
    match rec {
        Ok(rec) => Ok(Started {
            dir,
            project,
            prefix,
            rec,
        }),
        Err(e) => {
            // Nothing was recorded: no empty project is left behind.
            discard(&dir, &prefix, project.is_none());
            Err(e)
        }
    }
}

fn report(sh: &Shared, r: Result<(), CaptureError>) {
    if let Err(e) = r {
        sh.notice(Tone::Warn, super::explain(&e));
    }
}

/// `take-3`: never the one of a file that exists, even if its recording was lost.
fn next_prefix(dir: &Path) -> String {
    let used: Vec<String> = files(dir)
        .filter_map(|p| Some(p.file_name()?.to_str()?.to_owned()))
        .collect();
    (1..)
        .map(|n| format!("take-{n}"))
        .find(|p| !used.iter().any(|u| u.starts_with(&format!("{p}-"))))
        .unwrap_or_default()
}
fn files(dir: &Path) -> impl Iterator<Item = std::path::PathBuf> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
}
fn of_take(dir: &Path, prefix: &str) -> Vec<(String, std::path::PathBuf)> {
    let start = format!("{prefix}-");
    files(dir)
        .filter_map(|p| {
            let name = p.file_name()?.to_str()?;
            Some((name.strip_prefix(&start)?.to_owned(), p.clone()))
        })
        .collect()
}
fn discard(dir: &ProjectDir, prefix: &str, whole: bool) {
    for (_, f) in of_take(&dir.dir, prefix) {
        let _ = std::fs::remove_file(f);
    }
    let _ = std::fs::remove_file(dir.dir.join(MARKER));
    // Only when it is empty: a folder with something of the person's in it is never removed.
    if whole {
        let _ = std::fs::remove_file(dir.dir.join("project.json"));
        let _ = std::fs::remove_dir(&dir.dir);
    }
}

/// A take from the files that a recording left behind, when it could not close them itself.
fn rescue(dir: &Path, prefix: &str) -> Option<Take> {
    let all = of_take(dir, prefix);
    let file = |what: &str| {
        all.iter().find_map(|(rest, p)| {
            let full = std::fs::metadata(p).is_ok_and(|m| m.len() > 1024);
            (full && rest.starts_with(what) && !rest.contains(".tmp"))
                .then(|| MediaRef::new(format!("{prefix}-{rest}")))
        })
    };
    // The size says nothing about this one: a short recording has a small one.
    let telemetry = format!("{prefix}-telemetry.json");
    Some(Take {
        screen: file("screen")?,
        camera: file("camera").map(|m| MediaRef {
            offset: takeo_capture::camera_offset(dir, prefix).unwrap_or(0),
            ..m
        }),
        mic: file("mic"),
        system: file("system"),
        telemetry: dir.join(&telemetry).is_file().then_some(telemetry),
        // Read from the file when the take joins a project.
        duration: 0,
        ..Default::default()
    })
}
/// The take of a folder that still has the marker of an unfinished recording.
pub fn recover(dir: &ProjectDir) -> Option<Take> {
    let m: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.dir.join(MARKER)).ok()?).ok()?;
    let prefix = m.get("prefix")?.as_str()?;
    (!prefix.contains(['/', '\\'])).then(|| rescue(&dir.dir, prefix))?
}

/// Rewrites the telemetry without our own clicks and shortcuts. If it cannot, the take stays as it was.
fn tidy(dir: &ProjectDir, take: &Take, presses: &[Us], s: &Settings) {
    let Some(rel) = &take.telemetry else { return };
    let file = dir.dir.join(rel);
    let r = std::fs::read(&file)
        .map_err(anyhow::Error::from)
        .and_then(|b| Ok(serde_json::from_slice::<Telemetry>(&b)?))
        .and_then(|mut t| {
            clean(&mut t, presses, &s.shortcuts.recorded());
            let tmp = file.with_extension("tmp");
            std::fs::write(&tmp, serde_json::to_vec(&t)?)?;
            Ok(std::fs::rename(&tmp, &file)?)
        });
    if let Err(e) = r {
        tracing::warn!("telemetry left as recorded: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_of_another_take_are_never_touched() {
        let t = tempfile::tempdir().unwrap();
        let put = |n: &str| std::fs::write(t.path().join(n), vec![0; 2000]).unwrap();
        for n in [
            "take-1-screen.mp4",
            "take-1-mic.wav",
            "take-10-screen.mp4",
            "logo.png",
            MARKER,
        ] {
            put(n);
        }
        assert_eq!(next_prefix(t.path()), "take-2");
        let take = rescue(t.path(), "take-1").unwrap();
        assert_eq!(take.screen.path, "take-1-screen.mp4");
        assert_eq!(take.mic.unwrap().path, "take-1-mic.wav");
        assert!(take.camera.is_none() && take.telemetry.is_none());
        assert!(rescue(t.path(), "take-3").is_none());

        let dir = ProjectDir { dir: t.path().into() };
        discard(&dir, "take-1", true);
        let mut left: Vec<_> = files(t.path())
            .map(|p| p.file_name().unwrap().to_str().unwrap().to_owned())
            .collect();
        left.sort();
        assert_eq!(left, ["logo.png", "take-10-screen.mp4"]);
    }

    #[test]
    fn a_rescued_take_has_its_drawing_and_a_camera_in_step() {
        let t = tempfile::tempdir().unwrap();
        for n in ["take-1-screen.mp4", "take-1-camera.mp4"] {
            std::fs::write(t.path().join(n), vec![0; 2000]).unwrap();
        }
        let take = rescue(t.path(), "take-1").unwrap();
        assert_eq!((take.telemetry, take.camera.unwrap().offset), (None, 0));
        // What the capture leaves on the disk while it records.
        std::fs::write(t.path().join("take-1-telemetry.json"), r#"{"marks":[5]}"#).unwrap();
        std::fs::write(t.path().join("take-1-starts.json"), "1500000").unwrap();
        let take = rescue(t.path(), "take-1").unwrap();
        assert_eq!(take.telemetry.as_deref(), Some("take-1-telemetry.json"));
        assert_eq!(take.camera.unwrap().offset, 1_500_000);
    }

    #[test]
    fn a_marker_from_elsewhere_cannot_leave_the_folder() {
        let t = tempfile::tempdir().unwrap();
        let dir = ProjectDir { dir: t.path().into() };
        for m in [
            "{",
            "{}",
            r#"{"prefix":"../x"}"#,
            r#"{"prefix":3}"#,
            r#"{"prefix":"take-1"}"#,
        ] {
            std::fs::write(t.path().join(MARKER), m).unwrap();
            assert!(recover(&dir).is_none(), "{m}");
        }
        std::fs::write(t.path().join("take-1-screen.mp4"), vec![0; 5000]).unwrap();
        assert!(recover(&dir).is_some());
    }
}
