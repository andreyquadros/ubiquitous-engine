//! Whole updates, from the list on the internet to the window of the new version, in a temporary folder.
//!
//! This program plays every part: the test, the old and the new Takeo, the helper, and on Windows the installer too.
//! With `TAKEO_PACKAGED`, one of the files that the scripts in `packaging/` make, the real Takeo plays its own.

use minisign::KeyPair;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use takeo_update::{begin, failed, settled, worker_main, Error, Keeper, Offer, Updates, Version};

const OLD: &str = "0.1.2";
/// Newer by its number, and older by its letters.
const NEW: &str = "0.1.10";
const PROGRAM: &str = if cfg!(windows) {
    "Takeo.exe"
} else {
    "Contents/MacOS/Takeo"
};

fn main() {
    let (me, nobody) = (Takeo::me(), Takeo::new("", "", Path::new("")));
    if let Some(code) = worker_main(std::env::args_os(), me.as_ref().unwrap_or(&nobody)) {
        std::process::exit(code);
    }
    if let Some(takeo) = me {
        std::process::exit(takeo.run());
    }
    if std::env::args().skip(1).any(|a| a == "--list") {
        return;
    }
    if let Some(file) = std::env::var_os("TAKEO_PACKAGED") {
        return the_real_program(Path::new(&file));
    }
    let tests: [(&str, fn()); 13] = [
        ("restart_to_update", restart_to_update),
        ("update_on_closing", update_on_closing),
        ("opened_again_during_the_change", opened_again_during_the_change),
        (
            "a_version_without_a_window_goes_back",
            a_version_without_a_window_goes_back,
        ),
        (
            "the_second_start_by_hand_goes_back",
            the_second_start_by_hand_goes_back,
        ),
        (
            "an_unfit_version_changes_nothing",
            an_unfit_version_changes_nothing,
        ),
        (
            "a_change_that_is_refused_says_so",
            a_change_that_is_refused_says_so,
        ),
        (
            "what_cannot_be_given_is_not_lost",
            what_cannot_be_given_is_not_lost,
        ),
        (
            "only_what_was_checked_takes_its_place",
            only_what_was_checked_takes_its_place,
        ),
        (
            "a_helper_of_a_stranger_gives_nothing",
            a_helper_of_a_stranger_gives_nothing,
        ),
        ("only_what_is_signed_is_taken", only_what_is_signed_is_taken),
        ("only_what_is_newer_is_offered", only_what_is_newer_is_offered),
        ("places_that_cannot_change", places_that_cannot_change),
    ];
    for (name, test) in tests {
        let t = Instant::now();
        test();
        println!("change::{name}: ok ({:.1?})", t.elapsed());
    }
}

// ------------------------------------------------------------------------------------------------ tests

fn restart_to_update() {
    let w = World::new();
    let offer = w.offer(&w.new_version("fine"));
    let (mut seen, total) = (vec![], offer.file.bytes);
    let mut progress = |now, all| seen.push((now, all));
    w.updates
        .get(&offer, &mut progress, &AtomicBool::new(false))
        .unwrap();
    assert_eq!(seen.last(), Some(&(total, total)));
    let running = w.updates.install(offer.version, true, &w.old()).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(w.installed(), OLD, "nothing changes while the program is open");
    assert_eq!(w.own(), "0.1.2 key");
    drop(running);
    w.expect(&["start 0.1.10", "window 0.1.10"]);
    w.clean(NEW);
    assert_eq!(w.own(), "0.1.10 key");
    assert!(failed(&w.updates.dir).is_none());
}

fn update_on_closing() {
    let w = World::new();
    w.get(&w.new_version("fine")).unwrap();
    w.close_and_change(false);
    until("the new version in its place", || w.installed() == NEW);
    until("its keys", || w.own() == "0.1.10 key");
    // The person closed it: it stays closed.
    std::thread::sleep(Duration::from_secs(1));
    w.expect(&[]);
    w.open();
    w.expect(&["start 0.1.10", "window 0.1.10"]);
    w.clean(NEW);
}

fn opened_again_during_the_change() {
    let w = World::new();
    w.get(&w.new_version("slow")).unwrap();
    w.close_and_change(false);
    std::thread::sleep(Duration::from_millis(500));
    w.open();
    // The old one leaves at once, and what the person sees is the new one.
    w.expect(&["start 0.1.2", "end 0.1.2", "start 0.1.10", "window 0.1.10"]);
    w.clean(NEW);
}

fn a_version_without_a_window_goes_back() {
    let w = World::new();
    w.get(&w.new_version("broken")).unwrap();
    w.close_and_change(true);
    w.expect(&["start 0.1.10", "start 0.1.2", "window 0.1.2"]);
    w.clean(OLD);
    assert_eq!(w.own(), "0.1.2 key");
    let f = failed(&w.updates.dir).unwrap();
    assert_eq!((f.version, f.new), (v(NEW), true));
    assert!(!failed(&w.updates.dir).unwrap().new, "said once");
    // Asked for by the person, it has another chance.
    w.get(&w.new_version("fine")).unwrap();
    assert!(failed(&w.updates.dir).is_none());
    w.close_and_change(true);
    until("the new version in its place", || w.installed() == NEW);
}

fn the_second_start_by_hand_goes_back() {
    let w = World::new();
    w.get(&w.new_version("broken")).unwrap();
    w.close_and_change(false);
    until("the new version in its place", || w.installed() == NEW);
    until("the end of the helper", || !w.busy());
    w.open();
    assert_eq!(w.installed(), NEW);
    let mut log = vec!["start 0.1.10"];
    if w.nothing_can_change(true) {
        // Without a way back the new one has another chance: every click opens something.
        w.open();
        log.extend(["start 0.1.10", "end 0.1.10", "start 0.1.10"]);
        w.expect(&log);
        until("its second attempt", || {
            let plan = fs::read_to_string(w.updates.dir.join("plan.json")).unwrap();
            plan.contains("\"begun\":true")
        });
        w.nothing_can_change(false);
    }
    w.open();
    log.extend(["start 0.1.10", "end 0.1.10", "start 0.1.2", "window 0.1.2"]);
    w.expect(&log);
    w.clean(OLD);
    assert_eq!(failed(&w.updates.dir).unwrap().version, v(NEW));
}

/// What happens with a version that needs a newer system.
fn an_unfit_version_changes_nothing() {
    let w = World::new();
    let r = w.get(&w.new_version("unfit"));
    if cfg!(windows) {
        // What is inside of an installer is only known afterwards.
        r.unwrap();
        w.close_and_change(true);
        w.expect(&["start 0.1.2", "window 0.1.2"]);
    } else {
        assert!(matches!(r, Err(Error::Unfit(_))), "{r:?}");
    }
    w.clean(OLD);
    assert_eq!(failed(&w.updates.dir).unwrap().version, v(NEW));
    if !cfg!(windows) {
        // Files that do not all fit on the disk are not the fault of the version: it is tried again later.
        let w = World::new();
        let file = w.new_version("fine");
        let r = w.get(&file[..file.len() / 2]);
        assert!(matches!(r, Err(Error::Io(_))), "{r:?}");
        assert!(failed(&w.updates.dir).is_none() && w.installed() == OLD);
        // Whole when it arrived, and spoiled while it waited.
        w.get(&file).unwrap();
        fs::remove_file(
            w.app()
                .with_file_name(".takeo-update/Takeo.app/Contents/Info.plist"),
        )
        .unwrap();
        w.close_and_change(true);
        w.expect(&["start 0.1.2", "window 0.1.2"]);
        w.clean(OLD);
    }
}

/// The version is good. It is the system that protects the program, which is only known when the two change places.
fn a_change_that_is_refused_says_so() {
    let w = World::new();
    w.get(&w.new_version("fine")).unwrap();
    if cfg!(windows) || !w.nothing_can_change(true) {
        return;
    }
    w.close_and_change(true);
    w.expect(&["start 0.1.2", "window 0.1.2"]);
    w.nothing_can_change(false);
    let f = failed(&w.updates.dir).unwrap();
    assert!(f.new && f.needs_the_person, "{f:?}");
}

fn what_cannot_be_given_is_not_lost() {
    let w = World::new();
    w.get(&w.new_version("forgetful")).unwrap();
    w.close_and_change(true);
    w.expect(&["start 0.1.10", "window 0.1.10"]);
    w.clean(NEW);
    assert_eq!(w.own(), "0.1.2 key");
}

/// It was good when it was downloaded, and then it waited where any program of this person can write.
fn only_what_was_checked_takes_its_place() {
    let w = World::new();
    w.get(&w.new_version("fine")).unwrap();
    // It says that it is the same version, and in the end it works.
    let stranger = Takeo::new(NEW, "slow", &w.updates.dir);
    if cfg!(windows) {
        fs::write(w.updates.dir.join(file_name(NEW)), stranger.program()).unwrap();
    } else {
        let waiting = w.app().with_file_name(".takeo-update/Takeo.app");
        fs::remove_dir_all(&waiting).unwrap();
        stranger.put(&waiting);
    }
    w.close_and_change(true);
    w.expect(&["start 0.1.2", "window 0.1.2"]);
    w.clean(OLD);
    assert_eq!(w.own(), "0.1.2 key");
    let f = failed(&w.updates.dir).unwrap();
    assert_eq!(f.why, Error::Signature.to_string());
    // The next time everything is checked again.
    w.get(&w.new_version("fine")).unwrap();
    w.close_and_change(true);
    until("the new version in its place", || w.installed() == NEW);
}

/// Whoever starts the helper chooses who receives what the old version has, so only the old version can say what it is.
fn a_helper_of_a_stranger_gives_nothing() {
    let w = World::new();
    w.get(&w.new_version("fine")).unwrap();
    let room = match cfg!(windows) {
        true => w.updates.dir.join("before"),
        false => w.app().with_file_name(".takeo-update"),
    };
    let plan = serde_json::json!({
        "version": NEW, "app": w.app(), "room": room, "relaunch": true, "begun": false,
    });
    fs::write(w.updates.dir.join("plan.json"), plan.to_string()).unwrap();
    let helper = match cfg!(windows) {
        true => room.join(PROGRAM),
        false => w.updates.program.clone(),
    };
    let r = Command::new(helper)
        .arg("--finish-update")
        .arg(&w.updates.dir)
        .stdin(Stdio::null())
        .status();
    assert_eq!(r.unwrap().code(), Some(1));
    assert_eq!((w.installed(), w.own()), (OLD.into(), "0.1.2 key".into()));
    w.open();
    w.expect(&["start 0.1.2", "window 0.1.2"]);
}

fn only_what_is_signed_is_taken() {
    let w = World::new();
    let file = w.new_version("fine");
    let mut changed = file.clone();
    changed[1000] ^= 1;
    let stranger = KeyPair::generate_unencrypted_keypair().unwrap();
    for (what, file, signature) in [
        ("another file", &changed, sign(&w.key, &file, NEW)),
        ("another key", &file, sign(&stranger, &file, NEW)),
        ("an old version", &file, sign(&w.key, &file, "0.1.1")),
        ("no signature", &file, String::new()),
    ] {
        let offer = w.offer_signed(NEW, file, &signature);
        let r = w.updates.get(&offer, &mut |_, _| {}, &AtomicBool::new(false));
        assert!(matches!(r, Err(Error::Signature)), "{what}: {r:?}");
        // Neither prepared nor kept.
        w.clean(OLD);
    }
    // What someone left there is checked as well, and other versions have nothing to do there.
    let (new, other) = (
        w.updates.dir.join(file_name(NEW)),
        w.updates.dir.join(file_name("0.1.5")),
    );
    fs::write(&new, &changed).unwrap();
    fs::write(&other, "old").unwrap();
    w.get(&file).unwrap();
    assert!(fs::read(&new).unwrap() == file && !other.exists());
    // Once it is good, it is not downloaded again.
    let offer = w.offer(&file);
    w.files.lock().unwrap().clear();
    w.updates
        .get(
            &offer,
            &mut |_, _| panic!("downloaded again"),
            &AtomicBool::new(false),
        )
        .unwrap();
}

fn only_what_is_newer_is_offered() {
    let w = World::new();
    w.offer(&w.new_version("fine"));
    for (current, offered) in [
        ("0.1.9", true),
        ("0.1.10", false),
        ("0.1.11", false),
        ("1.0.0", false),
    ] {
        let offer = w.updates.look(v(current)).unwrap();
        assert_eq!(offer.is_some(), offered, "{current}");
    }
    w.files.lock().unwrap().clear();
    assert!(matches!(w.updates.look(v(OLD)), Err(Error::Fetch(_))));
}

fn places_that_cannot_change() {
    // As cargo leaves it.
    let mut w = World::new();
    w.updates.program = std::env::current_exe().unwrap();
    let r = w.get(&w.new_version("fine"));
    assert!(matches!(r, Err(Error::NotInstalled)), "{r:?}");

    let mut w = World::new();
    let closed = w.nothing_can_change(true);
    let r = w.get(&w.new_version("fine"));
    w.nothing_can_change(false);
    assert!(!closed || matches!(r, Err(Error::Locked(_))), "{r:?}");
    if !cfg!(windows) {
        let elsewhere = w.tmp.path().join("AppTranslocation/1234/d");
        fs::create_dir_all(&elsewhere).unwrap();
        fs::rename(w.app(), elsewhere.join("Takeo.app")).unwrap();
        w.updates.program = elsewhere.join("Takeo.app").join(PROGRAM);
        let r = w.get(&w.new_version("fine"));
        assert!(matches!(r, Err(Error::Translocated)), "{r:?}");
    }
}

/// Opens windows, and works in the folder where the Takeo of this computer keeps its updates: only for a computer that
/// nobody uses.
fn the_real_program(file: &Path) {
    let name = file.file_name().unwrap().to_str().unwrap();
    // Takeo-0.1.42-macos-arm64.app.tar.gz
    let version = name.split('-').nth(1).unwrap();
    let bytes = fs::read(file).unwrap();
    let mut w = World::new();
    w.updates.dir = dirs::data_local_dir().unwrap().join("Takeo/updates");
    let app = w.app();
    fs::remove_dir_all(&app).unwrap();
    install(file, &app);
    // The change has to bring this file back.
    let notices = app.join(match cfg!(windows) {
        true => "THIRD-PARTY-NOTICES.md",
        false => "Contents/Resources/THIRD-PARTY-NOTICES.md",
    });
    fs::write(&notices, "old").unwrap();
    let keys = Keys(cfg!(target_os = "macos"));
    if keys.0 {
        // For the system it is another program now, as every version is.
        let sign = Command::new("codesign")
            .args(["--force", "--sign", "-"])
            .arg("--preserve-metadata=identifier,entitlements,requirements,flags,runtime")
            .arg(&app)
            .status();
        assert!(sign.unwrap().success());
        assert!(!keys.are_of(&app), "left there by another test");
        assert!(keys.given_to(&app) && keys.are_of(&app));
        let other = tempfile::tempdir().unwrap();
        install(file, &other.path().join("Takeo.app"));
        // What all this is for.
        let without = keys.are_of(&other.path().join("Takeo.app"));
        println!("change::the_real_program: another version reads the keys of the old one: {without}");
    }
    let offer = w.offer_signed(version, &bytes, &sign(&w.key, &bytes, version));
    w.updates
        .get(&offer, &mut |_, _| {}, &AtomicBool::new(false))
        .unwrap();
    drop(w.updates.install(offer.version, true, &keys).unwrap());
    // Only a program with a window leaves this.
    w.clean(version);
    assert!(!keys.0 || keys.are_of(&app));
    assert_ne!(fs::read_to_string(&notices).unwrap(), "old");
    assert!(w.close_the_real_one());
    println!("change::the_real_program: {version} took its place");

    w.get(&w.new_version("broken")).unwrap();
    keys.remove();
    drop(w.updates.install(v(NEW), true, &keys).unwrap());
    until("the real one is back and has read why", || {
        let note = fs::read_to_string(w.updates.dir.join("failed.json"));
        note.is_ok_and(|n| n.contains("\"new\":false"))
    });
    assert_eq!(w.installed(), version);
    assert!(!keys.0 || keys.are_of(&app));
    keys.remove();
    assert!(w.close_the_real_one());
    println!("change::the_real_program: {version} came back");
}
/// An entry in the Keychain of this Mac. `false` on the other systems, where any version reads it.
struct Keys(bool);
impl Keys {
    /// `Takeo --inherit` keeps them in the name of that build.
    fn given_to(&self, app: &Path) -> bool {
        self.inherit(app, &self.read())
    }
    /// And with nothing to keep it says whether it can read some.
    fn are_of(&self, app: &Path) -> bool {
        self.inherit(app, b"")
    }
    fn inherit(&self, app: &Path, own: &[u8]) -> bool {
        let mut c = Command::new(app.join(PROGRAM));
        let mut c = c.arg("--inherit").stdin(Stdio::piped()).spawn().unwrap();
        c.stdin.take().unwrap().write_all(own).unwrap();
        c.wait().unwrap().success()
    }
    fn remove(&self) {
        if self.0 {
            let r = Command::new("security")
                .args(["delete-generic-password", "-s", "app.ubiqx.takeo", "-a", "openai"])
                .status();
            assert!(r.unwrap().success());
        }
    }
}
/// In the place of the program that is open, which would read its own.
impl Keeper for Keys {
    fn read(&self) -> Vec<u8> {
        let keys = if self.0 { r#"{"openai":"sk-test"}"# } else { "" };
        keys.into()
    }
    fn keep(&self, _: &[u8]) -> bool {
        unreachable!()
    }
}
fn install(file: &Path, app: &Path) {
    #[cfg(windows)]
    let done = {
        use std::os::windows::process::CommandExt;
        let folder = format!("/D={}", app.display());
        Command::new(file).raw_arg("/S").raw_arg(folder).status()
    };
    #[cfg(not(windows))]
    let done = Command::new("tar")
        .arg("-xzf")
        .arg(file)
        .arg("-C")
        .arg(app.parent().unwrap())
        .status();
    assert!(done.unwrap().success());
}

// ------------------------------------------------------------------------------------------------ world

fn v(s: &str) -> Version {
    s.parse().unwrap()
}
fn file_name(version: &str) -> String {
    match cfg!(windows) {
        true => format!("Takeo-{version}-windows-x64-setup.exe"),
        false => format!("Takeo-{version}-macos-arm64.app.tar.gz"),
    }
}
fn sign(k: &KeyPair, file: &[u8], version: &str) -> String {
    let comment = format!("timestamp:1\tfile:{}", file_name(version));
    let s = minisign::sign(Some(&k.pk), &k.sk, file, Some(&comment), None);
    s.unwrap().to_string()
}
fn until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(60), "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

struct World {
    tmp: tempfile::TempDir,
    key: KeyPair,
    updates: Updates,
    /// What the internet has.
    files: Arc<Mutex<HashMap<String, Vec<u8>>>>,
}
impl World {
    /// With the old version installed, in folders like the ones people have.
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let key = KeyPair::generate_unencrypted_keypair().unwrap();
        let app = tmp.path().join(match cfg!(windows) {
            // The installer drops the other kind of slash.
            true => r"Meus programas\Takeo",
            false => "Meus aplicativos/Takeo.app",
        });
        let dir = tmp.path().join("Dados do José/updates");
        fs::create_dir_all(&dir).unwrap();
        let old = Takeo::new(OLD, "fine", &dir);
        old.put(&app);
        assert!(old.keep(b"key"));
        if cfg!(windows) {
            fs::write(app.join("uninstall.exe"), "").unwrap();
        }
        let files = Arc::default();
        let updates = Updates {
            address: serve(Arc::clone(&files)),
            key: key.pk.to_box().unwrap().to_string(),
            dir,
            program: app.join(PROGRAM),
        };
        Self {
            tmp,
            key,
            updates,
            files,
        }
    }
    /// The file of a new version, which will behave as `mode` says.
    fn new_version(&self, mode: &str) -> Vec<u8> {
        let takeo = Takeo::new(NEW, mode, &self.updates.dir);
        if cfg!(windows) {
            return takeo.program();
        }
        let dir = tempfile::tempdir().unwrap();
        takeo.put(&dir.path().join("Takeo.app"));
        let file = dir.path().join("x");
        let tar = Command::new("tar")
            .env("COPYFILE_DISABLE", "1")
            .arg("-czf")
            .arg(&file)
            .arg("-C")
            .args([dir.path(), Path::new("Takeo.app")])
            .status();
        assert!(tar.unwrap().success());
        fs::read(file).unwrap()
    }
    fn offer(&self, file: &[u8]) -> Offer {
        self.offer_signed(NEW, file, &sign(&self.key, file, NEW))
    }
    fn offer_signed(&self, version: &str, file: &[u8], signature: &str) -> Offer {
        let sha256: String = Sha256::digest(file).iter().map(|b| format!("{b:02x}")).collect();
        let entry = serde_json::json!({ "bytes": file.len(), "sha256": sha256, "signature": signature });
        let list = serde_json::json!({
            "schema": 1,
            "product": "takeo",
            "version": version,
            "files": { "macos-arm64": entry, "windows-x64": entry },
        });
        *self.files.lock().unwrap() = HashMap::from([
            ("takeo-latest.json".into(), list.to_string().into()),
            (file_name(version), file.into()),
        ]);
        self.updates.look(v(OLD)).unwrap().unwrap()
    }
    fn get(&self, file: &[u8]) -> Result<(), Error> {
        self.updates
            .get(&self.offer(file), &mut |_, _| {}, &AtomicBool::new(false))
    }
    fn close_and_change(&self, relaunch: bool) {
        drop(self.updates.install(v(NEW), relaunch, &self.old()).unwrap());
    }
    /// The one that is open.
    fn old(&self) -> Takeo {
        Takeo::new(OLD, "fine", &self.updates.dir)
    }
    /// The version that can read what was saved, and what it is.
    fn own(&self) -> String {
        fs::read_to_string(self.updates.dir.with_file_name("own")).unwrap()
    }
    /// By hand, until it ends.
    fn open(&self) {
        Command::new(&self.updates.program).status().unwrap();
    }
    /// `false` when it was not open.
    fn close_the_real_one(&self) -> bool {
        let mut end = match cfg!(windows) {
            true => Command::new("taskkill"),
            false => Command::new("pkill"),
        };
        match cfg!(windows) {
            true => end.args(["/F", "/IM", PROGRAM]),
            // Nothing else has the name of this folder in its command line.
            false => end.arg("-f").arg(self.tmp.path().file_name().unwrap()),
        };
        end.status().unwrap().success()
    }
    /// What is in its place: the bundle, or the folder of the installation.
    fn app(&self) -> PathBuf {
        let up = if cfg!(windows) { 1 } else { 3 };
        self.updates.program.ancestors().nth(up).unwrap().into()
    }
    /// Closes the place of the program to every change, or opens it again. `false` when it is open: nothing is closed
    /// to the administrator of a Mac.
    fn nothing_can_change(&self, closed: bool) -> bool {
        #[cfg(windows)]
        {
            // Where the copies are made.
            let part = self.app().join("Takeo.new");
            match closed {
                true => fs::create_dir(part).unwrap(),
                false => fs::remove_dir(part).unwrap(),
            }
            true
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let app = self.app();
            let folder = app.parent().unwrap();
            let mode = if closed { 0o555 } else { 0o755 };
            fs::set_permissions(folder, fs::Permissions::from_mode(mode)).unwrap();
            let refused = fs::write(folder.join("x"), "").is_err();
            let _ = fs::remove_file(folder.join("x"));
            refused
        }
    }
    fn busy(&self) -> bool {
        let f = fs::File::open(self.updates.dir.join("helper.lock")).unwrap();
        f.try_lock().is_err()
    }
    fn installed(&self) -> String {
        let out = Command::new(&self.updates.program).arg("--version").output();
        // Another program may be taking its place at this moment.
        let out = out
            .map(|o| String::from_utf8(o.stdout).unwrap())
            .unwrap_or_default();
        out.trim().trim_start_matches("Takeo ").into()
    }
    /// What the programs did, in order.
    fn expect(&self, log: &[&str]) {
        let read = || fs::read_to_string(self.tmp.path().join("Dados do José/log")).unwrap_or_default();
        let done = || read().lines().count() >= log.len();
        let start = Instant::now();
        while !done() && start.elapsed() < Duration::from_secs(60) {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(read().lines().collect::<Vec<_>>(), log);
    }
    /// This version is in its place and nothing else is left.
    fn clean(&self, version: &str) {
        let app = self.app();
        let others = |dir: &Path, mine: &[&str]| {
            let all = fs::read_dir(dir)
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap());
            all.filter(|n| !mine.contains(&&**n)).collect::<Vec<_>>()
        };
        let left = || {
            let mut left = others(
                app.parent().unwrap(),
                &[app.file_name().unwrap().to_str().unwrap()],
            );
            left.extend(others(
                &self.updates.dir,
                &["helper.lock", "alive.lock", "failed.json"],
            ));
            left
        };
        until("clean folders", || {
            left().is_empty() || cfg!(windows) && left() == ["before"] && version == OLD
        });
        assert_eq!(self.installed(), version);
    }
}

fn serve(files: Arc<Mutex<HashMap<String, Vec<u8>>>>) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/takeo", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let mut lines = BufReader::new(s.try_clone().unwrap()).lines();
            // GET /takeo/name HTTP/1.1
            let Some(Ok(first)) = lines.next() else { continue };
            lines
                .map_while(|l| l.ok().filter(|l| !l.is_empty()))
                .for_each(drop);
            let name = first.split(' ').nth(1).and_then(|p| p.strip_prefix("/takeo/"));
            let body = name.and_then(|n| files.lock().unwrap().get(n).cloned());
            let head = if body.is_some() { "200 OK" } else { "404 Not Found" };
            let body = body.unwrap_or_default();
            let _ = write!(
                s,
                "HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = s.write_all(&body);
        }
    });
    address
}

// ------------------------------------------------------------------------------------------------ Takeo

/// A program that is only a version, a way to behave and a place to write down what it does.
struct Takeo {
    version: String,
    mode: String,
    dir: PathBuf,
}
/// Where it is written on the Mac. On Windows it is after the end of the program itself, for the installer to have it.
const NOTE: &str = "Contents/Resources/note";
const MARK: &str = "\n#takeo\n";

impl Takeo {
    fn new(version: &str, mode: &str, dir: &Path) -> Self {
        Self {
            version: version.into(),
            mode: mode.into(),
            dir: dir.into(),
        }
    }
    /// `None`: this is the test.
    fn me() -> Option<Self> {
        let exe = std::env::current_exe().unwrap();
        let note = match cfg!(windows) {
            true => {
                let bytes = fs::read(&exe).unwrap();
                let end = String::from_utf8_lossy(&bytes[bytes.len() - 1000..]).into_owned();
                end.rsplit_once(MARK)?.1.to_string()
            }
            false => fs::read_to_string(exe.ancestors().nth(3)?.join(NOTE)).ok()?,
        };
        let mut lines = note.lines();
        Some(Self::new(lines.next()?, lines.next()?, Path::new(lines.next()?)))
    }
    fn note(&self) -> String {
        format!("{}\n{}\n{}", self.version, self.mode, self.dir.display())
    }
    fn program(&self) -> Vec<u8> {
        let mut bytes = fs::read(std::env::current_exe().unwrap()).unwrap();
        // On the Mac the signature allows nothing there, and tells one from another.
        if !cfg!(target_os = "macos") {
            bytes.extend(format!("{MARK}{}", self.note()).bytes());
        }
        bytes
    }
    fn put(&self, app: &Path) {
        let program = app.join(PROGRAM);
        fs::create_dir_all(program.parent().unwrap()).unwrap();
        fs::write(&program, self.program()).unwrap();
        if cfg!(windows) {
            return;
        }
        fs::create_dir_all(app.join("Contents/Resources")).unwrap();
        fs::write(app.join(NOTE), self.note()).unwrap();
        // The real one, so that the test also fails when its form changes.
        let plist = include_str!("../../../packaging/macos/Info.plist").replace("@VERSION@", &self.version);
        fs::write(app.join("Contents/Info.plist"), plist).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        }
        if cfg!(target_os = "macos") {
            let sign = Command::new("codesign")
                .args(["--force", "--sign", "-"])
                .arg(app)
                .status();
            assert!(sign.unwrap().success());
        }
    }
    fn log(&self, what: &str) {
        let mut open = fs::OpenOptions::new();
        let mut f = open
            .create(true)
            .append(true)
            .open(self.dir.with_file_name("log"))
            .unwrap();
        writeln!(f, "{what} {}", self.version).unwrap();
    }
    fn run(&self) -> i32 {
        let arg = std::env::args().nth(1).unwrap_or_default();
        let slow = || std::thread::sleep(Duration::from_secs(if self.mode == "slow" { 2 } else { 0 }));
        if arg == "--version" {
            if !cfg!(windows) {
                slow();
            }
            println!("Takeo {}", if self.mode == "unfit" { "?" } else { &self.version });
            return 0;
        }
        // As NSIS does it: `/S /D=folder with spaces`, without quotes.
        if arg == "/S" {
            slow();
            let folder = std::env::args().skip(2).collect::<Vec<_>>().join(" ");
            let folder = Path::new(folder.strip_prefix("/D=").unwrap());
            let part = folder.join("Takeo.new");
            fs::write(&part, self.program()).unwrap();
            until("the end of the old one", || {
                fs::rename(&part, folder.join(PROGRAM)).is_ok()
            });
            return 0;
        }
        self.log("start");
        if !begin(&self.dir, v(&self.version)) {
            self.log("end");
            return 0;
        }
        if self.mode == "broken" {
            return 3;
        }
        self.log("window");
        settled(&self.dir);
        0
    }
}
/// As the Keychain does it: what one version saves, no other can read.
impl Keeper for Takeo {
    fn read(&self) -> Vec<u8> {
        let own = fs::read_to_string(self.dir.with_file_name("own")).unwrap_or_default();
        let mine = own.strip_prefix(&format!("{} ", self.version));
        mine.unwrap_or_default().into()
    }
    fn keep(&self, own: &[u8]) -> bool {
        let own = format!("{} {}", self.version, String::from_utf8_lossy(own));
        self.mode != "forgetful" && fs::write(self.dir.with_file_name("own"), own).is_ok()
    }
}
