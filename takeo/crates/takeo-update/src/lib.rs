//! New versions of the installed program, without asking the person to download and install it again.
//!
//! Every version is a file of one release on the internet, signed (minisign). A list next to them, in
//! `takeo-latest.json`, says which is the newest. The list itself has no signature and needs none: the signature of
//! a file also covers its name, which has the product, the version and the system in it. Whoever changed the list
//! could hide a new version, but never pass an old or a foreign file off as one.
//!
//! 1. While the program is in use, [`Updates::look`] and [`Updates::get`] find, download, check and prepare it.
//! 2. When it closes, [`Updates::install`] leaves a helper behind, which is the old program started once more. It
//!    waits for the end of the other, puts the new version in its place, gives it what only the old one can read
//!    ([`Keeper`]) and opens it. The old one is kept aside.
//! 3. The new version calls [`begin`] when it starts and [`settled`] when its window is there. If it does not get that
//!    far, the old one comes back.
//!
//! So **the program must call [`worker_main`] first thing in `main`**.

mod feed;
mod plan;
mod signature;

#[cfg(not(windows))]
#[path = "bundle.rs"]
mod system;
#[cfg(windows)]
#[path = "setup.rs"]
mod system;

pub use feed::{File, Notes, Offer};
pub use plan::{begin, failed, settled, worker_main, Failed, Keeper, Waiting};

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, PoisonError};

const LIST: &str = "takeo-latest.json";
/// Name of this system in the list, and the end of its file. Linux only runs the tests, as if it were a Mac.
const SYSTEM: &str = if cfg!(windows) {
    "windows-x64"
} else {
    "macos-arm64"
};
const ENDING: &str = if cfg!(windows) {
    "-setup.exe"
} else {
    ".app.tar.gz"
};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Esta cópia do Takeo não foi instalada. Baixe o instalador e abra o Takeo que ele instala.")]
    NotInstalled,
    #[error(
        "O Takeo está aberto de dentro do instalador. Arraste-o para a pasta Aplicativos e abra por lá."
    )]
    DiskImage,
    #[error("O Takeo ainda não está na pasta Aplicativos. Arraste-o para lá e abra de novo.")]
    Translocated,
    #[error("O Takeo não tem permissão para mudar {}. Baixe o instalador e instale a versão nova.", .0.display())]
    Locked(PathBuf),
    #[error("Esta versão é antiga demais para se atualizar sozinha. Baixe o instalador.")]
    TooOld,
    #[error("a lista de versões veio com erro")]
    List,
    #[error("a assinatura do arquivo não confere")]
    Signature,
    #[error("a versão nova não funciona neste computador: {0}")]
    Unfit(String),
    #[error("a versão nova fechou antes de mostrar a janela")]
    Silent,
    #[error(transparent)]
    Fetch(#[from] takeo_fetch::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}
pub type Result<T, E = Error> = std::result::Result<T, E>;
impl Error {
    /// Trying again would change nothing: there is something for the person to do, and the message says what.
    pub fn needs_the_person(&self) -> bool {
        use Error::*;
        matches!(self, NotInstalled | DiskImage | Translocated | Locked(_) | TooOld)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Version([u32; 3]);
impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0[0], self.0[1], self.0[2])
    }
}
impl std::str::FromStr for Version {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self> {
        let mut n = s.split('.').map(|n| n.parse().map_err(|_| Error::List));
        let mut next = || n.next().unwrap_or(Err(Error::List));
        let v = Self([next()?, next()?, next()?]);
        // Written in one way only, because the signed name of the file is made from it.
        (v.to_string() == s).then_some(v).ok_or(Error::List)
    }
}
impl TryFrom<String> for Version {
    type Error = Error;
    fn try_from(s: String) -> Result<Self> {
        s.parse()
    }
}
impl From<Version> for String {
    fn from(v: Version) -> Self {
        v.to_string()
    }
}

/// What this program has checked and prepared, with its [`system::identity`]: the only thing that it installs. It may
/// wait for hours in a folder that belongs to the person, where other programs can change it.
static PREPARED: Mutex<Option<(Version, String)>> = Mutex::new(None);

fn file_name(v: Version) -> String {
    format!("Takeo-{v}-{SYSTEM}{ENDING}")
}

pub struct Updates {
    /// Folder of the release on the internet.
    pub address: String,
    /// Minisign public key, in text. Nothing that it did not sign is ever installed.
    pub key: String,
    /// Folder on this computer, for what was downloaded and for what one start has to tell the next.
    pub dir: PathBuf,
    /// The program that is running.
    pub program: PathBuf,
}
impl Updates {
    /// The newest version, when it is newer than `current`.
    pub fn look(&self, current: Version) -> Result<Option<Offer>> {
        let list = takeo_fetch::text(&format!("{}/{LIST}", self.address), 256 << 10)?;
        let offer = feed::read(&list)?;
        Ok(Some(offer).filter(|o| o.version > current))
    }

    /// Leaves the version ready for [`Self::install`]. `progress` receives (bytes so far, total).
    pub fn get(&self, offer: &Offer, progress: &mut dyn FnMut(u64, u64), cancel: &AtomicBool) -> Result<()> {
        // First, so that nothing is downloaded in vain.
        let app = system::place(&self.program)?;
        let room = system::room(&app, &self.dir)?;
        let r = self.prepare(offer, &app, &room, progress, cancel);
        if let Err(e) = &r {
            let _ = std::fs::remove_dir_all(&room);
            if matches!(e, Error::Unfit(_)) {
                let _ = std::fs::remove_file(self.dir.join(file_name(offer.version)));
                plan::note(&self.dir, offer.version, e, false);
            }
        }
        *PREPARED.lock().unwrap_or_else(PoisonError::into_inner) = Some((offer.version, r?));
        Ok(())
    }
    fn prepare(
        &self,
        offer: &Offer,
        app: &Path,
        room: &Path,
        progress: &mut dyn FnMut(u64, u64),
        cancel: &AtomicBool,
    ) -> Result<String> {
        let name = file_name(offer.version);
        let file = self.dir.join(&name);
        self.discard_others(&name);
        let check = || signature::check(&file, &name, &offer.file.signature, &self.key);
        // It may be there since yesterday.
        if check().is_err() {
            let _ = std::fs::remove_file(&file);
            let wanted = takeo_fetch::Wanted {
                url: &format!("{}/{name}", self.address),
                bytes: offer.file.bytes,
                sha256: &offer.file.sha256,
            };
            takeo_fetch::file(&wanted, &file, progress, cancel)?;
            check().inspect_err(|_| drop(std::fs::remove_file(&file)))?;
        }
        system::prepare(app, room, &file, offer.version)
    }

    /// Starts the helper, which waits until the returned value is gone: keep it until the program ends.
    pub fn install(&self, version: Version, relaunch: bool, keeper: &dyn Keeper) -> Result<Waiting> {
        let app = system::place(&self.program)?;
        let room = system::room_of(&app, &self.dir);
        let prepared = PREPARED.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let (_, build) = prepared.filter(|p| p.0 == version).ok_or(Error::Signature)?;
        let own = keeper.read();
        plan::start(
            &self.dir,
            version,
            app,
            room,
            relaunch,
            &plan::Told { build, own },
        )
    }

    /// Removes the files of other versions, and what is known of the ones that failed.
    fn discard_others(&self, name: &str) {
        let keep = self.dir.join(name).with_extension("");
        for e in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let p = e.path();
            // The part of an interrupted download has the same name and another ending.
            if p.with_extension("") != keep && p.is_file() {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}
