//! Speech to text on this computer: no key, no upload.
//!
//! Whisper (whisper.cpp, through whisper-rs) runs in a process of its own, because ggml answers a problem of the
//! graphics card or of the memory by aborting, which would take the editor and the unsaved work with it. The
//! process is another copy of the program that is already running, so there is nothing else to install or sign:
//! **every program that calls [`transcribe`] must call [`worker_main`] first thing in `main`**.
//!
//! macOS uses Metal and falls back to the processor. Windows uses only the processor, on purpose: ggml's Vulkan
//! backend imports `vulkan-1.dll`, so a computer without a Vulkan driver could not even open the app; loading
//! the DLL late is not enough either, because this ggml touches Vulkan while listing its devices, also when it
//! was told not to use the GPU.
//!
//! The C++ part is configured in `whisper.cmake`.

mod download;
mod engine;
mod host;
mod models;
mod plan;
mod words;
mod worker;

pub use download::download;
pub use host::transcribe;
pub use models::{installed, models, remove, ModelInfo};
pub use worker::worker_main;

// Built from another folder, cargo would miss the settings and ggml would tune itself to this very processor.
const _: &str = env!(
    "CMAKE_PROJECT_INCLUDE",
    "run cargo from the takeo folder, so that takeo/.cargo/config.toml is read"
);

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
