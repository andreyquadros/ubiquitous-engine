use crate::models::{file, installed, models};
use crate::{Result, SpeechError};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

/// Downloads a model and only installs it whole. `progress` receives (bytes so far, total).
///
/// A cancelled or failed download keeps what arrived, and the next call goes on from there.
pub fn download(
    models_dir: &Path,
    id: &str,
    progress: &mut dyn FnMut(u64, u64),
    cancel: &AtomicBool,
) -> Result<PathBuf> {
    let m = models()
        .iter()
        .find(|m| m.id == id)
        .ok_or_else(|| SpeechError::ModelMissing(id.to_string()))?;
    if let Some(path) = installed(models_dir, id) {
        progress(m.bytes, m.bytes);
        return Ok(path);
    }
    let wanted = takeo_fetch::Wanted {
        url: m.url,
        bytes: m.bytes,
        sha256: m.sha256,
    };
    let dest = file(models_dir, id);
    takeo_fetch::file(&wanted, &dest, progress, cancel)?;
    Ok(dest)
}

impl From<takeo_fetch::Error> for SpeechError {
    fn from(e: takeo_fetch::Error) -> Self {
        match e {
            takeo_fetch::Error::Cancelled => Self::Cancelled,
            takeo_fetch::Error::Failed(why) => Self::Download(why),
            takeo_fetch::Error::Io(e) => Self::Io(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_models_are_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let r = download(dir.path(), "../x", &mut |_, _| {}, &AtomicBool::new(false));
        assert!(matches!(r, Err(SpeechError::ModelMissing(_))), "{r:?}");
    }
}
