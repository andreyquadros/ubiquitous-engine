//! The recording itself, on a thread of its own: the interface may be slow, hidden or busy and nothing is lost.

use super::{clean::clean, remind::Lost, Phase, Shared};
use crate::platform::Platform;
use crate::said::{said, sentence};
use crate::settings::Settings;
use crate::widgets::Tone;
use crossbeam_channel::{Receiver, RecvTimeoutError};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use takeo_capture::{CaptureError, Extra, InkEvent, RecordConfig, Recording, Source};
use takeo_core::model::{MediaRef, Project, Take};
use takeo_core::telemetry::Telemetry;
use takeo_core::time::Us;
use takeo_engine::ProjectDir;

/// `take-3-recording`: while it exists, that recording did not end. One for each, because a project may have lost one
/// and receive another before anybody recovers it.
const MARKER: &str = "-recording";
fn marker(dir: &Path, prefix: &str) -> std::path::PathBuf {
    dir.join(format!("{prefix}{MARKER}"))
}
/// It is in its project: there is nothing left to recover.
fn settled(dir: &Path, prefix: &str) -> std::io::Result<()> {
    takeo_capture::forget_starts(dir, prefix);
    std::fs::remove_file(marker(dir, prefix))
}
/// Prefixes of the recordings of a folder that did not end, the oldest first.
pub fn pending(dir: &Path) -> Vec<String> {
    let mut all: Vec<String> = files(dir)
        .filter_map(|p| Some(p.file_name()?.to_str()?.strip_suffix(MARKER)?.to_owned()))
        .collect();
    all.sort_by_key(|p| (p.len(), p.clone()));
    all
}

pub enum Job {
    Start {
        req: Box<Request>,
        at: Instant,
    },
    Pause,
    Resume,
    Mark,
    Draw(InkEvent),
    /// Turned on in the middle of the recording.
    Add(Extra),
    /// The person pressed a button or a key in one of our windows.
    Press,
    Stop,
    /// Before it starts: gives up. While recording: throws it away.
    Discard,
    /// Throws it away and records the same again, from the countdown.
    Restart,
    /// The program is closing: saves what is running and ends the thread.
    End,
}
/// What a recording has besides the screen.
#[derive(Debug, Clone, Default)]
pub struct Devices {
    pub camera: Option<String>,
    pub mic: Option<String>,
    pub system: bool,
}
impl Devices {
    pub fn add(&mut self, what: Extra) {
        match what {
            Extra::Camera(id) => self.camera = Some(id),
            Extra::Mic(id) => self.mic = Some(id),
            Extra::System => self.system = true,
        }
    }
}
pub struct Request {
    pub source: Source,
    pub fps: u32,
    pub devices: Devices,
    /// Whether what is left out is told.
    pub remind: bool,
    /// Receives the take at its end; without one, a project is created.
    pub project: Option<ProjectDir>,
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
            Job::Start { mut req, at } => {
                let mut begins = (at, None);
                loop {
                    match session(sh, rx, &req, begins) {
                        Next::Again => {
                            // Nobody keeps looking at them during a recording.
                            super::devices(sh);
                            let mut s = sh.state();
                            begins = s.count_down_again();
                            // What was turned on in the middle is there from the beginning.
                            req.devices.clone_from(&s.devices);
                        }
                        Next::Rest => break false,
                        Next::End => break true,
                    }
                    sh.wake();
                }
            }
            Job::End => true,
            _ => false,
        };
        if ended {
            return;
        }
    }
}

/// What the thread does after a session.
enum Next {
    Rest,
    /// The same, from the countdown.
    Again,
    End,
}
/// When the countdown ends, and what is said when it is really recording.
pub type Begins = (Instant, Option<String>);
fn session(sh: &Arc<Shared>, rx: &Receiver<Job>, req: &Request, (at, says): Begins) -> Next {
    sh.stop_listening();
    // The countdown runs here so that it is right even if no window is being drawn.
    loop {
        match rx.recv_deadline(at) {
            Ok(Job::Stop | Job::Discard) => {
                sh.back_to_setup(None);
                return Next::Rest;
            }
            Ok(Job::End) | Err(RecvTimeoutError::Disconnected) => return Next::End,
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout) => break,
        }
    }
    // The recording finds out by itself.
    sh.state().status.missing.clear();
    sh.set_phase(Phase::Starting);
    let started = match begin(sh, req) {
        Ok(s) => s,
        Err(e) => {
            sh.back_to_setup(Some((Tone::Bad, super::explain(&e))));
            return Next::Rest;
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
    if let Some(text) = says {
        // A warning of the start would take its place, and the bar keeps a sign of it.
        sh.set_status(rec.status());
        sh.notice(Tone::Warn, text);
    }

    let mut presses: Vec<Us> = vec![];
    let mut shown = Instant::now() - Duration::from_secs(1);
    let mut lost = Lost::default();
    // What to do instead of keeping it.
    let mut thrown = None;
    let (mut stopped_by, mut next) = (None, Next::Rest);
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
            Ok(Job::Add(what)) => {
                let r = rec.add(what.clone());
                if r.is_err() {
                    sh.state().reminders.asked.retain(|a| a.what != what);
                }
                report(sh, r);
            }
            Ok(Job::Press) => presses.push(rec.status().elapsed),
            Ok(Job::Stop) => break,
            Ok(Job::End) | Err(RecvTimeoutError::Disconnected) => {
                next = Next::End;
                break;
            }
            Ok(Job::Discard) => {
                thrown = Some(Next::Rest);
                break;
            }
            Ok(Job::Restart) => {
                thrown = Some(Next::Again);
                break;
            }
            Ok(Job::Start { .. }) | Err(RecvTimeoutError::Timeout) => {}
        }
        // Drawing sends hundreds of events a second: the numbers of the bar do not need that.
        if shown.elapsed() > Duration::from_millis(80) {
            shown = Instant::now();
            let s = rec.status();
            let failure = s.failure.clone();
            lost.see(&s);
            sh.set_status(s);
            if failure.is_some() {
                stopped_by = failure;
                break;
            }
        }
    }
    if let Some(next) = thrown {
        sh.set_phase(Phase::Clearing);
        drop(rec);
        discard(&dir, &prefix, fresh);
        if matches!(next, Next::Rest) {
            sh.back_to_setup(None);
        }
        return next;
    }
    let most = lost.most(&sh.state());
    let note: Vec<String> = stopped_by
        .iter()
        .map(sentence)
        .chain(most.into_iter().map(Into::into))
        .collect();
    sh.set_phase(Phase::Saving);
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
            // The editor went on working in this project, and saving it, while this was being recorded.
            let project = project.map(|before| match sh.platform.open_project(&dir.dir) {
                Ok(o) => o.project,
                Err(e) => {
                    tracing::warn!("project not read again: {e:#}");
                    before
                }
            });
            // `{:#}` shows the reason too, not only the step that failed.
            sh.platform
                .add_take(&dir, project, take, &req.settings)
                .map_err(|e| said(&e))
        })
        .map(|p| Event::Finished {
            dir: dir.clone(),
            project: Box::new(p),
            note: (!note.is_empty()).then(|| note.join(" ")),
        })
        .unwrap_or_else(|why| Event::Failed {
            dir: dir.clone(),
            why,
        });
    if matches!(event, Event::Finished { .. }) {
        let _ = settled(&dir.dir, &prefix);
    }
    sh.send(event);
    next
}

struct Started {
    dir: ProjectDir,
    /// The one that receives the take.
    project: Option<Project>,
    prefix: String,
    rec: Box<dyn Recording>,
}
fn begin(sh: &Shared, req: &Request) -> Result<Started, CaptureError> {
    let be = |e: anyhow::Error| CaptureError::Backend(said(&e));
    let (dir, project) = match &req.project {
        Some(d) => {
            let o = sh.platform.open_project(&d.dir).map_err(be)?;
            (o.dir, Some(o.project))
        }
        None => (
            sh.platform
                .create_project(&req.settings.projects, &super::take_name())
                .map_err(be)?,
            None,
        ),
    };
    let prefix = next_prefix(&dir.dir);
    sh.free_camera();
    let rec = std::fs::write(marker(&dir.dir, &prefix), "")
        .map_err(CaptureError::from)
        .and_then(|()| {
            sh.platform.start(RecordConfig {
                source: req.source.clone(),
                fps: req.fps,
                camera: req.devices.camera.clone(),
                mic: req.devices.mic.clone(),
                system_audio: req.devices.system,
                mind_system: req.remind,
                dir: dir.dir.clone(),
                prefix: prefix.clone(),
                view: Some(sh.view.clone()),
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
    // Only when it is empty: a folder with something of the person's in it is never removed.
    if whole {
        let _ = std::fs::remove_file(dir.dir.join("project.json"));
        let _ = std::fs::remove_dir(&dir.dir);
    }
}

/// A take from the files that a recording left behind, when it could not close them itself.
fn rescue(dir: &Path, prefix: &str) -> Option<Take> {
    let all = of_take(dir, prefix);
    let file = |what: &str, begins: Option<Us>| {
        all.iter().find_map(|(rest, p)| {
            let full = std::fs::metadata(p).is_ok_and(|m| m.len() > 1024);
            (full && rest.starts_with(what) && !rest.contains(".tmp")).then(|| MediaRef {
                offset: begins.unwrap_or(0),
                ..MediaRef::new(format!("{prefix}-{rest}"))
            })
        })
    };
    // Some may have been turned on in the middle.
    let starts = takeo_capture::starts(dir, prefix);
    // The size says nothing about this one: a short recording has a small one.
    let telemetry = format!("{prefix}-telemetry.json");
    Some(Take {
        screen: file("screen", None)?,
        camera: file("camera", starts.camera),
        mic: file("mic", starts.mic),
        system: file("system", starts.system),
        telemetry: dir.join(&telemetry).is_file().then_some(telemetry),
        camera_gaps: starts.camera_gaps,
        // Read from the file when the take joins a project.
        duration: 0,
        ..Default::default()
    })
}
/// Puts in the project every recording of the folder that did not end, and says what had to be repaired to open it.
/// `None` when no video was left of them.
pub fn recover(
    p: &dyn Platform,
    dir: &ProjectDir,
    settings: &Settings,
) -> anyhow::Result<Option<(Project, Vec<String>)>> {
    // It may have been the second recording of a project.
    let old = match dir.dir.join("project.json").is_file() {
        true => Some(p.open_project(&dir.dir)?),
        false => None,
    };
    let (mut project, notes) = old.map(|o| (o.project, o.notes)).unzip();
    let mut any = false;
    for prefix in pending(&dir.dir) {
        // The program may have ended between saving the project and removing the marker.
        let has = |p: &Project| {
            let start = format!("{prefix}-");
            p.takes.iter().any(|t| t.screen.path.starts_with(&start))
        };
        if project.as_ref().is_some_and(has) {
            any = true;
        } else if let Some(take) = rescue(&dir.dir, &prefix) {
            tidy(dir, &take, &[], settings);
            project = Some(p.add_take(dir, project.take(), take, settings)?);
            any = true;
        }
        settled(&dir.dir, &prefix)?;
    }
    Ok(project.filter(|_| any).map(|p| (p, notes.unwrap_or_default())))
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
    use takeo_core::time::TimeRange;

    #[test]
    fn files_of_another_take_are_never_touched() {
        let t = tempfile::tempdir().unwrap();
        let put = |n: &str| std::fs::write(t.path().join(n), vec![0; 2000]).unwrap();
        for n in [
            "take-1-screen.mp4",
            "take-1-mic.wav",
            "take-10-screen.mp4",
            "logo.png",
            "take-1-recording",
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
    fn a_rescued_take_has_its_drawing_and_everything_in_step() {
        let t = tempfile::tempdir().unwrap();
        for n in ["screen.mp4", "camera.mp4", "mic.wav", "system.wav"] {
            std::fs::write(t.path().join(format!("take-1-{n}")), vec![0; 2000]).unwrap();
        }
        let starts = || {
            let take = rescue(t.path(), "take-1").unwrap();
            [take.camera, take.mic, take.system].map(|m| m.unwrap().offset)
        };
        assert_eq!(rescue(t.path(), "take-1").unwrap().telemetry, None);
        assert_eq!(starts(), [0; 3]);
        // What the capture leaves on the disk while it records.
        std::fs::write(t.path().join("take-1-telemetry.json"), r#"{"marks":[5]}"#).unwrap();
        let take = rescue(t.path(), "take-1").unwrap();
        assert_eq!(take.telemetry.as_deref(), Some("take-1-telemetry.json"));
        let write = |s: &str| std::fs::write(t.path().join("take-1-starts.json"), s).unwrap();
        write(r#"{"camera":1500000,"mic":3605250000,"system":null}"#);
        assert_eq!(starts(), [1_500_000, 3_605_250_000, 0]);
        write(r#"{"camera":1500000,"camera_gaps":[{"start":2000000,"end":9000000}]}"#);
        let gone = rescue(t.path(), "take-1").unwrap().camera_gaps;
        assert_eq!(gone, [TimeRange::new(2_000_000, 9_000_000)]);
        // Of a version that only knew the one of the camera.
        write("1500000");
        assert_eq!(starts(), [1_500_000, 0, 0]);
    }

    #[test]
    fn two_interrupted_recordings_of_a_project_are_both_recovered() {
        let t = tempfile::tempdir().unwrap();
        let dir = ProjectDir { dir: t.path().into() };
        let fake = crate::fake::Fake::default();
        let recover = || recover(&fake, &dir, &Settings::default()).unwrap().map(|r| r.0);
        assert!(recover().is_none());
        for n in [2, 10] {
            std::fs::write(t.path().join(format!("take-{n}-screen.mp4")), vec![0; 5000]).unwrap();
            std::fs::write(marker(t.path(), &format!("take-{n}")), "").unwrap();
            std::fs::write(t.path().join(format!("take-{n}-starts.json")), "{}").unwrap();
        }
        // Of this one nothing was left.
        std::fs::write(marker(t.path(), "take-3"), "").unwrap();
        let screens = |p: &Project| -> Vec<_> { p.takes.iter().map(|t| t.screen.path.clone()).collect() };
        let all = ["take-2-screen.mp4", "take-10-screen.mp4"];
        assert_eq!(screens(&recover().unwrap()), all);
        assert!(pending(t.path()).is_empty());
        let mut left: Vec<_> = files(t.path()).collect();
        left.sort();
        let names = ["project.json", "take-10-screen.mp4", "take-2-screen.mp4"];
        assert_eq!(left, names.map(|n| t.path().join(n)), "nothing to recover");
        // It ended before the marker was removed: the take is not there twice.
        std::fs::write(marker(t.path(), "take-2"), "").unwrap();
        assert_eq!(screens(&recover().unwrap()), all);
        assert!(pending(t.path()).is_empty());
    }
}
