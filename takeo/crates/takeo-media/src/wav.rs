//! WAV by hand instead of a crate, because the files that matter most are the broken ones: a recording cut short
//! by a crash has a header that lies about its size, and one of more than six hours does not fit the header.

use crate::*;
use std::fs::File;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};

/// Weight of each channel in the left and right outputs, in the usual WAV/FFmpeg channel order.
pub(crate) fn downmix(channels: usize) -> Vec<[f32; 2]> {
    const C: [f32; 2] = [0.707, 0.707];
    const L: [f32; 2] = [1.0, 0.0];
    const R: [f32; 2] = [0.0, 1.0];
    const SL: [f32; 2] = [0.707, 0.0];
    const SR: [f32; 2] = [0.0, 0.707];
    const NO: [f32; 2] = [0.0, 0.0];
    let mut m = match channels {
        1 => return vec![[1.0, 1.0]],
        2 => vec![L, R],
        3 => vec![L, R, C],
        4 => vec![L, R, SL, SR],
        5 => vec![L, R, C, SL, SR],
        6 => vec![L, R, C, NO, SL, SR],
        7 => vec![L, R, C, NO, C, SL, SR],
        8 => vec![L, R, C, NO, SL, SR, SL, SR],
        // An audio interface with many inputs: the first pair is the one people plug into.
        n => (0..n)
            .map(|i| match i {
                0 => L,
                1 => R,
                _ => NO,
            })
            .collect(),
    };
    let sum: f32 = m.iter().map(|c| c[0]).sum();
    if sum > 1.0 {
        m.iter_mut().flatten().for_each(|v| *v /= sum);
    }
    m
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Sample {
    U8,
    I16,
    I24,
    I32,
    F32,
    F64,
}
impl Sample {
    fn bytes(self) -> usize {
        match self {
            Sample::U8 => 1,
            Sample::I16 => 2,
            Sample::I24 => 3,
            Sample::I32 | Sample::F32 => 4,
            Sample::F64 => 8,
        }
    }
    fn read(self, b: &[u8]) -> f32 {
        let v = match (self, b) {
            (Sample::U8, [a]) => (*a as f32 - 128.0) / 128.0,
            (Sample::I16, [a, b]) => i16::from_le_bytes([*a, *b]) as f32 / 32768.0,
            (Sample::I24, [a, b, c]) => (i32::from_le_bytes([0, *a, *b, *c]) >> 8) as f32 / 8_388_608.0,
            (Sample::I32, [a, b, c, d]) => i32::from_le_bytes([*a, *b, *c, *d]) as f32 / 2_147_483_648.0,
            (Sample::F32, [a, b, c, d]) => f32::from_le_bytes([*a, *b, *c, *d]),
            (Sample::F64, b) => b.try_into().map(f64::from_le_bytes).unwrap_or(0.0) as f32,
            _ => 0.0,
        };
        if v.is_finite() {
            v
        } else {
            0.0
        }
    }
}

pub(crate) struct Wav {
    file: File,
    rate: u32,
    channels: usize,
    sample: Sample,
    data_start: u64,
    frames: u64,
    mix: Vec<[f32; 2]>,
    /// Identity of the file a cache was made from, see `Stamp`.
    pub stamp: Option<Stamp>,
    buf: Vec<u8>,
}

/// Size and modification time of the original, stored in a cached decode so that a replaced file is noticed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stamp {
    len: u64,
    modified: u64,
}
impl Stamp {
    pub fn of(path: &Path) -> Result<Self> {
        let m = std::fs::metadata(path)?;
        let modified = m
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_micros() as u64);
        Ok(Self {
            len: m.len(),
            modified,
        })
    }
}

impl Wav {
    pub fn open(path: &Path) -> Result<Self> {
        let bad = |why: &str| MediaError::Unsupported(format!("WAV: {why}"));
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        let mut h = [0u8; 12];
        file.read_exact(&mut h).map_err(|_| bad("arquivo curto demais"))?;
        if !matches!(&h[..4], b"RIFF" | b"RF64" | b"BW64") || &h[8..] != b"WAVE" {
            return Err(bad("assinatura ausente"));
        }
        let riff_end = 8 + u32le(&h[4..8]) as u64;
        let mut at = 12u64;
        let mut fmt = None;
        let mut big = None;
        let mut stamp = None;
        // Bounded: a file made of millions of empty chunks is not a sound.
        for _ in 0..4096 {
            file.seek(SeekFrom::Start(at))?;
            let mut c = [0u8; 8];
            if file.read_exact(&mut c).is_err() {
                break;
            }
            let size = u32le(&c[4..]) as u64;
            let body = at + 8;
            match &c[..4] {
                b"fmt " => {
                    let mut b = vec![0u8; size.min(64) as usize];
                    file.read_exact(&mut b).map_err(|_| bad("cabeçalho cortado"))?;
                    fmt = Some(parse_fmt(&b).ok_or_else(|| bad("codificação não suportada"))?);
                }
                b"ds64" => {
                    let mut b = [0u8; 16];
                    file.read_exact(&mut b).map_err(|_| bad("cabeçalho cortado"))?;
                    big = Some(u64le(&b[8..]));
                }
                b"tkso" => {
                    let mut b = [0u8; 16];
                    if file.read_exact(&mut b).is_ok() {
                        stamp = Some(Stamp {
                            len: u64le(&b[..8]),
                            modified: u64le(&b[8..]),
                        });
                    }
                }
                b"data" => {
                    let (rate, channels, sample) = fmt.ok_or_else(|| bad("sem formato"))?;
                    let there = len.saturating_sub(body);
                    let saturated = size >= u32::MAX as u64 - 4096;
                    let size = if saturated { big.unwrap_or(u64::MAX) } else { size };
                    // The header claims to be the end of the file and it is not: whoever wrote it died before
                    // updating it, and what follows is sound.
                    let end = body.saturating_add(size);
                    let unfinished = riff_end == end && there > size && !chunk_at(&mut file, end)?;
                    let bytes = if size == 0 || unfinished {
                        there
                    } else {
                        size.min(there)
                    };
                    return Ok(Self {
                        file,
                        rate,
                        channels,
                        sample,
                        data_start: body,
                        frames: bytes / (channels * sample.bytes()) as u64,
                        mix: downmix(channels),
                        stamp,
                        buf: vec![],
                    });
                }
                _ => {}
            }
            at = body + size + (size & 1);
        }
        Err(bad("sem dados"))
    }
    pub fn rate(&self) -> u32 {
        self.rate
    }
    pub fn frames(&self) -> u64 {
        self.frames
    }
    /// Stereo frames from `at`, at the file's own rate; silence outside the file.
    pub fn read(&mut self, at: i64, out: &mut [f32]) -> Result<()> {
        out.fill(0.0);
        let want = (out.len() / 2) as i64;
        let from = at.max(0);
        let to = at.saturating_add(want).min(self.frames as i64);
        if to <= from {
            return Ok(());
        }
        let step = self.channels * self.sample.bytes();
        self.buf.resize((to - from) as usize * step, 0);
        self.file
            .seek(SeekFrom::Start(self.data_start + from as u64 * step as u64))?;
        let mut have = 0;
        while have < self.buf.len() {
            match self.file.read(&mut self.buf[have..]) {
                Ok(0) => break,
                Ok(n) => have += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e.into()),
            }
        }
        let out = &mut out[(from - at) as usize * 2..];
        let frames = self.buf[..have].chunks_exact(step);
        if self.channels == 2 && self.sample == Sample::I16 {
            // Our own recordings, read all the time.
            for (o, f) in out.chunks_exact_mut(2).zip(frames) {
                o[0] = i16::from_le_bytes([f[0], f[1]]) as f32 / 32768.0;
                o[1] = i16::from_le_bytes([f[2], f[3]]) as f32 / 32768.0;
            }
            return Ok(());
        }
        for (o, f) in out.chunks_exact_mut(2).zip(frames) {
            for (s, m) in f.chunks_exact(self.sample.bytes()).zip(&self.mix) {
                let v = self.sample.read(s);
                o[0] += v * m[0];
                o[1] += v * m[1];
            }
        }
        Ok(())
    }
}
fn u32le(b: &[u8]) -> u32 {
    b.iter().take(4).rev().fold(0, |a, b| (a << 8) | *b as u32)
}
fn u64le(b: &[u8]) -> u64 {
    b.iter().take(8).rev().fold(0, |a, b| (a << 8) | *b as u64)
}
fn parse_fmt(b: &[u8]) -> Option<(u32, usize, Sample)> {
    let u16le = |i: usize| Some(u16::from_le_bytes([*b.get(i)?, *b.get(i + 1)?]));
    let mut tag = u16le(0)?;
    let channels = u16le(2)? as usize;
    let rate = u32le(b.get(4..8)?);
    let block = u16le(12)? as usize;
    if tag == 0xFFFE {
        tag = u16le(24)?;
    }
    if !(1..=64).contains(&channels) || !(1000..=768_000).contains(&rate) || !block.is_multiple_of(channels) {
        return None;
    }
    let sample = match (tag, block / channels) {
        (1, 1) => Sample::U8,
        (1, 2) => Sample::I16,
        (1, 3) => Sample::I24,
        (1, 4) => Sample::I32,
        (3, 4) => Sample::F32,
        (3, 8) => Sample::F64,
        _ => return None,
    };
    Some((rate, channels, sample))
}
fn chunk_at(file: &mut File, at: u64) -> Result<bool> {
    let mut id = [0u8; 4];
    file.seek(SeekFrom::Start(at + (at & 1)))?;
    Ok(file.read_exact(&mut id).is_ok()
        && matches!(
            &id,
            b"LIST" | b"id3 " | b"ID3 " | b"bext" | b"cue " | b"smpl" | b"fact" | b"JUNK" | b"PAD " | b"iXML"
        ))
}

/// 16-bit stereo at 48 kHz.
pub(crate) struct WavWriter {
    f: BufWriter<File>,
    bytes: u64,
    stamp: Option<Stamp>,
}
impl WavWriter {
    pub fn create(path: &Path, stamp: Option<Stamp>) -> Result<Self> {
        let mut w = Self {
            f: BufWriter::with_capacity(256 << 10, File::create(path)?),
            bytes: 0,
            stamp,
        };
        w.header()?;
        Ok(w)
    }
    fn header(&mut self) -> Result<()> {
        let extra = if self.stamp.is_some() { 24 } else { 0 };
        let data = u32::try_from(self.bytes).unwrap_or(u32::MAX - 100);
        let mut h = Vec::with_capacity(80);
        h.extend_from_slice(b"RIFF");
        h.extend_from_slice(&(data + 36 + extra).to_le_bytes());
        h.extend_from_slice(b"WAVEfmt ");
        h.extend_from_slice(&16u32.to_le_bytes());
        h.extend_from_slice(&[1, 0, 2, 0]);
        h.extend_from_slice(&audio::RATE.to_le_bytes());
        h.extend_from_slice(&(audio::RATE * 4).to_le_bytes());
        h.extend_from_slice(&[4, 0, 16, 0]);
        if let Some(s) = self.stamp {
            h.extend_from_slice(b"tkso");
            h.extend_from_slice(&16u32.to_le_bytes());
            h.extend_from_slice(&s.len.to_le_bytes());
            h.extend_from_slice(&s.modified.to_le_bytes());
        }
        h.extend_from_slice(b"data");
        h.extend_from_slice(&data.to_le_bytes());
        self.f.seek(SeekFrom::Start(0))?;
        self.f.write_all(&h)?;
        self.f.seek(SeekFrom::End(0))?;
        Ok(())
    }
    pub fn write(&mut self, pcm: &[f32]) -> Result<()> {
        for v in pcm {
            let v = (v.clamp(-1.0, 1.0) * 32767.0).round() as i16;
            self.f.write_all(&v.to_le_bytes())?;
        }
        self.bytes += pcm.len() as u64 * 2;
        Ok(())
    }
    pub fn finish(mut self) -> Result<()> {
        self.header()?;
        self.f.flush()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(tag: u16, ch: u16, rate: u32, bits: u16, riff: u32, data: u32) -> Vec<u8> {
        let mut h = b"RIFF".to_vec();
        h.extend(riff.to_le_bytes());
        h.extend(b"WAVEfmt ");
        h.extend(16u32.to_le_bytes());
        h.extend(tag.to_le_bytes());
        h.extend(ch.to_le_bytes());
        h.extend(rate.to_le_bytes());
        h.extend((rate * ch as u32 * bits as u32 / 8).to_le_bytes());
        h.extend((ch * bits / 8).to_le_bytes());
        h.extend(bits.to_le_bytes());
        h.extend(b"data");
        h.extend(data.to_le_bytes());
        h
    }
    fn open(bytes: &[u8]) -> Result<Wav> {
        let f = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(f.path(), bytes).unwrap();
        Wav::open(f.path())
    }
    fn body(frames: usize) -> Vec<u8> {
        (0..frames)
            .flat_map(|i| [(i as i16).to_le_bytes(), (-(i as i16)).to_le_bytes()].concat())
            .collect()
    }

    #[test]
    fn a_crashed_recording_is_read_to_its_end() {
        // What the header can say when the computer dies: nothing yet, or the size of some seconds before.
        for claimed in [0u32, 400, u32::MAX - 36] {
            let mut b = header(1, 2, 48_000, 16, claimed.wrapping_add(36), claimed);
            b.extend(body(1000));
            // Died in the middle of a frame.
            b.extend([1, 2, 3]);
            let mut w = open(&b).unwrap();
            assert_eq!(w.frames(), 1000, "claimed {claimed}");
            let mut o = [9.0; 6];
            w.read(998, &mut o).unwrap();
            assert_eq!(
                o,
                [
                    998.0 / 32768.0,
                    -998.0 / 32768.0,
                    999.0 / 32768.0,
                    -999.0 / 32768.0,
                    0.0,
                    0.0
                ]
            );
        }
    }
    #[test]
    fn metadata_after_the_sound_is_not_played() {
        let mut b = header(1, 2, 48_000, 16, 36 + 400, 400);
        b.extend(body(100));
        b.extend(b"LIST");
        b.extend(4u32.to_le_bytes());
        b.extend(b"INFO");
        assert_eq!(open(&b).unwrap().frames(), 100);
        // Same thing, declared properly.
        b[4..8].copy_from_slice(&(36u32 + 400 + 12).to_le_bytes());
        assert_eq!(open(&b).unwrap().frames(), 100);
    }
    #[test]
    fn every_sample_format_reads_the_same_value() {
        let cases: [(u16, u16, Vec<u8>); 6] = [
            (1, 8, vec![64]),
            (1, 16, (-16384i16).to_le_bytes().to_vec()),
            (1, 24, (-4_194_304i32).to_le_bytes()[..3].to_vec()),
            (1, 32, (-1_073_741_824i32).to_le_bytes().to_vec()),
            (3, 32, (-0.5f32).to_le_bytes().to_vec()),
            (3, 64, (-0.5f64).to_le_bytes().to_vec()),
        ];
        for (tag, bits, s) in cases {
            let mut b = header(tag, 1, 44_100, bits, 100, s.len() as u32);
            b.extend(&s);
            let mut w = open(&b).unwrap();
            assert_eq!((w.rate(), w.frames()), (44_100, 1));
            let mut o = [0.0; 6];
            w.read(-1, &mut o).unwrap();
            assert_eq!(o, [0.0, 0.0, -0.5, -0.5, 0.0, 0.0], "{tag}/{bits}");
        }
    }
    #[test]
    fn hostile_headers_are_errors() {
        assert!(open(b"").is_err());
        assert!(open(b"RIFF\0\0\0\0WAVE").is_err());
        assert!(open(&header(1, 0, 48_000, 16, 0, 0)).is_err());
        assert!(open(&header(1, 2, 0, 16, 0, 0)).is_err());
        assert!(open(&header(7, 2, 48_000, 8, 0, 0)).is_err());
        assert!(open(&header(1, 2, 48_000, 16, 0, 0)[..30]).is_err());
        assert_eq!(open(&header(1, 2, 48_000, 16, 0, 5000)).unwrap().frames(), 0);
    }
    #[test]
    fn surround_keeps_the_voice_and_never_clips() {
        let m = downmix(6);
        assert!(m[2][0] > 0.2 && m[2][0] == m[2][1]);
        assert!((m.iter().map(|c| c[0]).sum::<f32>() - 1.0).abs() < 1e-6);
    }
}
