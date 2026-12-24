//! Puts the pieces together, without an interface: project folders, the preview player, the export and the
//! one-click "record, and the video comes out finished" pipeline. The app and the CLI are thin layers over it.

mod camera;
mod decode;
mod demo;
mod export;
mod face;
mod pipeline;
mod player;
mod project;
mod sound;
mod still;
mod waveform;

pub use camera::{camera_moments, find_faces, CameraMoments};
pub use demo::demo_project;
pub use export::{bitrate, video_codec, ExportJob, ExportProgress};
pub use pipeline::{auto_edit, AutoOutcome, AutoRequest, Stage, Transcriber};
pub use player::Player;
pub use project::{finish_recording, NewProject, Opened, ProjectDir, DOCUMENT};
pub use still::thumbnail;
pub use waveform::waveform;

use std::path::PathBuf;

pub type Result<T, E = anyhow::Error> = std::result::Result<T, E>;

/// The errors that a caller treats differently from "show the text". Find them with `err.downcast_ref::<Error>()`.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum Error {
    #[error("cancelado")]
    Cancelled,
    #[error("este projeto foi feito numa versão mais nova do Takeo; atualize o programa para abri-lo")]
    NewerProject,
    #[error("faltam arquivos do projeto: {}", names(.0))]
    MissingFiles(Vec<String>),
    #[error("o disco está cheio: libere espaço e tente de novo")]
    DiskFull,
}
fn names(v: &[String]) -> String {
    let mut s = v.iter().take(5).cloned().collect::<Vec<_>>().join(", ");
    if v.len() > 5 {
        s += &format!(" e mais {}", v.len() - 5);
    }
    s
}

/// The reason of a failure in terms that help the person: what a codec says when the disk fills up does not.
pub(crate) fn explain(e: anyhow::Error, what: &str) -> anyhow::Error {
    if e.is::<Error>() {
        return e;
    }
    if matches!(
        e.downcast_ref::<takeo_media::MediaError>(),
        Some(takeo_media::MediaError::Cancelled)
    ) {
        return Error::Cancelled.into();
    }
    if is_disk_full(&e) {
        return Error::DiskFull.into();
    }
    if what.is_empty() {
        e
    } else {
        e.context(what.to_string())
    }
}
fn is_disk_full(e: &anyhow::Error) -> bool {
    let by_code = e.chain().any(|c| {
        let io = match c.downcast_ref::<takeo_media::MediaError>() {
            // Transparent, so it hides from the chain.
            Some(takeo_media::MediaError::Io(io)) => Some(io),
            _ => c.downcast_ref::<std::io::Error>(),
        };
        io.is_some_and(|e| e.kind() == std::io::ErrorKind::StorageFull)
    });
    // Codecs only hand over a text. ENOSPC as ffmpeg writes it, HRESULT 0x80070070, AVErrorDiskFull.
    let text = format!("{e:#}").to_lowercase();
    by_code
        || [
            "no space left",
            "not enough space on the disk",
            "disk full",
            "0x80070070",
            "-11807",
        ]
        .iter()
        .any(|s| text.contains(s))
}

/// Name for a file of the cache, stable between runs and versions.
pub(crate) fn cache_name(kind: &str, key: &str, ext: &str) -> PathBuf {
    let h = key.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{kind}-{h:016x}.{ext}").into()
}

/// Where the decoded copy of a compressed sound goes. The same name that `takeo_media`'s mixer uses, so that a
/// long file is only decoded once.
pub(crate) fn sound_cache(dir: &ProjectDir, path: &str) -> PathBuf {
    let full = dir.resolve(path);
    dir.cache_dir()
        .join(cache_name("audio", &full.to_string_lossy(), "wav"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::anyhow;

    #[test]
    fn a_full_disk_is_named_whatever_reports_it() {
        for e in [
            anyhow::Error::from(std::io::Error::from(std::io::ErrorKind::StorageFull)).context("x"),
            anyhow!("ffmpeg: av_interleaved_write_frame(): No space left on device"),
            takeo_media::MediaError::Io(std::io::Error::from(std::io::ErrorKind::StorageFull)).into(),
        ] {
            assert_eq!(explain(e, "y").downcast_ref::<Error>(), Some(&Error::DiskFull));
        }
        let e = explain(anyhow!("codec"), "não deu");
        assert_eq!(format!("{e:#}"), "não deu: codec");
        assert_eq!(
            explain(takeo_media::MediaError::Cancelled.into(), "x").downcast_ref(),
            Some(&Error::Cancelled)
        );
    }
    #[test]
    fn a_long_list_of_missing_files_is_shortened() {
        let e = Error::MissingFiles((0..8).map(|i| format!("{i}.png")).collect());
        assert_eq!(
            e.to_string(),
            "faltam arquivos do projeto: 0.png, 1.png, 2.png, 3.png, 4.png e mais 3"
        );
    }
}
