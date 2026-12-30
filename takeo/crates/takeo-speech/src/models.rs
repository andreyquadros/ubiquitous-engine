//! The models on offer.

use std::path::{Path, PathBuf};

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

// The commit is pinned: a file replaced at the source would no longer match the hash.
macro_rules! url {
    ($file:literal) => {
        concat!(
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/",
            $file
        )
    };
}

/// From the lightest to the most accurate. All of them speak about a hundred languages.
pub fn models() -> &'static [ModelInfo] {
    const MODELS: &[ModelInfo] = &[
        ModelInfo {
            id: "base-q5_1",
            label: "Rápido",
            url: url!("ggml-base-q5_1.bin"),
            bytes: 59_707_625,
            sha256: "422f1ae452ade6f30a004d7e5c6a43195e4433bc370bf23fac9cc591f01a8898",
            recommended: false,
        },
        ModelInfo {
            id: "small-q5_1",
            label: "Equilibrado",
            url: url!("ggml-small-q5_1.bin"),
            bytes: 190_085_487,
            sha256: "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb",
            recommended: true,
        },
        ModelInfo {
            id: "large-v3-turbo-q5_0",
            label: "Mais preciso, mais lento",
            url: url!("ggml-large-v3-turbo-q5_0.bin"),
            bytes: 574_041_195,
            sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
            recommended: false,
        },
    ];
    MODELS
}

pub(crate) fn file(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("ggml-{id}.bin"))
}

/// Path of an installed model. The hash was checked by the download; here only the size is.
pub fn installed(models_dir: &Path, id: &str) -> Option<PathBuf> {
    let m = models().iter().find(|m| m.id == id)?;
    let path = file(models_dir, m.id);
    std::fs::metadata(&path)
        .is_ok_and(|s| s.is_file() && s.len() == m.bytes)
        .then_some(path)
}

/// Deletes an installed model: to have the space back, or to download again one that was damaged on the disk.
pub fn remove(models_dir: &Path, id: &str) -> std::io::Result<()> {
    match installed(models_dir, id) {
        Some(path) => std::fs::remove_file(path),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_usable() {
        assert_eq!(models().iter().filter(|m| m.recommended).count(), 1);
        for (i, m) in models().iter().enumerate() {
            assert!(m.url.ends_with(&format!("/ggml-{}.bin", m.id)), "{}", m.id);
            assert_eq!(m.sha256.len(), 64);
            assert!(m
                .sha256
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
            assert!(models()[..i].iter().all(|o| o.id != m.id && o.sha256 != m.sha256));
        }
    }

    #[test]
    fn half_a_model_is_not_installed() {
        let dir = tempfile::tempdir().unwrap();
        let m = &models()[0];
        assert_eq!(installed(dir.path(), m.id), None);
        let path = file(dir.path(), m.id);
        let f = std::fs::File::create(&path).unwrap();
        f.set_len(m.bytes - 1).unwrap();
        assert_eq!(installed(dir.path(), m.id), None);
        f.set_len(m.bytes).unwrap();
        assert_eq!(installed(dir.path(), m.id), Some(path));
        assert_eq!(installed(dir.path(), "../base-q5_1"), None);
        remove(dir.path(), m.id).unwrap();
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        remove(dir.path(), m.id).unwrap();
    }
}
