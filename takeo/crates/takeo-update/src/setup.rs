//! On Windows the new version is an installer, which can do its work without asking anything. It writes over the old
//! programs, so a copy of them is kept until the new version has a window.

use crate::plan::Plan;
use crate::{Error, Result, Version};
use std::fs;
use std::io::ErrorKind;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// For an installer that needs seconds.
const PATIENCE: Duration = Duration::from_secs(180);
const PROGRAM: &str = "Takeo.exe";
/// The programs of the installation: only these are copied and brought back, because the person may have chosen a folder
/// with other things in it.
const PROGRAMS: [&str; 2] = [PROGRAM, r"cli\takeo.exe"];

/// The folder of the installation that `program` belongs to.
pub fn place(program: &Path) -> Result<PathBuf> {
    match program.parent() {
        Some(folder) if folder.join("uninstall.exe").is_file() => Ok(folder.into()),
        _ => Err(Error::NotInstalled),
    }
}

pub fn room_of(_app: &Path, dir: &Path) -> PathBuf {
    dir.join("before")
}
/// Makes it, empty, if the program can be changed at all.
pub fn room(app: &Path, dir: &Path) -> Result<PathBuf> {
    let room = room_of(app, dir);
    let _ = fs::remove_dir_all(&room);
    let probe = app.join("Takeo.new");
    fs::write(&probe, "").map_err(|e| match e.kind() {
        ErrorKind::PermissionDenied => Error::Locked(app.into()),
        _ => e.into(),
    })?;
    fs::remove_file(&probe)?;
    fs::create_dir_all(&room)?;
    Ok(room)
}

pub fn prepare(app: &Path, room: &Path, _setup: &Path, _version: Version) -> Result<()> {
    copy(app, room)
}

fn copy(from: &Path, to: &Path) -> Result<()> {
    for name in PROGRAMS {
        let (from, to) = (from.join(name), to.join(name));
        if !from.exists() {
            continue;
        }
        if let Some(folder) = to.parent() {
            fs::create_dir_all(folder)?;
        }
        // Whole and then in its place, so that there is never half a program there.
        let part = to.with_extension("new");
        fs::copy(&from, &part)?;
        // The one that has just ended, or an antivirus, may still have the file for a moment.
        let mut tries = 0;
        while let Err(e) = fs::rename(&part, &to) {
            tries += 1;
            if tries == 40 {
                let _ = fs::remove_file(&part);
                return Err(e.into());
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    Ok(())
}

/// The version that is running, in a copy that the installer does not touch.
pub fn current(_app: &Path, room: &Path) -> PathBuf {
    room.join(PROGRAM)
}
pub fn before(room: &Path) -> PathBuf {
    room.join(PROGRAM)
}

pub fn put(plan: &Plan, setup: &Path) -> Result<()> {
    let r = install(plan, setup);
    if r.is_err() {
        // It may have stopped half way.
        back(plan)?;
    }
    r
}
fn install(plan: &Plan, setup: &Path) -> Result<()> {
    // NSIS wants the folder at the end and without quotes, also when it has spaces.
    let folder = format!("/D={}", plan.app.display());
    let mut setup = Command::new(setup).raw_arg("/S").raw_arg(folder).spawn()?;
    let start = Instant::now();
    let status = loop {
        if let Some(s) = setup.try_wait()? {
            break s;
        }
        // The program cannot be opened in the meantime.
        if start.elapsed() > PATIENCE {
            let _ = setup.kill();
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let says = Command::new(plan.app.join(PROGRAM))
        .arg("--version")
        .stdin(Stdio::null())
        .output()?;
    let says = String::from_utf8_lossy(&says.stdout).trim().to_string();
    match status.success() && says == format!("Takeo {}", plan.version) {
        true => Ok(()),
        false => Err(Error::Unfit(format!("{status}, {says}"))),
    }
}
pub fn back(plan: &Plan) -> Result<()> {
    copy(&plan.room, &plan.app)
}

/// Opens the program. The command ends when the program does.
pub fn open(app: &Path) -> Command {
    Command::new(app.join(PROGRAM))
}
