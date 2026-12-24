//! The change of version, across programs that do not run at the same time: the old one, its helper and the new one.
//! What each has to tell the next is in a file.

use crate::{file_name, system, Error, Result, Version};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fs::{self, TryLockError};
use std::io::{Read, Write};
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
/// How the old version calls the new one to give it what a [`Keeper`] has read. Its name can never change either.
const INHERIT: &str = "--inherit";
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

/// What the system keeps for one build of the program and for no other. On the Mac, where every version without an
/// identity of Apple is another program, these are the passwords that it has saved: at each version the system would
/// ask for the password of the person before letting the program read them. So the old one gives them to the new one,
/// which saves them again.
pub trait Keeper {
    /// All that belongs to the build that is running, empty if nothing does. The person is never asked: what cannot be
    /// read in silence stays as it is.
    fn read(&self) -> Vec<u8>;
    /// From now on it belongs to the build that is running. `false`: some of it does not.
    fn keep(&self, own: &[u8]) -> bool;
}

/// What the program tells its helper, through the pipe between the two and never through the disk. If the helper read
/// the passwords by itself, any other program of this person could start it, name a version of its own and receive them.
#[derive(Serialize, Deserialize)]
pub(crate) struct Told {
    /// [`system::identity`] of the new version, from when its signature was checked.
    pub build: String,
    /// From a [`Keeper`].
    pub own: Vec<u8>,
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
    told: &Told,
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
    let tell = |mut w: Waiting| {
        if let Some(pipe) = &mut w.0 {
            serde_json::to_writer(pipe, told).map_err(std::io::Error::from)?;
        }
        Ok(w)
    };
    helper(&program, FINISH, dir)
        .and_then(tell)
        .inspect_err(|_| drop(fs::remove_file(dir.join(PLAN))))
}

/// The helper, or the new version when it receives what the old one had. `None` when the program was started for
/// anything else.
pub fn worker_main(args: impl IntoIterator<Item = OsString>, keeper: &dyn Keeper) -> Option<i32> {
    let mut args = args.into_iter().skip(1);
    let undo = match args.next()?.to_str()? {
        FINISH => false,
        UNDO => true,
        INHERIT => return Some(inherit(keeper)),
        _ => return None,
    };
    let dir = PathBuf::from(args.next()?);
    let at_work = lock(&dir, HELPER);
    // The system closes the other end when the program that started this one is really gone.
    let mut told = vec![];
    let _ = std::io::stdin().read_to_end(&mut told);
    let Some(mut plan) = Plan::read(&dir) else {
        return Some(1);
    };
    let r = if undo {
        Err(Error::Silent)
    } else {
        // Cut short only if the program was: nothing has changed, and the next start sees that.
        let Ok(told) = serde_json::from_slice(&told) else {
            return Some(1);
        };
        finish(&plan, &dir, &told, keeper)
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

fn finish(plan: &Plan, dir: &Path, told: &Told, keeper: &dyn Keeper) -> Result<()> {
    system::put(plan, &dir.join(file_name(plan.version)), &told.build)?;
    let take_back = || {
        if !told.own.is_empty() {
            keeper.keep(&told.own);
        }
    };
    if !hand_over(plan, &told.own) {
        // Before the new one opens and finds nothing.
        take_back();
    }
    open(plan, dir).inspect_err(|_| take_back())
}

/// To the new version, in its place and not open yet. `false` when it does not have it all.
fn hand_over(plan: &Plan, own: &[u8]) -> bool {
    if own.is_empty() {
        return true;
    }
    let mut c = Command::new(system::installed(&plan.app));
    c.arg(INHERIT)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let Ok(mut new) = c.spawn() else {
        return false;
    };
    let given = new
        .stdin
        .take()
        .is_some_and(|mut pipe| pipe.write_all(own).is_ok());
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(30) {
        match new.try_wait() {
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Ok(Some(status)) => return given && status.success(),
            Err(_) => return false,
        }
    }
    let _ = new.kill();
    let _ = new.wait();
    false
}
/// The other side of it. With nothing to receive, it says whether this build has something of its own already.
fn inherit(keeper: &dyn Keeper) -> i32 {
    let mut own = vec![];
    let well = match std::io::stdin().read_to_end(&mut own) {
        Ok(0) => !keeper.read().is_empty(),
        Ok(_) => keeper.keep(&own),
        Err(_) => false,
    };
    i32::from(!well)
}

/// Opens the new version, if it is to be opened now, and waits for its window.
fn open(plan: &Plan, dir: &Path) -> Result<()> {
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
