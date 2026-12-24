//! Audio files as 48 kHz stereo f32 with random access by time, and what is measured on them.

use crate::resample::Resampler;
use crate::wav::{downmix, Stamp, Wav, WavWriter};
use crate::*;
use std::panic::{catch_unwind, AssertUnwindSafe};
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use takeo_core::autoedit::LevelTrack;
use takeo_core::model::new_id;
use takeo_core::time::SEC;

/// Every sample in the program runs at this rate.
pub const RATE: u32 = 48_000;

pub fn us_to_frames(t: Us) -> i64 {
    ((t as i128 * RATE as i128 + SEC as i128 / 2).div_euclid(SEC as i128)) as i64
}
pub fn frames_to_us(n: i64) -> Us {
    ((n as i128 * SEC as i128 + RATE as i128 / 2).div_euclid(RATE as i128)) as Us
}

/// Interleaved stereo at 48 kHz.
pub trait AudioSource: Send {
    /// Length in stereo frames.
    fn frames(&self) -> u64;
    /// Fills `out` from frame `at`. Before the start and after the end there is silence, not an error.
    fn read(&mut self, at: i64, out: &mut [f32]) -> Result<()>;
}

/// Sound that lives in memory.
pub struct MemSource(pub Arc<Vec<f32>>);
impl AudioSource for MemSource {
    fn frames(&self) -> u64 {
        self.0.len() as u64 / 2
    }
    fn read(&mut self, at: i64, out: &mut [f32]) -> Result<()> {
        out.fill(0.0);
        let n = self.frames() as i64;
        let from = at.clamp(0, n);
        let to = at.saturating_add(out.len() as i64 / 2).clamp(from, n);
        let len = (to - from) as usize * 2;
        if len > 0 {
            let dst = (from - at) as usize * 2;
            out[dst..dst + len].copy_from_slice(&self.0[from as usize * 2..][..len]);
        }
        Ok(())
    }
}

/// A WAV already at 48 kHz, read from the disk as needed.
struct WavSource {
    wav: Wav,
    /// Keeps a cache made for this source alone until it is closed.
    _temp: Option<tempfile::TempPath>,
}
impl AudioSource for WavSource {
    fn frames(&self) -> u64 {
        self.wav.frames()
    }
    fn read(&mut self, at: i64, out: &mut [f32]) -> Result<()> {
        self.wav.read(at, out)
    }
}

/// Opens any audio file, or the sound of a video. A 48 kHz WAV (our recordings) is read in place; anything else
/// is decoded once to `cache`, or to a temporary file that disappears with the source. Memory stays small
/// whatever the length. A cache made from a file that has changed since is made again.
pub fn open(path: &Path, cache: Option<&Path>, cancel: &AtomicBool) -> Result<Box<dyn AudioSource>> {
    must_exist(path)?;
    if let Ok(wav) = Wav::open(path) {
        if wav.rate() == RATE {
            return Ok(Box::new(WavSource { wav, _temp: None }));
        }
    }
    let stamp = Stamp::of(path)?;
    let Some(cache) = cache else {
        let temp = tempfile::Builder::new()
            .prefix("takeo-")
            .suffix(".wav")
            .tempfile()?
            .into_temp_path();
        decode_file(path, &temp, stamp, cancel)?;
        return Ok(Box::new(WavSource {
            wav: Wav::open(&temp)?,
            _temp: Some(temp),
        }));
    };
    let fresh = |c: &Path| Wav::open(c).ok().filter(|w| w.stamp == Some(stamp));
    if let Some(wav) = fresh(cache) {
        return Ok(Box::new(WavSource { wav, _temp: None }));
    }
    if let Some(d) = cache.parent() {
        std::fs::create_dir_all(d)?;
    }
    // Two windows may open the same file at once: each writes its own and the last rename wins. `persist` cannot
    // replace a file that is being read on Windows, which is what happens when the original of a sound that is
    // playing changes; `rename` can.
    let part = tempfile::TempPath::try_from_path(cache.with_file_name(format!(".{}.part", new_id("audio"))))?;
    decode_file(path, &part, stamp, cancel)?;
    if let Err(e) = std::fs::rename(&part, cache) {
        tracing::warn!("the cache of {} could not be replaced: {e}", path.display());
        return Ok(Box::new(WavSource {
            wav: Wav::open(&part)?,
            _temp: Some(part),
        }));
    }
    let wav = Wav::open(cache)?;
    Ok(Box::new(WavSource { wav, _temp: None }))
}

/// Saves interleaved stereo at 48 kHz as 16-bit WAV.
pub fn write_wav(path: &Path, stereo: &[f32]) -> Result<()> {
    let mut w = WavWriter::create(path, None)?;
    w.write(stereo)?;
    w.finish()
}

/// Receives interleaved stereo at 48 kHz, piece by piece.
pub type Sink<'a> = dyn FnMut(&[f32]) -> Result<()> + 'a;
type Method = fn(&Path, &AtomicBool, &mut Sink) -> Result<()>;

fn decode_file(path: &Path, to: &Path, stamp: Stamp, cancel: &AtomicBool) -> Result<()> {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    // The system decoders know more variants of AAC, but return the whole track in memory: not for a long one.
    let short = crate::probe(path).map_or(true, |i| i.duration < 600 * SEC);
    let methods: &[Method] = match ext.as_str() {
        "wav" | "wave" => &[from_wav, decode_symphonia, from_system],
        "mp3" | "flac" | "ogg" | "oga" | "aac" | "aif" | "aiff" | "caf" => &[decode_symphonia, from_system],
        _ if short => &[from_system, decode_symphonia],
        _ => &[decode_symphonia, from_system],
    };
    let mut first = None;
    for m in methods {
        check(cancel)?;
        let mut w = WavWriter::create(to, Some(stamp))?;
        let mut disk = false;
        let mut frames = 0u64;
        let r = m(path, cancel, &mut |s| {
            frames += s.len() as u64 / 2;
            w.write(s).inspect_err(|_| disk = true)
        });
        match r {
            Ok(()) if frames > 0 => return w.finish(),
            Ok(()) => {
                first.get_or_insert(MediaError::Unsupported("o arquivo não tem áudio".into()));
            }
            Err(MediaError::Cancelled) => return Err(MediaError::Cancelled),
            // Another decoder will not make room on the disk.
            Err(e) if disk => return Err(e),
            Err(e) => {
                tracing::debug!(path = %path.display(), error = %e, "audio decoder failed, trying the next");
                first.get_or_insert(e);
            }
        }
    }
    Err(first.unwrap_or_else(|| MediaError::Unsupported("áudio".into())))
}

fn from_wav(path: &Path, cancel: &AtomicBool, sink: &mut Sink) -> Result<()> {
    let mut w = Wav::open(path)?;
    let mut r = Resampler::new(w.rate(), RATE, 2);
    let mut buf = vec![0f32; 32_768];
    let mut out = vec![];
    let mut at = 0u64;
    while at < w.frames() {
        check(cancel)?;
        let n = (w.frames() - at).min(buf.len() as u64 / 2) as usize;
        w.read(at as i64, &mut buf[..n * 2])?;
        out.clear();
        r.push(&buf[..n * 2], &mut out);
        sink(&out)?;
        at += n as u64;
    }
    out.clear();
    r.finish(&mut out);
    sink(&out)
}

fn from_system(path: &Path, cancel: &AtomicBool, sink: &mut Sink) -> Result<()> {
    if choice() != Choice::Ffmpeg {
        match os::decode_audio(path) {
            Ok(all) => {
                return all.chunks(1 << 16).try_for_each(|c| {
                    check(cancel)?;
                    sink(c)
                })
            }
            Err(MediaError::Cancelled) => return Err(MediaError::Cancelled),
            Err(e) if choice() == Choice::Native => return Err(e),
            Err(MediaError::NoBackend(_)) => {}
            Err(e) => tracing::warn!(error = %e, "native audio decoder failed, trying ffmpeg"),
        }
    }
    ffmpeg::decode_audio_to(path, cancel, sink)
}

/// A decoder fed with a hostile file may panic; that must cost the file, not the program.
fn guarded<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    catch_unwind(AssertUnwindSafe(f))
        .unwrap_or_else(|_| Err(MediaError::Unsupported("arquivo de áudio corrompido".into())))
}
fn sym(e: SymError) -> MediaError {
    MediaError::Unsupported(format!("áudio: {e}"))
}
fn sym_open(path: &Path) -> Result<Box<dyn FormatReader>> {
    let mut hint = Hint::new();
    if let Some(e) = path.extension() {
        hint.with_extension(&e.to_string_lossy());
    }
    let mss = MediaSourceStream::new(Box::new(std::fs::File::open(path)?), Default::default());
    symphonia::default::get_probe()
        .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
        .map_err(sym)
}

/// Duration by reading only the container; `None` when the format is not known.
pub(crate) fn probe(path: &Path) -> Option<MediaInfo> {
    guarded(|| {
        let f = sym_open(path)?;
        let t = f
            .default_track(TrackType::Audio)
            .ok_or_else(|| MediaError::Unsupported("sem áudio".into()))?;
        let d = match (t.time_base, t.duration) {
            (Some(tb), Some(d)) => {
                d.get() as i128 * tb.numer.get() as i128 * SEC as i128 / tb.denom.get() as i128
            }
            _ => 0,
        };
        Ok(MediaInfo {
            duration: d.clamp(0, i64::MAX as i128) as Us,
            has_audio: true,
            ..Default::default()
        })
    })
    .ok()
}

/// Decodes without the system and without ffmpeg: WAV, MP3, FLAC, Vorbis, ALAC and AAC, also inside MP4 and
/// Matroska. Streams interleaved stereo at 48 kHz.
pub fn decode_symphonia(path: &Path, cancel: &AtomicBool, sink: &mut Sink<'_>) -> Result<()> {
    guarded(|| {
        let mut format = sym_open(path)?;
        let track = format
            .default_track(TrackType::Audio)
            .ok_or_else(|| MediaError::Unsupported("o arquivo não tem áudio".into()))?;
        let (id, tb) = (track.id, track.time_base);
        let params = track
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .ok_or_else(|| MediaError::Unsupported("codec de áudio desconhecido".into()))?;
        let mut dec = symphonia::default::get_codecs()
            .make_audio_decoder(params, &AudioDecoderOptions::default())
            .map_err(sym)?;
        // Containers with several tracks say when each sample plays; the plain formats just follow on.
        let edit = mp4_audio_edit(path);
        let timed = edit.is_some() || format.format_info().short_name.contains("matroska");
        let mut resampler: Option<(u32, Resampler)> = None;
        let (mut pcm, mut stereo, mut out) = (vec![], vec![], vec![]);
        // In frames of the file's own rate.
        let mut made = 0i64;
        let mut errors = 0;
        loop {
            check(cancel)?;
            let packet = match format.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) => break,
                Err(SymError::ResetRequired) => break,
                // The end of a truncated file; what came before is good.
                Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
                Err(e) if made > 0 => {
                    tracing::warn!(error = %e, "audio file is damaged from here on");
                    break;
                }
                Err(e) => return Err(sym(e)),
            };
            if packet.track_id != id {
                continue;
            }
            let buf = match dec.decode(&packet) {
                Ok(b) => b,
                Err(SymError::DecodeError(_) | SymError::IoError(_)) if errors < 1000 => {
                    errors += 1;
                    continue;
                }
                Err(e) => return Err(sym(e)),
            };
            let (rate, ch) = (buf.spec().rate(), buf.spec().channels().count());
            if buf.frames() == 0 || ch == 0 || rate == 0 {
                continue;
            }
            buf.copy_to_vec_interleaved::<f32>(&mut pcm);
            let mix = downmix(ch);
            stereo.clear();
            for f in pcm.chunks_exact(ch) {
                let mut o = [0f32; 2];
                for (v, m) in f.iter().zip(&mix) {
                    let v = if v.is_finite() { *v } else { 0.0 };
                    o[0] += v * m[0];
                    o[1] += v * m[1];
                }
                stereo.extend(o);
            }
            if let (true, Some(tb)) = (timed, tb) {
                let frames = |n: i128, d: i128| (n * rate as i128 / d.max(1)) as i64;
                let e = edit.unwrap_or_default();
                let at = frames(
                    packet.pts.get() as i128 * tb.numer.get() as i128,
                    tb.denom.get() as i128,
                ) - frames(e.skip as i128, e.scale as i128)
                    + frames(e.delay as i128, e.movie_scale as i128);
                let gap = at - made;
                if gap < 0 {
                    // Encoder delay, cut by the edit list.
                    let n = (gap.unsigned_abs() as usize * 2).min(stereo.len());
                    if made == 0 || n / 2 > rate as usize / 50 {
                        stereo.drain(..n);
                    }
                } else if gap > rate as i64 / 50 && gap < rate as i64 * 3600 {
                    stereo.splice(0..0, std::iter::repeat_n(0.0, gap as usize * 2));
                }
                if e.length > 0 {
                    let end = frames((e.delay + e.length) as i128, e.movie_scale as i128);
                    stereo.truncate((end - made).max(0) as usize * 2);
                }
            }
            made += stereo.len() as i64 / 2;
            out.clear();
            if resampler.as_ref().is_none_or(|r| r.0 != rate) {
                if let Some((_, mut old)) = resampler.take() {
                    old.finish(&mut out);
                }
                resampler = Some((rate, Resampler::new(rate, RATE, 2)));
            }
            if let Some((_, r)) = &mut resampler {
                r.push(&stereo, &mut out);
            }
            sink(&out)?;
        }
        if let Some((_, mut r)) = resampler {
            out.clear();
            r.finish(&mut out);
            sink(&out)?;
        }
        Ok(())
    })
}

/// What the edit list of an MP4 says about its audio track. AAC starts with a thousand or two samples of encoder
/// delay and only this table tells how many; ignoring it puts the sound 20 to 45 ms late.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Edit {
    /// Media time where playing starts, in units of `scale`.
    skip: i64,
    scale: u32,
    /// Silence before it and length, in units of `movie_scale`. A length of 0 means up to the end.
    delay: i64,
    length: i64,
    movie_scale: u32,
}
fn mp4_audio_edit(path: &Path) -> Option<Edit> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let mut at = 0u64;
    let mut seen_ftyp = false;
    let moov = loop {
        f.seek(SeekFrom::Start(at)).ok()?;
        let mut h = [0u8; 16];
        f.read_exact(&mut h[..8]).ok()?;
        let mut size = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as u64;
        let mut head = 8;
        if size == 1 {
            f.read_exact(&mut h[8..]).ok()?;
            size = u64::from_be_bytes(h[8..].try_into().ok()?);
            head = 16;
        } else if size == 0 {
            size = len - at;
        }
        match &h[4..8] {
            b"ftyp" => seen_ftyp = true,
            _ if !seen_ftyp && at > 0 => return None,
            b"moov" => {
                // An index of 64 MB would describe days of video.
                let n = size.checked_sub(head)?.min(64 << 20);
                let mut b = vec![];
                f.take(n).read_to_end(&mut b).ok()?;
                break b;
            }
            _ => {}
        }
        if size < head {
            return None;
        }
        at = at.checked_add(size)?;
    };
    fn child<'a>(b: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
        boxes(b).find(|(k, _)| k == kind).map(|(_, b)| b)
    }
    fn boxes(mut b: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
        std::iter::from_fn(move || {
            let n = u32::from_be_bytes(b.get(..4)?.try_into().ok()?) as usize;
            let k: [u8; 4] = b.get(4..8)?.try_into().ok()?;
            let body = b.get(8..n)?;
            b = &b[n..];
            Some((k, body))
        })
    }
    let u32be = |b: &[u8], i: usize| Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?));
    let i64be = |b: &[u8], i: usize| Some(i64::from_be_bytes(b.get(i..i + 8)?.try_into().ok()?));
    // Version 1 has 64-bit dates before the scale.
    let scale = |b: &[u8]| u32be(b, if *b.first()? == 1 { 20 } else { 12 });
    let movie_scale = scale(child(&moov, b"mvhd")?)?;
    let trak = boxes(&moov).filter(|(k, _)| k == b"trak").find_map(|(_, t)| {
        let hdlr = child(child(t, b"mdia")?, b"hdlr")?;
        (hdlr.get(8..12)? == b"soun").then_some(t)
    })?;
    let mut e = Edit {
        scale: scale(child(child(trak, b"mdia")?, b"mdhd")?)?,
        movie_scale,
        ..Default::default()
    };
    let Some(elst) = child(trak, b"edts").and_then(|b| child(b, b"elst")) else {
        return Some(e);
    };
    let wide = *elst.first()? == 1;
    let size = if wide { 20 } else { 12 };
    for r in elst.get(8..)?.chunks_exact(size).take(u32be(elst, 4)? as usize) {
        let (d, m) = if wide {
            (i64be(r, 0)?, i64be(r, 8)?)
        } else {
            (u32be(r, 0)? as i64, u32be(r, 4)? as i32 as i64)
        };
        let d = d.clamp(0, 1 << 40);
        if m < 0 {
            e.delay += d;
        } else {
            (e.skip, e.length) = (m.min(1 << 40), d);
            break;
        }
    }
    Some(e)
}

// ----------------------------------------------------------------------------------------- measurements

fn blocks(
    src: &mut dyn AudioSource,
    size: usize,
    cancel: &AtomicBool,
    f: &mut dyn FnMut(&[f32]),
) -> Result<()> {
    let total = src.frames();
    let mut buf = vec![0f32; size * 2];
    let mut at = 0u64;
    while at < total {
        check(cancel)?;
        let n = (total - at).min(size as u64) as usize;
        src.read(at as i64, &mut buf[..n * 2])?;
        f(&buf[..n * 2]);
        at += n as u64;
    }
    Ok(())
}

/// Highest sample, 0..1, of each 1/`per_second` of a second: the waveform of the timeline.
pub fn peaks(src: &mut dyn AudioSource, per_second: u32, cancel: &AtomicBool) -> Result<Vec<f32>> {
    let per_second = per_second.clamp(1, RATE) as u64;
    let mut out = vec![0f32; (src.frames() * per_second).div_ceil(RATE as u64) as usize];
    let mut at = 0u64;
    blocks(src, 1 << 15, cancel, &mut |b| {
        for f in b.chunks_exact(2) {
            if let Some(o) = out.get_mut((at * per_second / RATE as u64) as usize) {
                *o = o.max(f[0].abs()).max(f[1].abs());
            }
            at += 1;
        }
    })?;
    out.iter_mut().for_each(|v| *v = v.min(1.0));
    Ok(out)
}

/// 16 kHz mono, what speech recognisers want.
pub fn speech_16k(src: &mut dyn AudioSource, cancel: &AtomicBool) -> Result<Vec<f32>> {
    let mut r = Resampler::new(RATE, 16_000, 1);
    let mut out = Vec::with_capacity(src.frames() as usize / 3 + 1);
    let mut mono = vec![];
    blocks(src, 1 << 15, cancel, &mut |b| {
        mono.clear();
        mono.extend(b.chunks_exact(2).map(|f| (f[0] + f[1]) * 0.5));
        r.push(&mono, &mut out);
    })?;
    r.finish(&mut out);
    Ok(out)
}

/// Quietest level reported; digital silence.
pub const FLOOR_DB: f32 = -120.0;

/// Speech level for the automatic edit: RMS of 20 ms every 10 ms after a 100 Hz high-pass (rumble and mains hum
/// would read as sound). Value `i` covers `[i * hop, i * hop + 20 ms)`. `voice` also runs the voice detector,
/// about ten times slower than the level alone.
pub fn levels_track(
    src: &mut dyn AudioSource,
    voice: bool,
    progress: &mut dyn FnMut(f32),
    cancel: &AtomicBool,
) -> Result<LevelTrack> {
    const HOP: usize = RATE as usize / 100;
    let hp = dsp::Biquad::high_pass(100.0, std::f32::consts::FRAC_1_SQRT_2);
    let mut state = [0f32; 2];
    let mut det = voice.then(dsp::VoiceDetector::new);
    // Energy and length of each hop; a value joins two of them.
    let hops = src.frames().div_ceil(HOP as u64) as usize;
    let mut energy: Vec<f64> = Vec::with_capacity(hops);
    let mut prob = vec![];
    let mut last = HOP;
    blocks(src, HOP * 64, cancel, &mut |b| {
        for hop in b.chunks(HOP * 2) {
            let mut e = 0f64;
            let mut mono = [0f32; HOP];
            for (m, f) in mono.iter_mut().zip(hop.chunks_exact(2)) {
                *m = (f[0] + f[1]) * 0.5;
                let y = hp.run(*m, &mut state);
                e += (y * y) as f64;
            }
            last = hop.len() / 2;
            energy.push(e);
            if let Some(d) = &mut det {
                prob.push(d.run(&mono));
            }
        }
        progress(energy.len() as f32 / hops as f32);
    })?;
    let n = energy.len();
    let db = (0..n)
        .map(|i| {
            let len = |i: usize| if i + 1 == n { last } else { HOP };
            let (e, l) = match energy.get(i + 1) {
                Some(b) => (energy[i] + b, len(i) + len(i + 1)),
                None => (energy[i], len(i)),
            };
            ((10.0 * (e / l.max(1) as f64).max(1e-12).log10()) as f32).max(FLOOR_DB)
        })
        .collect();
    // The detector looks at the current and the previous hop, so its answer for hop i + 1 is the one for `i`.
    if prob.len() > 1 {
        prob.remove(0);
        prob.push(*prob.last().unwrap_or(&0.0));
    }
    Ok(LevelTrack {
        hop: LevelTrack::HOP,
        db,
        voice: prob,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    static GO: AtomicBool = AtomicBool::new(false);

    fn tone(hz: f32, amp: f32, secs: f32) -> Vec<f32> {
        (0..(secs * RATE as f32) as usize)
            .flat_map(|i| {
                let v = (i as f32 * hz * std::f32::consts::TAU / RATE as f32).sin() * amp;
                [v, v]
            })
            .collect()
    }
    fn mem(v: Vec<f32>) -> MemSource {
        MemSource(Arc::new(v))
    }

    #[test]
    fn reading_around_the_edges_gives_silence() {
        let mut m = mem(vec![1.0, 2.0, 3.0, 4.0]);
        let mut o = [9.0; 8];
        m.read(-1, &mut o).unwrap();
        assert_eq!(o, [0.0, 0.0, 1.0, 2.0, 3.0, 4.0, 0.0, 0.0]);
        for at in [i64::MIN, -100, 2, 1000, i64::MAX] {
            let mut o = [9.0; 4];
            m.read(at, &mut o).unwrap();
            assert_eq!(o, [0.0; 4], "{at}");
        }
    }
    #[test]
    fn time_and_frames_agree_over_long_files() {
        for n in [0i64, 1, 47_999, 48_000 * 3600 * 10 + 7] {
            assert_eq!(us_to_frames(frames_to_us(n)), n);
        }
        assert_eq!(us_to_frames(-SEC), -48_000);
    }
    #[test]
    fn peaks_follow_the_sound() {
        let mut v = tone(500.0, 0.5, 1.0);
        v.extend(vec![0.0; RATE as usize]);
        v.extend(vec![3.0; 10]);
        let p = peaks(&mut mem(v), 50, &GO).unwrap();
        assert_eq!(p.len(), 76);
        assert!(p[..50].iter().all(|v| (*v - 0.5).abs() < 0.01));
        assert!(p[50..75].iter().all(|v| *v == 0.0));
        assert_eq!(p[75], 1.0);
    }
    #[test]
    fn levels_are_dbfs_and_ignore_rumble() {
        let mut v = tone(1000.0, 0.5, 1.0);
        v.extend(tone(20.0, 0.5, 1.0));
        v.extend(vec![0.0; RATE as usize * 2]);
        let mut told = vec![];
        let l = levels_track(&mut mem(v), true, &mut |k| told.push(k), &GO).unwrap();
        assert!(
            told.len() > 4 && told.is_sorted() && told.last() == Some(&1.0),
            "{told:?}"
        );
        assert_eq!((l.hop, l.db.len(), l.voice.len()), (10_000, 300, 300));
        // RMS of a sine is 3 dB under its peak.
        assert!((l.db[50] + 9.03).abs() < 0.1, "{}", l.db[50]);
        assert!(l.db[150] < -33.0, "{}", l.db[150]);
        assert_eq!(l.db[250], FLOOR_DB);
        let nothing = levels_track(&mut mem(vec![]), true, &mut |_| {}, &GO).unwrap();
        assert!(nothing.db.is_empty());
    }
    #[test]
    fn cancelling_stops() {
        let c = AtomicBool::new(true);
        let mut m = mem(vec![0.0; 100]);
        assert!(matches!(peaks(&mut m, 10, &c), Err(MediaError::Cancelled)));
        assert!(matches!(speech_16k(&mut m, &c), Err(MediaError::Cancelled)));
    }
    #[test]
    fn garbage_is_an_error() {
        let d = tempfile::tempdir().unwrap();
        for ext in ["mp3", "m4a", "ogg", "flac", "wav", "bin"] {
            let p = d.path().join(format!("x.{ext}"));
            let junk: Vec<u8> = (0..50_000u32)
                .map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8)
                .collect();
            for b in [vec![], junk] {
                std::fs::write(&p, b).unwrap();
                assert!(open(&p, None, &GO).is_err(), "{ext}");
            }
        }
    }
    #[test]
    fn a_wav_of_another_rate_is_converted_and_cached() {
        let d = tempfile::tempdir().unwrap();
        let (p, c) = (d.path().join("a.wav"), d.path().join("cache/a.wav"));
        let write = |hz: f32, frames: u32| {
            let mut b = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
            b.extend(24_000u32.to_le_bytes());
            b.extend(48_000u32.to_le_bytes());
            b.extend([2, 0, 16, 0]);
            b.extend(b"data");
            b.extend((frames * 2).to_le_bytes());
            for i in 0..frames {
                let v = (i as f32 * hz * std::f32::consts::TAU / 24_000.0).sin() * 0.5;
                b.extend(((v * 32767.0) as i16).to_le_bytes());
            }
            std::fs::write(&p, b).unwrap();
        };
        write(440.0, 24_000);
        let mut s = open(&p, Some(&c), &GO).unwrap();
        assert_eq!(s.frames(), 48_000);
        let mut got = vec![0.0; 4000];
        s.read(10_000, &mut got).unwrap();
        for (g, w) in got.iter().zip(&tone(440.0, 0.5, 1.0)[20_000..]) {
            assert!((g - w).abs() < 1e-3);
        }
        let made = std::fs::metadata(&c).unwrap().modified().unwrap();
        open(&p, Some(&c), &GO).unwrap();
        assert_eq!(std::fs::metadata(&c).unwrap().modified().unwrap(), made);
        // The original was replaced: the old cache must not be heard.
        write(440.0, 12_000);
        assert_eq!(open(&p, Some(&c), &GO).unwrap().frames(), 24_000);
        assert_eq!(std::fs::read_dir(c.parent().unwrap()).unwrap().count(), 1);
    }
}
