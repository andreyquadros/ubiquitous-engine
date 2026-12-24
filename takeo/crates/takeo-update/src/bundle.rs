//! On the Mac a program is a folder, `Takeo.app`. The new one is unpacked next to the old one, and the two change
//! places in a single step: whatever happens, there is always a whole program in its place.
//!
//! Linux compiles this too, for the tests.

use crate::plan::Plan;
use crate::{Error, Result, Version};
use rustix::fs::{access, renameat_with, Access, RenameFlags, CWD};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const IDENTIFIER: &str = "app.ubiqx.takeo";
const BUNDLE: &str = "Takeo.app";
const PROGRAM: &str = "Contents/MacOS/Takeo";

/// The bundle that `program` runs from.
pub fn place(program: &Path) -> Result<PathBuf> {
    let program = program.canonicalize()?;
    // A program that was downloaded and never moved runs from a copy that the system makes for the occasion.
    if program.iter().any(|part| part == "AppTranslocation") {
        return Err(Error::Translocated);
    }
    match program.ancestors().nth(3) {
        Some(app) if app.join(PROGRAM) == program && app.extension().is_some_and(|e| e == "app") => {
            Ok(app.into())
        }
        _ => Err(Error::NotInstalled),
    }
}

/// On the same disk as the program, or the two could not change places.
pub fn room_of(app: &Path, _dir: &Path) -> PathBuf {
    app.with_file_name(".takeo-update")
}
/// Makes it, empty, if the program can be changed at all.
pub fn room(app: &Path, dir: &Path) -> Result<PathBuf> {
    let room = room_of(app, dir);
    let _ = fs::remove_dir_all(&room);
    let folder = app.parent().unwrap_or(app);
    fs::create_dir(&room).map_err(|e| match e.kind() {
        ErrorKind::ReadOnlyFilesystem => Error::DiskImage,
        ErrorKind::PermissionDenied => Error::Locked(folder.into()),
        _ => e.into(),
    })?;
    // The folder of another person of this computer cannot be moved, not even within a folder that is everyone's.
    if access(app, Access::WRITE_OK).is_err() {
        let _ = fs::remove_dir(&room);
        return Err(Error::Locked(app.into()));
    }
    Ok(room)
}

/// Returns the [`identity`] of the new version.
pub fn prepare(_app: &Path, room: &Path, archive: &Path, version: Version) -> Result<String> {
    // The archive is good, its signature says so. What failed is the disk, and tomorrow it may have room.
    run(Command::new("tar").arg("-xzf").arg(archive).arg("-C").arg(room))
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    let new = room.join(BUNDLE);
    if cfg!(target_os = "macos") {
        // Only what our own signature covers gets here.
        let _ = run(Command::new("/usr/bin/xattr")
            .args(["-dr", "com.apple.quarantine"])
            .arg(&new));
    }
    check(&new, version)?;
    identity(&new)
}

/// What tells a bundle from any other, also from one of the same version. The hash that a signature gives to the
/// program covers the list of the other files, with the hash of each.
fn identity(app: &Path) -> Result<String> {
    if !cfg!(target_os = "macos") {
        return Ok(takeo_fetch::sha256(&app.join(PROGRAM))?);
    }
    let out = Command::new("/usr/bin/codesign")
        .args(["--display", "--verbose=4"])
        .arg(app)
        .output()?;
    let text = String::from_utf8_lossy(&out.stderr);
    let hash = text.lines().find_map(|l| l.strip_prefix("CDHash="));
    hash.map(Into::into).ok_or(Error::Signature)
}

/// What the bundle says of itself.
fn is(app: &Path, version: Version) -> Result<bool> {
    let plist = fs::read_to_string(app.join("Contents/Info.plist"))?;
    // Ours is always written like this, one entry per line.
    let has = |key, value| plist.contains(&format!("<key>{key}</key><string>{value}</string>"));
    Ok(has("CFBundleIdentifier", IDENTIFIER) && has("CFBundleShortVersionString", &version.to_string()))
}
fn check(app: &Path, version: Version) -> Result<()> {
    if !is(app, version)? {
        return Err(Error::Unfit("Info.plist".into()));
    }
    if cfg!(target_os = "macos") {
        let verify = || {
            let mut c = Command::new("/usr/bin/codesign");
            c.arg("--verify");
            c
        };
        run(verify().args(["--deep", "--strict"]).arg(app))?;
        // The permissions to record belong to this name.
        run(verify()
            .args(["-R", &format!("=identifier \"{IDENTIFIER}\"")])
            .arg(app))?;
    }
    // It opens here: this system may be too old for it.
    let says = run(Command::new(app.join(PROGRAM)).arg("--version"))?;
    match says == format!("Takeo {version}") {
        true => Ok(()),
        false => Err(Error::Unfit(says)),
    }
}

/// What a program of the system wrote, or its complaint.
fn run(c: &mut Command) -> Result<String> {
    let out = c.stdin(Stdio::null()).output()?;
    let text = |b: &[u8]| String::from_utf8_lossy(b).trim().to_string();
    match out.status.success() {
        true => Ok(text(&out.stdout)),
        false => Err(Error::Unfit(format!("{} ({})", text(&out.stderr), out.status))),
    }
}

/// What a person opens.
pub fn installed(app: &Path) -> PathBuf {
    app.join(PROGRAM)
}
/// The version that is running, before the change.
pub fn current(app: &Path, _room: &Path) -> PathBuf {
    app.join(PROGRAM)
}
/// The same one, after it.
pub fn before(room: &Path) -> PathBuf {
    room.join(BUNDLE).join(PROGRAM)
}

pub fn put(plan: &Plan, _archive: &Path, build: &str) -> Result<()> {
    // Again: it may have been waiting there since yesterday.
    let new = plan.room.join(BUNDLE);
    check(&new, plan.version)?;
    if identity(&new)? != build {
        return Err(Error::Signature);
    }
    exchange(plan)
}
/// The version before has its place again, if it ever left it.
pub fn back(plan: &Plan) -> Result<()> {
    match is(&plan.app, plan.version)? {
        true => exchange(plan),
        false => Ok(()),
    }
}
/// The two bundles change places. What refuses that is the system or the disk, whatever the version is.
fn exchange(plan: &Plan) -> Result<()> {
    renameat_with(CWD, &plan.app, CWD, plan.room.join(BUNDLE), RenameFlags::EXCHANGE)
        .map_err(|_| Error::Locked(plan.app.clone()))
}

pub fn open(app: &Path) -> Command {
    if cfg!(target_os = "macos") {
        // Through the system: the permissions belong to who was opened by it, and not to a child of the helper.
        // `-n` because the one that has just ended may still be on its list of open programs.
        let mut c = Command::new("/usr/bin/open");
        c.arg("-n").arg(app);
        return c;
    }
    Command::new(app.join(PROGRAM))
}
