//! The change of version, across programs that do not run at the same time: the old one, its helper and the new one.
//! What each has to tell the next is in a file.

use crate::{file_name, system, Error, Result, Version};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fs::{self, TryLockError};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};
use std::time::{Duration, Instant};

const PLAN: &str = "plan.json";
const FAILED: &str = "failed.json";
/// Held by the helper while it works.
const HELPER: &str = "helper.lock";
/// Held by a new version from its first start on, for the helper of the old one to see that it lives: the system lets
/// go of it when a program ends, however it ends. Its name can never change either.
const ALIVE: &str = "alive.lock";
const FINISH: &str = "--finish-update";
const UNDO: &str = "--undo-update";
/// Longest wait for the first sign of the new version. The system may look at a program that it has never seen
/// before letting it start.
const PATIENCE: Duration = Duration::from_secs(120);

/// Written by the old version and read by the new one: what is here may grow, but never change its name.
#[derive(Serialize, Deserialize)]
pub(crate) struct Plan {
    /// The new version.
    pub version: Version,
    /// The program in its place: the bundle on the Mac, the folder of the installation on Windows.
    pub app: PathBuf,
    /// The folder of the version that is not in its place.
    pub room: PathBuf,
    relaunch: bool,
    /// The new version has already started once.
    begun: bool,
}
impl Plan {
    fn read(dir: &Path) -> Option<Self> {
        serde_json::from_slice(&fs::read(dir.join(PLAN)).ok()?).ok()
    }
    fn write(&self, dir: &Path) -> std::io::Result<()> {
        fs::write(dir.join(PLAN), serde_json::to_vec(self)?)
    }
}

/// A version that did not work on this computer: better to wait for the next one than to try it every day.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Failed {
    pub version: Version,
    pub why: String,
    /// See [`Error::needs_the_person`]. Then the version itself may be good.
    pub needs_the_person: bool,
    /// Only the first time that it is asked.
    pub new: bool,
}
pub fn failed(dir: &Path) -> Option<Failed> {
    let f: Failed = serde_json::from_slice(&fs::read(dir.join(FAILED)).ok()?).ok()?;
    if f.new {
        let seen = Failed {
            new: false,
            ..f.clone()
        };
        keep(dir, &seen);
    }
    Some(f)
}
pub(crate) fn note(dir: &Path, version: Version, e: &Error, new: bool) {
    let failed = Failed {
        version,
        why: e.to_string(),
        needs_the_person: e.needs_the_person(),
        new,
    };
    keep(dir, &failed);
}
fn keep(dir: &Path, f: &Failed) {
    let r = serde_json::to_vec(f).map_err(Into::into);
    if let Err(e) = r.and_then(|text| fs::write(dir.join(FAILED), text)) {
        tracing::warn!("note of a failed update: {e}");
    }
}

/// The helper works when this is gone. To wait for the end of the program, never drop it.
#[must_use]
pub struct Waiting(#[allow(dead_code)] Option<ChildStdin>);

fn helper(program: &Path, option: &str, dir: &Path) -> Result<Waiting> {
    let mut c = Command::new(program);
    c.arg(option)
        .arg(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // When a program of the Mac ends, the system also ends what is left of its group.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut c, 0);
    Ok(Waiting(c.spawn()?.stdin.take()))
}

pub(crate) fn start(
    dir: &Path,
    version: Version,
    app: PathBuf,
    room: PathBuf,
    relaunch: bool,
) -> Result<Waiting> {
    let program = system::current(&app, &room);
    let plan = Plan {
        version,
        app,
        room,
        relaunch,
        begun: false,
    };
    plan.write(dir)?;
    helper(&program, FINISH, dir).inspect_err(|_| drop(fs::remove_file(dir.join(PLAN))))
}

/// The helper. `None` when the program was started for anything else.
pub fn worker_main(args: impl IntoIterator<Item = OsString>) -> Option<i32> {
    let mut args = args.into_iter().skip(1);
    let undo = match args.next()?.to_str()? {
        FINISH => false,
        UNDO => true,
        _ => return None,
    };
    let dir = PathBuf::from(args.next()?);
    let at_work = lock(&dir, HELPER);
    // The system closes the other end when the program that started this one is really gone.
    let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
    let Some(mut plan) = Plan::read(&dir) else {
        return Some(1);
    };
    let r = match undo {
        true => Err(Error::Silent),
        false => finish(&plan, &dir),
    };
    let Err(why) = r else {
        return Some(0);
    };
    if system::back(&plan).is_err() {
        // Nothing is thrown away: the next start tries again.
        if undo {
            // This one has to open something as well, and what there is may work now.
            plan.begun = false;
            let _ = plan.write(&dir);
            drop(at_work);
            let _ = system::open(&plan.app).spawn();
        }
        return Some(1);
    }
    let open = undo || wants_to_open(&dir);
    note(&dir, plan.version, &why, true);
    let _ = fs::remove_file(dir.join(PLAN));
    let _ = fs::remove_file(dir.join(file_name(plan.version)));
    let _ = fs::remove_dir_all(&plan.room);
    if open {
        let _ = system::open(&plan.app).spawn();
    }
    Some(1)
}

fn finish(plan: &Plan, dir: &Path) -> Result<()> {
    system::put(plan, &dir.join(file_name(plan.version)))?;
    if !wants_to_open(dir) {
        return Ok(());
    }
    // On the Mac this is another program, which opens Takeo and leaves: what it says and when it ends proves nothing.
    let _ = system::open(&plan.app).spawn();
    let start = Instant::now();
    // The new version removes the plan when it has a window.
    while dir.join(PLAN).exists() {
        let over = match Plan::read(dir).is_some_and(|p| p.begun) {
            // Nobody holds it any more.
            true => matches!(lock(dir, ALIVE), Ok((_, Ok(())))),
            false => start.elapsed() > PATIENCE,
        };
        if over {
            return Err(Error::Silent);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Ok(())
}

/// Asked again at the end: the person may have opened the program while the helper was at work.
fn wants_to_open(dir: &Path) -> bool {
    Plan::read(dir).is_some_and(|p| p.relaunch)
}

/// The file has to be kept for as long as the lock is needed.
fn lock(dir: &Path, name: &str) -> std::io::Result<(fs::File, Result<(), TryLockError>)> {
    // Not emptied: on Windows that is refused while someone holds it.
    let mut open = fs::OpenOptions::new();
    let f = open
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(name))?;
    let mine = f.try_lock();
    Ok((f, mine))
}

/// To call when the program starts and no other copy is running. `false`: it has to end at once, because the other
/// version is about to open in its place.
pub fn begin(dir: &Path, current: Version) -> bool {
    let Some(mut plan) = Plan::read(dir) else {
        return true;
    };
    let new = plan.version == current;
    // A disk without locks is not a helper at work.
    let busy = || matches!(lock(dir, HELPER), Ok((_, Err(TryLockError::WouldBlock))));
    if (!new || plan.begun) && busy() {
        // Closed and opened again by the person: the helper is still changing the versions, and opens the right one.
        plan.relaunch = true;
        return plan.write(dir).is_err();
    }
    if !new {
        // The change never happened: the computer was turned off, for instance.
        let _ = fs::remove_file(dir.join(PLAN));
        return true;
    }
    if plan.begun {
        // The last start did not get as far as a window.
        match helper(&system::before(&plan.room), UNDO, dir) {
            Ok(w) => {
                std::mem::forget(w);
                return false;
            }
            Err(e) => tracing::warn!("the version before did not come back: {e}"),
        }
    }
    // Before it says that it has begun, or the helper could take it for dead. For as long as the program lives.
    let alive = lock(dir, ALIVE);
    plan.begun = !matches!(alive, Ok((_, Err(TryLockError::WouldBlock))));
    std::mem::forget(alive);
    if let Err(e) = plan.write(dir) {
        tracing::warn!("update: {e}");
    }
    true
}

/// To call when the program has a window: the version before is not needed any more.
pub fn settled(dir: &Path) {
    let Some(plan) = Plan::read(dir) else {
        return;
    };
    let _ = fs::remove_file(dir.join(PLAN));
    let _ = fs::remove_file(dir.join(file_name(plan.version)));
    // On Windows the helper runs from there, and it only ends when it sees that the plan is gone.
    for _ in 0..20 {
        if fs::remove_dir_all(&plan.room).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}
