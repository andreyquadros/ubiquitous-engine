//! The things about MP4 files that Media Foundation does not do for us. No system call, so it is tested on
//! every system (`tests/windows_pure.rs`).
//!
//! - `index_fragments`: a recording is written in fragments, so that whatever happens to the computer the file stays
//!   readable up to the last second. Many players, and some decoders, seek badly or show no duration in such a file.
//!   At the end an ordinary index is appended and the fragment headers are disabled in place; the pictures are not
//!   copied, so it takes the same instant for a minute and for three hours. (OBS calls this "hybrid MP4".)
//! - `finish_export`: writes down that the colours are BT.709, which neither Microsoft's encoder nor its container do, and
//!   puts the index in front, so that the video plays while it downloads.
//! - `scan`: the edit list. A file with B-frames starts a few frames late and says so in that list; a reader that
//!   ignores it shows the pictures late against the sound.

use std::fs::{File, OpenOptions};
use std::io::{Error, ErrorKind, Read, Result, Seek, SeekFrom, Write};
use std::path::Path;

/// More than any real index: a day of 60 frames a second needs about 80 MB.
const MAX_BOX: u64 = 256 << 20;

fn bad(what: &str) -> Error {
    Error::new(ErrorKind::InvalidData, format!("mp4: {what}"))
}

/// Big-endian reads that never go out of bounds.
#[derive(Clone, Copy)]
struct Bytes<'a>(&'a [u8]);
impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n).ok_or_else(|| bad("curto demais"))?;
        self.0 = b;
        Ok(a)
    }
    fn u32(&mut self) -> Result<u32> {
        self.take(4).map(|b| b.iter().fold(0, |v, &b| v << 8 | b as u32))
    }
    fn u64(&mut self) -> Result<u64> {
        Ok((self.u32()? as u64) << 32 | self.u32()? as u64)
    }
    /// 32 or 64 bits depending on the version of the box.
    fn sized(&mut self, wide: bool) -> Result<u64> {
        if wide {
            self.u64()
        } else {
            self.u32().map(u64::from)
        }
    }
    /// Version and flags of a "full" box.
    fn head(&mut self) -> Result<(u8, u32)> {
        let v = self.u32()?;
        Ok(((v >> 24) as u8, v & 0xFF_FFFF))
    }
}

type Kind = [u8; 4];
/// Children of a container: kind and content.
fn children(mut b: &[u8]) -> Result<Vec<(Kind, &[u8])>> {
    let mut v = vec![];
    while b.len() >= 8 {
        let mut r = Bytes(b);
        let mut size = r.u32()? as u64;
        let kind: Kind = r.take(4)?.try_into().map_err(|_| bad("tipo"))?;
        let mut head = 8;
        match size {
            0 => size = b.len() as u64,
            1 => {
                size = r.u64()?;
                head = 16;
            }
            _ => {}
        }
        if size < head || size > b.len() as u64 {
            return Err(bad("tamanho de caixa inválido"));
        }
        let (this, rest) = b.split_at(size as usize);
        v.push((kind, &this[head as usize..]));
        b = rest;
    }
    Ok(v)
}
fn child<'a>(b: &'a [u8], path: &[&Kind]) -> Option<&'a [u8]> {
    let mut b = b;
    for want in path {
        b = children(b).ok()?.into_iter().find(|c| c.0 == **want)?.1;
    }
    Some(b)
}

/// A box of the file itself.
#[derive(Debug, Clone, Copy)]
struct Top {
    kind: Kind,
    at: u64,
    head: u64,
    size: u64,
}
/// The complete top-level boxes, and where the last of them ends. A recording that was cut short ends in half a box.
fn top_level(f: &mut File) -> Result<(Vec<Top>, u64)> {
    let len = f.metadata()?.len();
    let (mut v, mut at) = (vec![], 0u64);
    while at + 8 <= len {
        f.seek(SeekFrom::Start(at))?;
        let mut h = [0u8; 16];
        let n = (len - at).min(16) as usize;
        f.read_exact(&mut h[..n])?;
        let mut r = Bytes(&h[..n]);
        let mut size = r.u32()? as u64;
        let kind: Kind = r.take(4)?.try_into().map_err(|_| bad("tipo"))?;
        let mut head = 8;
        if size == 1 {
            let Ok(s) = r.u64() else { break };
            (size, head) = (s, 16);
        }
        // Also size 0 ("until the end"): nobody can append after such a box.
        if size < head || size > len - at || !kind.iter().all(|c| (0x20..0x7F).contains(c)) {
            break;
        }
        v.push(Top { kind, at, head, size });
        at += size;
    }
    Ok((v, at))
}
fn read_box(f: &mut File, t: &Top) -> Result<Vec<u8>> {
    let n = t.size - t.head;
    if n > MAX_BOX {
        return Err(bad("índice grande demais"));
    }
    f.seek(SeekFrom::Start(t.at + t.head))?;
    let mut b = vec![0; n as usize];
    f.read_exact(&mut b)?;
    Ok(b)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Sample {
    at: u64,
    size: u32,
    dur: u32,
    /// Composition offset: shown this much after it is decoded.
    cto: i32,
    key: bool,
}
#[derive(Debug, Clone, Default)]
struct Track {
    id: u32,
    timescale: u32,
    /// Defaults of its fragments: description, duration, size, flags.
    trex: [u32; 4],
    samples: Vec<Sample>,
    /// Samples that are contiguous in the file: how many, and their description.
    chunks: Vec<(u32, u32)>,
    /// Sum of the durations.
    end: u64,
    /// The first sample is not at time zero.
    late: bool,
}

fn tracks(moov: &[u8]) -> Result<Vec<Track>> {
    let mut v = vec![];
    for (k, trak) in children(moov)? {
        if &k != b"trak" {
            continue;
        }
        let mut tk = Bytes(child(trak, &[b"tkhd"]).ok_or_else(|| bad("tkhd"))?);
        let (ver, _) = tk.head()?;
        tk.take(if ver == 1 { 16 } else { 8 })?;
        let id = tk.u32()?;
        let mut md = Bytes(child(trak, &[b"mdia", b"mdhd"]).ok_or_else(|| bad("mdhd"))?);
        let (ver, _) = md.head()?;
        md.take(if ver == 1 { 16 } else { 8 })?;
        let timescale = md.u32()?;
        if timescale == 0 {
            return Err(bad("escala de tempo zero"));
        }
        v.push(Track {
            id,
            timescale,
            ..Default::default()
        });
    }
    if let Some(mvex) = child(moov, &[b"mvex"]) {
        for (_, trex) in children(mvex)?.into_iter().filter(|c| &c.0 == b"trex") {
            let mut r = Bytes(trex);
            r.head()?;
            let id = r.u32()?;
            let d = [r.u32()?, r.u32()?, r.u32()?, r.u32()?];
            if let Some(t) = v.iter_mut().find(|t| t.id == id) {
                t.trex = d;
            }
        }
    }
    Ok(v)
}

/// Adds the samples of one fragment. `data_end`: where the complete data of the file ends.
fn fragment(moof: &[u8], moof_at: u64, data_end: u64, all: &mut [Track]) -> Result<()> {
    const NOT_KEY: u32 = 0x1_0000;
    // Without an explicit base, the data of a track follows that of the previous one.
    let mut follows = moof_at;
    for (_, traf) in children(moof)?.into_iter().filter(|c| &c.0 == b"traf") {
        let boxes = children(traf)?;
        let find = |k: &Kind| boxes.iter().find(|c| &c.0 == k).map(|c| Bytes(c.1));
        let mut h = find(b"tfhd").ok_or_else(|| bad("tfhd"))?;
        let (_, flags) = h.head()?;
        let id = h.u32()?;
        let Some(t) = all.iter_mut().find(|t| t.id == id) else {
            continue;
        };
        let base = match flags {
            f if f & 1 != 0 => h.u64()?,
            f if f & 0x2_0000 != 0 => moof_at,
            _ => follows,
        };
        let mut opt = |bit: u32, default: u32| if flags & bit != 0 { h.u32() } else { Ok(default) };
        let desc = opt(2, t.trex[0])?;
        let dur = opt(8, t.trex[1])?;
        let size = opt(0x10, t.trex[2])?;
        let sflags = opt(0x20, t.trex[3])?;

        if let Some(mut r) = find(b"tfdt") {
            let (ver, _) = r.head()?;
            let start = r.sized(ver == 1)?;
            // The fragment says when it starts. A hole, or an overlap, belongs to the last sample before it.
            if t.samples.is_empty() {
                t.late |= start > 0;
            } else if let Some(last) = t.samples.last_mut() {
                let d = last.dur as i128 + start as i128 - t.end as i128;
                let d = d.clamp(0, u32::MAX as i128) as u32;
                t.end = t.end - last.dur as u64 + d as u64;
                last.dur = d;
            }
        }
        let mut at = base;
        for (_, trun) in boxes.iter().filter(|c| &c.0 == b"trun") {
            let mut r = Bytes(trun);
            let (_, f) = r.head()?;
            let n = r.u32()?;
            if f & 1 != 0 {
                at = base
                    .checked_add_signed(r.u32()? as i32 as i64)
                    .ok_or_else(|| bad("posição"))?;
            }
            let first = if f & 4 != 0 { Some(r.u32()?) } else { None };
            let mut in_chunk = 0;
            for i in 0..n {
                let mut opt = |bit: u32, d: u32| if f & bit != 0 { r.u32() } else { Ok(d) };
                let dur = opt(0x100, dur)?;
                let size = opt(0x200, size)?;
                let own = opt(0x400, if i == 0 { first.unwrap_or(sflags) } else { sflags })?;
                let cto = opt(0x800, 0)? as i32;
                let next = at.checked_add(size as u64).filter(|&e| e <= data_end);
                let Some(next) = next else {
                    return Err(bad("fragmento incompleto"));
                };
                t.samples.push(Sample {
                    at,
                    size,
                    dur,
                    cto,
                    key: own & NOT_KEY == 0,
                });
                t.end += dur as u64;
                in_chunk += 1;
                at = next;
                // `n` comes from the file; without per-sample fields nothing else would stop this loop.
                if t.samples.len() > 50_000_000 {
                    return Err(bad("amostras demais"));
                }
            }
            if in_chunk > 0 {
                t.chunks.push((in_chunk, desc.max(1)));
            }
        }
        follows = at;
    }
    Ok(())
}

/// Reads every complete fragment. Returns the tracks and where the usable part of the file ends.
fn read_fragments(f: &mut File, moov: &[u8], tops: &[Top], end: u64) -> Result<(Vec<Track>, u64)> {
    let mut all = tracks(moov)?;
    let mut good_end = end;
    for t in tops.iter().filter(|t| &t.kind == b"moof") {
        let b = read_box(f, t)?;
        let before: Vec<_> = all
            .iter()
            .map(|t| {
                (
                    t.samples.len(),
                    t.chunks.len(),
                    t.end,
                    t.samples.last().map(|s| s.dur),
                )
            })
            .collect();
        if let Err(e) = fragment(&b, t.at, end, &mut all) {
            // The last fragment of an interrupted recording may promise data that never reached the disk.
            let last = tops
                .iter()
                .rfind(|t| &t.kind == b"moof")
                .is_some_and(|l| l.at == t.at);
            if !last {
                return Err(e);
            }
            for (t, (s, c, e, dur)) in all.iter_mut().zip(before) {
                t.samples.truncate(s);
                t.chunks.truncate(c);
                t.end = e;
                if let (Some(l), Some(d)) = (t.samples.last_mut(), dur) {
                    l.dur = d;
                }
            }
            good_end = t.at;
        }
    }
    Ok((all, good_end))
}

// ------------------------------------------------------------------------------------------- writing

fn put(kind: &Kind, parts: &[&[u8]]) -> Vec<u8> {
    let n = 8 + parts.iter().map(|p| p.len()).sum::<usize>();
    let mut v = Vec::with_capacity(n);
    // Boxes made here are far below 4 GB: `MAX_BOX` limits what they are made from.
    v.extend_from_slice(&(n as u32).to_be_bytes());
    v.extend_from_slice(kind);
    parts.iter().for_each(|p| v.extend_from_slice(p));
    v
}
fn table(kind: &Kind, version: u32, entries: u32, rows: &[u8]) -> Vec<u8> {
    put(
        kind,
        &[&(version << 24).to_be_bytes(), &entries.to_be_bytes(), rows],
    )
}
/// Sets the duration in `mvhd`, `mdhd` or `tkhd`; `mid` is the number of bytes between the dates and the duration.
/// Uses 64 bits when 32 are not enough: at ten million ticks a second they last seven minutes.
fn with_duration(b: &[u8], mid: usize, dur: u64) -> Result<Vec<u8>> {
    let mut r = Bytes(b);
    let (ver, flags) = r.head()?;
    let (created, changed) = (r.sized(ver == 1)?, r.sized(ver == 1)?);
    let middle = r.take(mid)?;
    r.sized(ver == 1)?;
    let wide = ver == 1 || dur > u32::MAX as u64;
    let mut v = ((wide as u32) << 24 | flags).to_be_bytes().to_vec();
    let num = |n: u64, v: &mut Vec<u8>| {
        if wide {
            v.extend_from_slice(&n.to_be_bytes())
        } else {
            v.extend_from_slice(&(n as u32).to_be_bytes())
        }
    };
    num(created, &mut v);
    num(changed, &mut v);
    v.extend_from_slice(middle);
    num(dur, &mut v);
    v.extend_from_slice(r.0);
    Ok(v)
}
/// Runs of equal values, the way most tables are stored.
fn runs<T: PartialEq + Copy>(it: impl Iterator<Item = T>) -> Vec<(u32, T)> {
    let mut v: Vec<(u32, T)> = vec![];
    for x in it {
        match v.last_mut() {
            Some((n, y)) if *y == x => *n += 1,
            _ => v.push((1, x)),
        }
    }
    v
}
/// Bytes of a picture's description before the boxes inside it.
const VISUAL: usize = 78;
/// The descriptions of a track, with BT.709 and limited range where they say nothing about colour: without it a player
/// guesses from the size of the picture, and a small video gets the colours of old television.
fn with_colour(stsd: &[u8]) -> Result<Vec<u8>> {
    let (head, entries) = stsd.split_at_checked(8).ok_or_else(|| bad("stsd"))?;
    let mut out = head.to_vec();
    for (kind, b) in children(entries)? {
        let video = matches!(&kind, b"avc1" | b"avc3" | b"hvc1" | b"hev1");
        let silent = video && b.len() >= VISUAL && child(&b[VISUAL..], &[b"colr"]).is_none();
        let colr = put(b"colr", &[b"nclx", &[0, 1, 0, 1, 0, 1, 0]]);
        out.extend(put(&kind, &[b, if silent { &colr } else { &[] }]));
    }
    Ok(out)
}
fn sample_table(stsd: &[u8], t: &Track) -> Vec<u8> {
    let be = |it: &mut dyn Iterator<Item = u32>| it.flat_map(u32::to_be_bytes).collect::<Vec<u8>>();
    let count = |n: usize| n as u32; // limited to 50 million while reading
    let mut out = put(b"stsd", &[stsd]);

    let r = runs(t.samples.iter().map(|s| s.dur));
    out.extend(table(
        b"stts",
        0,
        count(r.len()),
        &be(&mut r.iter().flat_map(|&(n, d)| [n, d])),
    ));
    if t.samples.iter().any(|s| s.cto != 0) {
        let r = runs(t.samples.iter().map(|s| s.cto));
        let rows = be(&mut r.iter().flat_map(|&(n, d)| [n, d as u32]));
        // Version 1 is the one with a sign.
        let v = t.samples.iter().any(|s| s.cto < 0) as u32;
        out.extend(table(b"ctts", v, count(r.len()), &rows));
    }
    if t.samples.iter().any(|s| !s.key) {
        let keys: Vec<u32> = (1..)
            .zip(&t.samples)
            .filter(|(_, s)| s.key)
            .map(|(i, _)| i)
            .collect();
        out.extend(table(
            b"stss",
            0,
            count(keys.len()),
            &be(&mut keys.iter().copied()),
        ));
    }
    // First chunk, samples per chunk, description.
    let mut first = 1;
    let mut rows = vec![];
    let r = runs(t.chunks.iter().copied());
    for &(n, (samples, desc)) in &r {
        rows.extend([first, samples, desc]);
        first += n;
    }
    out.extend(table(b"stsc", 0, count(r.len()), &be(&mut rows.into_iter())));

    let n = count(t.samples.len());
    let sizes = be(&mut [0, n].into_iter().chain(t.samples.iter().map(|s| s.size)));
    out.extend(put(b"stsz", &[&[0; 4], &sizes]));

    let mut i = 0;
    let offsets: Vec<u64> = t
        .chunks
        .iter()
        .map(|c| {
            let at = t.samples[i].at;
            i += c.0 as usize;
            at
        })
        .collect();
    let n = count(offsets.len());
    if offsets.iter().any(|&o| o > u32::MAX as u64) {
        let rows: Vec<u8> = offsets.iter().flat_map(|o| o.to_be_bytes()).collect();
        out.extend(table(b"co64", 0, n, &rows));
    } else {
        out.extend(table(b"stco", 0, n, &be(&mut offsets.iter().map(|&o| o as u32))));
    }
    out
}

fn scaled(v: u64, from: u32, to: u32) -> u64 {
    (v as u128 * to as u128 / from.max(1) as u128) as u64
}

/// An ordinary index from the one of a fragmented file and its samples.
fn full_index(moov: &[u8], all: &[Track]) -> Result<Vec<u8>> {
    let mut mv = Bytes(child(moov, &[b"mvhd"]).ok_or_else(|| bad("mvhd"))?);
    let (ver, _) = mv.head()?;
    mv.take(if ver == 1 { 16 } else { 8 })?;
    let scale = mv.u32()?;
    let length = |t: &Track| scaled(t.end, t.timescale, scale);
    let mut out = vec![];
    for (kind, b) in children(moov)? {
        match &kind {
            b"mvex" => {}
            b"mvhd" => {
                let d = all.iter().map(length).max().unwrap_or(0);
                out.extend(put(&kind, &[&with_duration(b, 4, d)?]));
            }
            b"trak" => {
                let mut tk = Bytes(child(b, &[b"tkhd"]).ok_or_else(|| bad("tkhd"))?);
                let (ver, _) = tk.head()?;
                tk.take(if ver == 1 { 16 } else { 8 })?;
                let id = tk.u32()?;
                let t = all.iter().find(|t| t.id == id).ok_or_else(|| bad("faixa"))?;
                // A track without samples (audio that never came) only confuses readers.
                if !t.samples.is_empty() {
                    out.extend(put(&kind, &[&full_track(b, t, length(t))?]));
                }
            }
            _ => out.extend(put(&kind, &[b])),
        }
    }
    Ok(put(b"moov", &[&out]))
}
fn full_track(trak: &[u8], t: &Track, movie_len: u64) -> Result<Vec<u8>> {
    let mut out = vec![];
    for (kind, b) in children(trak)? {
        match &kind {
            b"tkhd" => out.extend(put(&kind, &[&with_duration(b, 8, movie_len)?])),
            b"edts" => {
                // The length of an edit is written when the file starts, before it is known.
                let mut e = b.to_vec();
                if let Some(elst) = child(b, &[b"elst"]) {
                    let mut r = Bytes(elst);
                    let (ver, _) = r.head()?;
                    let one = r.u32()? == 1;
                    // 8 of the box, 4 of version and flags, 4 of the count.
                    if one && r.sized(ver == 1)? == 0 {
                        let at = b.len() - elst.len() + 8;
                        if ver == 1 {
                            e[at..at + 8].copy_from_slice(&movie_len.to_be_bytes());
                        } else {
                            let d = u32::try_from(movie_len).unwrap_or(u32::MAX);
                            e[at..at + 4].copy_from_slice(&d.to_be_bytes());
                        }
                    }
                }
                out.extend(put(&kind, &[&e]));
            }
            b"mdia" => {
                let mut m = vec![];
                for (kind, b) in children(b)? {
                    match &kind {
                        b"mdhd" => m.extend(put(&kind, &[&with_duration(b, 4, t.end)?])),
                        b"minf" => {
                            let mut i = vec![];
                            for (kind, b) in children(b)? {
                                if &kind == b"stbl" {
                                    let stsd = child(b, &[b"stsd"]).ok_or_else(|| bad("stsd"))?;
                                    i.extend(put(&kind, &[&sample_table(&with_colour(stsd)?, t)]));
                                } else {
                                    i.extend(put(&kind, &[b]));
                                }
                            }
                            m.extend(put(&kind, &[&i]));
                        }
                        _ => m.extend(put(&kind, &[b])),
                    }
                }
                out.extend(put(&kind, &[&m]));
            }
            _ => out.extend(put(&kind, &[b])),
        }
    }
    Ok(out)
}

/// Turns a fragmented MP4 into an ordinary one in place, also when it was cut short by a crash. `false`: nothing was
/// changed, because it is not fragmented, has nothing in it or starts late. At every instant of the operation the file on disk is readable.
pub fn index_fragments(path: &Path) -> Result<bool> {
    let mut f = OpenOptions::new().read(true).write(true).open(path)?;
    let (tops, end) = top_level(&mut f)?;
    let Some(old) = tops.iter().find(|t| &t.kind == b"moov").copied() else {
        return Ok(false);
    };
    let moov = read_box(&mut f, &old)?;
    if child(&moov, &[b"mvex"]).is_none() {
        return Ok(false);
    }
    let (all, end) = read_fragments(&mut f, &moov, &tops, end)?;
    if all.iter().all(|t| t.samples.is_empty()) {
        return Ok(false);
    }
    // An ordinary index cannot say that without an edit list, which not every reader follows. Our own recordings
    // start at zero.
    if all.iter().any(|t| t.late) {
        return Ok(false);
    }
    let index = full_index(&moov, &all)?;
    // Half a fragment at the end would swallow the index. What was appended is complete before anything else changes.
    f.set_len(end)?;
    f.seek(SeekFrom::Start(end))?;
    f.write_all(&index)?;
    f.sync_all()?;
    // From here on the new index is the one that counts...
    f.seek(SeekFrom::Start(old.at + 4))?;
    f.write_all(b"free")?;
    f.sync_all()?;
    // ...and the fragment headers would only make a reader take the file for a fragmented one.
    for t in tops.iter().filter(|t| t.at < end) {
        if matches!(&t.kind, b"moof" | b"mfra" | b"sidx" | b"styp") {
            f.seek(SeekFrom::Start(t.at + 4))?;
            f.write_all(b"free")?;
        }
    }
    f.sync_all()?;
    Ok(true)
}

/// The index of an ordinary file with its colours written down and the media `by` bytes further on. The length does
/// not depend on `by`.
fn moved_index(moov: &[u8], by: u64, wide: bool) -> Result<Vec<u8>> {
    fn walk(b: &[u8], by: u64, wide: bool, out: &mut Vec<u8>) -> Result<()> {
        for (kind, b) in children(b)? {
            match &kind {
                b"trak" | b"mdia" | b"minf" | b"stbl" => {
                    let mut inner = vec![];
                    walk(b, by, wide, &mut inner)?;
                    out.extend(put(&kind, &[&inner]));
                }
                b"stsd" => out.extend(put(&kind, &[&with_colour(b)?])),
                b"stco" | b"co64" => {
                    let long = &kind == b"co64";
                    let mut r = Bytes(b);
                    r.head()?;
                    let n = r.u32()?;
                    let mut rows = Vec::with_capacity(r.0.len() * 2);
                    for _ in 0..n {
                        let at = r.sized(long)? + by;
                        if long || wide {
                            rows.extend(at.to_be_bytes());
                        } else {
                            rows.extend(u32::try_from(at).map_err(|_| bad("posição"))?.to_be_bytes());
                        }
                    }
                    out.extend(table(if long || wide { b"co64" } else { b"stco" }, 0, n, &rows));
                }
                _ => out.extend(put(&kind, &[b])),
            }
        }
        Ok(())
    }
    let mut out = vec![];
    walk(moov, by, wide, &mut out)?;
    Ok(put(b"moov", &[&out]))
}
/// Completes a file that has its index at the end, in place. `false`: nothing was changed, because it is not laid out
/// like that, and it is as readable as before. After an error it is not.
pub fn finish_export(path: &Path) -> Result<bool> {
    let mut f = OpenOptions::new().read(true).write(true).open(path)?;
    let plan = |f: &mut File| -> Result<Option<(Vec<u8>, u64, u64)>> {
        let (tops, _) = top_level(f)?;
        let real: Vec<_> = tops
            .iter()
            .filter(|t| !matches!(&t.kind, b"free" | b"skip"))
            .collect();
        let (Some(first), Some(last)) = (real.first(), real.last()) else {
            return Ok(None);
        };
        if &first.kind != b"ftyp" || first.at != 0 || &last.kind != b"moov" {
            return Ok(None);
        }
        if real.iter().any(|t| &t.kind == b"moof") {
            return Ok(None);
        }
        let moov = read_box(f, last)?;
        // Generous: what matters is that no position outgrows 32 bits.
        let wide = last.at + 2 * last.size + 4096 > u32::MAX as u64;
        let by = moved_index(&moov, 0, wide)?.len() as u64;
        Ok(Some((moved_index(&moov, by, wide)?, first.size, last.at)))
    };
    let Ok(Some((index, start, end))) = plan(&mut f) else {
        return Ok(false);
    };
    let by = index.len() as u64;
    // Fails here, before anything is touched, when the disk is full.
    f.set_len((end + by).max(f.metadata()?.len()))?;
    // From the back, so that nothing is written over before it is read.
    let mut block = vec![0; (8 << 20).min(end - start) as usize];
    let mut at = end;
    while at > start {
        let n = (at - start).min(block.len() as u64);
        at -= n;
        let b = &mut block[..n as usize];
        f.seek(SeekFrom::Start(at))?;
        f.read_exact(b)?;
        f.seek(SeekFrom::Start(at + by))?;
        f.write_all(b)?;
    }
    f.seek(SeekFrom::Start(start))?;
    f.write_all(&index)?;
    f.set_len(end + by)?;
    f.sync_all()?;
    Ok(true)
}

/// What `scan` finds. Times in microseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Scan {
    /// Time of the first picture for a reader that ignores the edit list, and for one that applies it.
    pub first_raw: i64,
    pub first_edited: i64,
    /// Length of the fragments, when the file has them.
    pub fragments: Option<i64>,
    /// Matrix of the colours, as numbered in H.273, and whether the range is full. As the file declares them.
    pub colour: Option<(u16, bool)>,
}
impl Scan {
    /// How much to subtract from the times of a reader whose first picture came at `seen`.
    pub fn shift(&self, seen: i64) -> i64 {
        // Nothing was cut off at the start: whatever the reader thinks, the first picture is this one.
        if self.fragments.is_none() && self.first_edited >= 0 && (seen - self.first_edited).abs() < 1_000_000
        {
            return seen - self.first_edited;
        }
        if (seen - self.first_raw).abs() < (seen - self.first_edited).abs() {
            self.first_raw - self.first_edited
        } else {
            0
        }
    }
}
/// `None` when it is not an MP4 or has no video track.
pub fn scan(path: &Path) -> Option<Scan> {
    let mut f = File::open(path).ok()?;
    let (tops, end) = top_level(&mut f).ok()?;
    let moov = read_box(&mut f, tops.iter().find(|t| &t.kind == b"moov")?).ok()?;
    let mut mv = Bytes(child(&moov, &[b"mvhd"])?);
    let (ver, _) = mv.head().ok()?;
    mv.take(if ver == 1 { 16 } else { 8 }).ok()?;
    let movie_scale = mv.u32().ok()?.max(1) as i128;
    let us = |v: i64, scale: i128| (v as i128 * 1_000_000 / scale) as i64;

    let mut s = Scan::default();
    let (_, trak) = children(&moov).ok()?.into_iter().find(|(k, b)| {
        k == b"trak" && child(b, &[b"mdia", b"hdlr"]).is_some_and(|h| h.get(8..12) == Some(b"vide"))
    })?;
    let mut md = Bytes(child(trak, &[b"mdia", b"mdhd"])?);
    let (ver, _) = md.head().ok()?;
    md.take(if ver == 1 { 16 } else { 8 }).ok()?;
    let scale = md.u32().ok()?.max(1) as i128;
    // First row of `ctts`: composition time of the first sample.
    let first = child(trak, &[b"mdia", b"minf", b"stbl", b"ctts"]).and_then(|b| {
        let mut r = Bytes(b);
        r.head().ok()?;
        (r.u32().ok()? > 0).then_some(())?;
        r.u32().ok()?;
        r.u32().ok()
    });
    s.first_raw = us(first.unwrap_or(0) as i32 as i64, scale);
    s.first_edited = s.first_raw;
    s.colour = child(trak, &[b"mdia", b"minf", b"stbl", b"stsd"]).and_then(|b| {
        let (_, entry) = children(b.get(8..)?).ok()?.into_iter().next()?;
        let mut r = Bytes(child(entry.get(VISUAL..)?, &[b"colr"])?);
        let kind = r.take(4).ok()?;
        r.u32().ok()?;
        let matrix = r.take(2).ok()?;
        let full = kind == b"nclx" && r.0.first().is_some_and(|b| b & 0x80 != 0);
        matches!(kind, b"nclx" | b"nclc").then(|| (u16::from_be_bytes([matrix[0], matrix[1]]), full))
    });
    if let Some(e) = child(trak, &[b"edts", b"elst"]) {
        let mut r = Bytes(e);
        let (ver, _) = r.head().ok()?;
        let mut delay = 0;
        for _ in 0..r.u32().ok()?.min(8) {
            let len = r.sized(ver == 1).ok()? as i64;
            let at = r.sized(ver == 1).ok()?;
            let at = if ver == 1 {
                at as i64
            } else {
                at as u32 as i32 as i64
            };
            r.u32().ok()?;
            if at < 0 {
                delay += us(len, movie_scale); // an empty edit: nothing is shown for a while
            } else {
                s.first_edited = s.first_raw - us(at, scale) + delay;
                break;
            }
        }
    }
    if child(&moov, &[b"mvex"]).is_some() {
        if let Ok((all, _)) = read_fragments(&mut f, &moov, &tops, end) {
            s.fragments = all
                .iter()
                .map(|t| scaled(t.end, t.timescale, 1_000_000) as i64)
                .max();
        }
    }
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn ffmpeg(args: &[&str], out: &Path) -> bool {
        let mut c = Command::new("ffmpeg");
        c.args(["-y", "-loglevel", "error"]).args(args).arg(out);
        match c.status() {
            Ok(s) => {
                assert!(s.success(), "ffmpeg {args:?}");
                true
            }
            Err(_) => {
                eprintln!("skipped: no ffmpeg");
                false
            }
        }
    }
    /// Time and checksum of every decoded picture and sound block.
    fn frames(p: &Path) -> Vec<String> {
        let o = Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(p)
            .args(["-map", "0", "-fps_mode", "passthrough", "-f", "framemd5", "-"])
            .output()
            .unwrap();
        assert!(o.stderr.is_empty(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8(o.stdout)
            .unwrap()
            .lines()
            .filter(|l| !l.starts_with('#'))
            // stream, dts, pts, duration, size, hash: the duration of the last picture is a guess of ffmpeg's.
            .map(|l| {
                let c: Vec<&str> = l.split(',').map(str::trim).collect();
                [c[0], c[2], c[5]].join(" ")
            })
            .collect()
    }
    fn kinds(p: &Path) -> Vec<String> {
        let (v, _) = top_level(&mut File::open(p).unwrap()).unwrap();
        v.iter()
            .map(|t| String::from_utf8_lossy(&t.kind).into_owned())
            .collect()
    }
    /// Variable frame rate on purpose: every fifth picture is missing.
    const VIDEO: &[&str] = &[
        "-f",
        "lavfi",
        "-i",
        "testsrc2=s=192x108:r=30:d=4,select='mod(n,5)'",
        "-f",
        "lavfi",
        "-i",
        "sine=d=4:r=48000",
        "-fps_mode",
        "passthrough",
        "-c:v",
        "libx264",
        "-preset",
        "veryfast",
        "-g",
        "20",
        "-c:a",
        "aac",
    ];

    #[test]
    fn fragments_become_an_ordinary_file() {
        let dir = tempfile::tempdir().unwrap();
        for (i, (flags, bf)) in [
            ("frag_keyframe+empty_moov+default_base_moof", "0"),
            ("frag_keyframe+empty_moov", "0"),
            ("frag_keyframe+empty_moov+omit_tfhd_offset", "2"),
        ]
        .into_iter()
        .enumerate()
        {
            let p = dir.path().join(format!("{i}.mp4"));
            let mut args = VIDEO.to_vec();
            args.extend(["-bf", bf, "-movflags", flags]);
            if !ffmpeg(&args, &p) {
                return;
            }
            let want = frames(&p);
            assert!(want.len() > 90, "{}", want.len());
            let long = scan(&p).unwrap().fragments.unwrap();
            assert!((3_900_000..4_300_000).contains(&long), "{long}");
            assert!(index_fragments(&p).unwrap(), "{flags}");
            assert!(frames(&p) == want, "{flags}");
            let k = kinds(&p);
            assert_eq!(k.iter().filter(|k| *k == "moov").count(), 1, "{k:?}");
            assert!(!k.iter().any(|k| k == "moof" || k == "mfra"), "{k:?}");
            assert_eq!(scan(&p).unwrap().fragments, None);
            assert_eq!(scan(&p).unwrap().colour, Some((1, false)));
            // Once is enough.
            assert!(!index_fragments(&p).unwrap());

            // Seeking uses the new index: ffprobe lists only what the key frame table says.
            let o = Command::new("ffprobe")
                .args([
                    "-v",
                    "error",
                    "-select_streams",
                    "v",
                    "-show_entries",
                    "format=duration:stream=nb_frames",
                ])
                .args(["-of", "csv=p=0"])
                .arg(&p)
                .output()
                .unwrap();
            let s = String::from_utf8_lossy(&o.stdout).into_owned();
            assert!(s.contains("96"), "{s}");
        }
    }

    #[test]
    fn an_export_starts_at_once_and_says_its_colours() {
        let dir = tempfile::tempdir().unwrap();
        for (i, codec) in ["libx264", "libx265"].into_iter().enumerate() {
            let p = dir.path().join(format!("{i}.mp4"));
            let mut args = VIDEO.to_vec();
            args.extend(["-c:v", codec, "-bf", "2"]);
            if !ffmpeg(&args, &p) {
                return;
            }
            let (want, before) = (frames(&p), scan(&p).unwrap());
            assert_eq!(kinds(&p).last().unwrap(), "moov");
            assert_eq!(before.colour, None);
            assert!(finish_export(&p).unwrap());
            assert!(frames(&p) == want);
            let k = kinds(&p);
            assert_eq!(k[..2], ["ftyp", "moov"], "{k:?}");
            let after = scan(&p).unwrap();
            assert_eq!(after.colour, Some((1, false)));
            assert_eq!(after.first_raw, before.first_raw);
            // Once is enough.
            let bytes = std::fs::read(&p).unwrap();
            assert!(!finish_export(&p).unwrap());
            assert!(std::fs::read(&p).unwrap() == bytes);
        }
    }

    #[test]
    fn positions_grow_past_32_bits() {
        let stco = table(b"stco", 0, 2, &[0, 0, 0, 5, 0xFF, 0xFF, 0xFF, 0]);
        let moov = put(
            b"trak",
            &[&put(b"mdia", &[&put(b"minf", &[&put(b"stbl", &[&stco])])])],
        );
        assert!(moved_index(&moov, 0x100, false).is_err());
        let m = moved_index(&moov, 0x100, true).unwrap();
        assert_eq!(m.len(), moved_index(&moov, 0, true).unwrap().len());
        let co = child(&m[8..], &[b"trak", b"mdia", b"minf", b"stbl", b"co64"]).unwrap();
        assert_eq!(co[8..], [0x105u64, 0x1_0000_0000].map(u64::to_be_bytes).concat());
    }

    #[test]
    fn a_recording_cut_short_keeps_what_it_has() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.mp4");
        let mut args = VIDEO.to_vec();
        args.extend([
            "-bf",
            "0",
            "-movflags",
            "frag_keyframe+empty_moov+default_base_moof",
        ]);
        if !ffmpeg(&args, &p) {
            return;
        }
        let whole = std::fs::read(&p).unwrap();
        // One whose first fragment starts late is left alone.
        let mut late = whole.clone();
        let at = late.windows(4).position(|w| w == b"tfdt").unwrap();
        let wide = late[at + 4] as usize;
        late[at + 11 + wide * 4] = 9;
        let q = dir.path().join("late.mp4");
        std::fs::write(&q, &late).unwrap();
        assert!(!index_fragments(&q).unwrap());
        assert!(std::fs::read(&q).unwrap() == late);

        let want = frames(&p);
        let video = |v: &[String]| {
            v.iter()
                .filter(|l| l.starts_with("0 "))
                .cloned()
                .collect::<Vec<_>>()
        };
        let mut kept = vec![];
        for cut in [whole.len() / 3, whole.len() / 2, whole.len() * 4 / 5] {
            let q = dir.path().join("cut.mp4");
            std::fs::write(&q, &whole[..cut]).unwrap();
            assert!(index_fragments(&q).unwrap());
            let got = video(&frames(&q));
            assert!(got[..] == video(&want)[..got.len()]);
            kept.push(got.len());
        }
        assert!(kept[0] > 0 && kept[0] < kept[1] && kept[1] < kept[2], "{kept:?}");
    }

    #[test]
    fn hostile_files_are_errors_and_never_panics() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.mp4");
        std::fs::write(&p, b"").unwrap();
        assert!(!index_fragments(&p).unwrap());
        let mut args = VIDEO.to_vec();
        args.extend(["-bf", "0", "-t", "1", "-movflags", "frag_keyframe+empty_moov"]);
        if !ffmpeg(&args, &p) {
            return;
        }
        let good = std::fs::read(&p).unwrap();
        // Every byte of the headers, corrupted in turn.
        let moof = good.windows(4).position(|w| w == b"moof").unwrap();
        let q = dir.path().join("b.mp4");
        for i in (0..moof + 400).filter(|i| i % 3 == 0) {
            let mut b = good.clone();
            b[i] ^= 0xFF;
            std::fs::write(&q, &b).unwrap();
            let _ = scan(&q);
            let _ = index_fragments(&q);
            let _ = finish_export(&q);
        }
    }

    #[test]
    fn the_edit_list_tells_the_real_start() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.mp4");
        let mut args = VIDEO.to_vec();
        args.extend(["-bf", "2"]);
        if !ffmpeg(&args, &p) {
            return;
        }
        let s = scan(&p).unwrap();
        assert_eq!(s.first_edited, 0);
        assert!(s.first_raw > s.first_edited, "{s:?}");
        assert_eq!(s.shift(s.first_raw), s.first_raw - s.first_edited);
        assert_eq!(s.shift(s.first_edited), 0);
        assert_eq!(scan(&dir.path().join("none.mp4")), None);
    }

    #[test]
    fn long_durations_get_64_bits() {
        let mdhd = [0u32, 1, 2, 10_000_000, 0, 0x55C4_0000]
            .map(u32::to_be_bytes)
            .concat();
        let b = with_duration(&mdhd, 4, 1 << 33).unwrap();
        let mut r = Bytes(&b);
        assert_eq!(r.head().unwrap().0, 1);
        assert_eq!((r.u64().unwrap(), r.u64().unwrap()), (1, 2));
        assert_eq!((r.u32().unwrap(), r.u64().unwrap()), (10_000_000, 1 << 33));
        assert_eq!(r.u32().unwrap(), 0x55C4_0000);
        assert_eq!(with_duration(&mdhd, 4, 7).unwrap().len(), mdhd.len());
        assert!(with_duration(&mdhd[..10], 4, 7).is_err());
    }
}
