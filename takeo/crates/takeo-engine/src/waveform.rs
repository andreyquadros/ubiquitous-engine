//! Waveforms of the timeline, kept in the project folder.

use crate::{cache_name, project, sound_cache, ProjectDir, Result};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::UNIX_EPOCH;
use takeo_media::audio;
use takeo_media::MediaError;

const MAGIC: &[u8; 4] = b"TWF1";

/// Peaks 0..1 of an audio file, `per_second` values per second, for the timeline. Cached in the project folder.
/// Reading a long file takes seconds the first time: call it from a worker thread.
pub fn waveform(dir: &ProjectDir, path: &str, per_second: u32) -> Result<Vec<f32>> {
    let per_second = per_second.clamp(1, 1000);
    let cancel = AtomicBool::new(false);
    if path.starts_with("builtin:") {
        let bed = takeo_media::beds::bed(path).ok_or_else(|| MediaError::NotFound(path.into()))?;
        return Ok(audio::peaks(&mut audio::MemSource(bed), per_second, &cancel)?);
    }
    let file = dir.resolve(path);
    let stamp = stamp(&file)?;
    let cache = dir
        .cache_dir()
        .join(cache_name("wave", &format!("{path} {per_second}"), "bin"));
    if let Some(v) = std::fs::read(&cache).ok().and_then(|b| decode(&b, &stamp)) {
        return Ok(v);
    }
    let mut src = audio::open(&file, Some(&sound_cache(dir, path)), &cancel)?;
    let v = audio::peaks(&mut *src, per_second, &cancel)?;
    let mut b = Vec::with_capacity(20 + v.len() * 2);
    b.extend_from_slice(MAGIC);
    b.extend_from_slice(&stamp);
    b.extend(
        v.iter()
            .flat_map(|p| ((p * 65535.0).round() as u16).to_le_bytes()),
    );
    if let Err(e) = std::fs::create_dir_all(dir.cache_dir()).and_then(|_| project::replace(&cache, &b)) {
        tracing::warn!(error = %e, "waveform not cached");
    }
    Ok(v)
}

/// Size and date: enough to notice that a file was replaced.
fn stamp(file: &Path) -> Result<[u8; 16]> {
    let m = std::fs::metadata(file).map_err(|_| MediaError::NotFound(file.into()))?;
    let t = m
        .modified()?
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    let mut s = [0; 16];
    s[..8].copy_from_slice(&m.len().to_le_bytes());
    s[8..].copy_from_slice(&t.to_le_bytes());
    Ok(s)
}
fn decode(b: &[u8], stamp: &[u8; 16]) -> Option<Vec<f32>> {
    let body = b.strip_prefix(MAGIC)?.strip_prefix(stamp)?;
    Some(
        body.chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]) as f32 / 65535.0)
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peaks_are_cached_until_the_file_changes() {
        let t = tempfile::tempdir().unwrap();
        let d = ProjectDir::create(t.path(), "a").unwrap();
        let wav = |gain: f32| {
            // Silence, then a tone.
            let s: Vec<f32> = (0..48_000)
                .flat_map(|i| {
                    let v = if i < 24_000 {
                        0.0
                    } else {
                        gain * (i as f32 * 0.1).sin()
                    };
                    [v, v]
                })
                .collect();
            audio::write_wav(&d.dir.join("a.wav"), &s).unwrap();
        };
        wav(0.5);
        let v = waveform(&d, "a.wav", 10).unwrap();
        assert_eq!(v.len(), 10);
        assert!(
            v[..5].iter().all(|p| *p == 0.0) && v[5..].iter().all(|p| (p - 0.5).abs() < 0.01),
            "{v:?}"
        );
        let again = waveform(&d, "a.wav", 10).unwrap();
        assert!(v.iter().zip(&again).all(|(a, b)| (a - b).abs() < 1e-4));
        assert!(std::fs::read_dir(d.cache_dir()).unwrap().count() > 0);
        // A second passes on file systems with coarse dates; the size changes here anyway.
        wav(1.0);
        std::fs::OpenOptions::new()
            .append(true)
            .open(d.dir.join("a.wav"))
            .unwrap()
            .set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(5))
            .unwrap();
        assert!(waveform(&d, "a.wav", 10).unwrap()[7] > 0.95);
        assert!(waveform(&d, "nada.wav", 10).is_err());
        assert!(!waveform(&d, "builtin:calm", 10).unwrap().is_empty());
    }
}
