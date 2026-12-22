//! Speech to text on this computer: no key, no upload.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use takeo_core::model::Transcript;

#[derive(Debug, thiserror::Error)]
pub enum SpeechError {
    #[error("modelo de voz não instalado: {0}")]
    ModelMissing(String),
    #[error("download falhou: {0}")]
    Download(String),
    #[error("cancelado")]
    Cancelled,
    #[error("{0}")]
    Engine(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}
pub type Result<T, E = SpeechError> = std::result::Result<T, E>;

#[derive(Debug, Clone, PartialEq)]
pub struct ModelInfo {
    pub id: &'static str,
    pub label: &'static str,
    pub url: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
    /// Suggested for most computers.
    pub recommended: bool,
}
pub fn models() -> &'static [ModelInfo] {
    &[]
}
/// Path of an installed model.
pub fn installed(_models_dir: &Path, _id: &str) -> Option<PathBuf> {
    None
}
/// Downloads to a temporary file, resumes if interrupted, checks the hash and only then installs.
/// `progress` receives (bytes so far, total).
pub fn download(
    _models_dir: &Path,
    _id: &str,
    _progress: &mut dyn FnMut(u64, u64),
    _cancel: &AtomicBool,
) -> Result<PathBuf> {
    todo!()
}
/// `samples`: 16 kHz mono. `lang` `None` detects the language. Word times are in the time of `samples`.
/// `progress` goes from 0 to 1.
pub fn transcribe(
    _model: &Path,
    _samples: &[f32],
    _lang: Option<&str>,
    _progress: &mut dyn FnMut(f32),
    _cancel: &AtomicBool,
) -> Result<Transcript> {
    todo!()
}
