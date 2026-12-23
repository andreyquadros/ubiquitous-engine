//! Fallback backend: runs the `ffmpeg` command-line tool if the machine has one. Nothing of ffmpeg is linked or
//! shipped, which is what keeps its licence out of the installer.

use crate::*;
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use parking_lot::Mutex;
use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::OnceLock;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use takeo_core::model::new_id;
use takeo_core::time::{secs, to_secs, MS, SEC};

// --------------------------------------------------------------------------------- finding the program

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Tools {
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
}

/// True when this machine can use this backend.
pub fn available() -> bool {
    find().is_ok()
}

fn find() -> Result<Tools> {
    let exe = |n: &str| format!("{n}{}", std::env::consts::EXE_SUFFIX);
    let (mpeg, probe) = (exe("ffmpeg"), exe("ffprobe"));
    let mut dirs: Vec<PathBuf> = vec![];
    let mut first = None;
    if let Some(p) = std::env::var_os("TAKEO_FFMPEG").filter(|p| !p.is_empty()) {
        let p = PathBuf::from(p);
        if p.is_dir() {
            dirs.push(p);
        } else if p.is_file() {
            dirs.extend(p.parent().map(Path::to_path_buf));
            first = Some(p);
        } else {
            return Err(MediaError::NoBackend(format!(
                "TAKEO_FFMPEG aponta para {}, que não existe",
                p.display()
            )));
        }
    }
    if let Some(p) = std::env::var_os("PATH") {
        // Relative entries would run whatever sits in the current folder.
        dirs.extend(std::env::split_paths(&p).filter(|d| d.is_absolute()));
    }
    // An app started from the Finder or the Start menu does not get the PATH of the shell.
    if cfg!(windows) {
        dirs.extend([r"C:\ffmpeg\bin", r"C:\Program Files\ffmpeg\bin"].map(PathBuf::from));
        for (var, rest) in [
            ("LOCALAPPDATA", r"Microsoft\WinGet\Links"),
            ("USERPROFILE", r"scoop\shims"),
            ("ProgramData", r"chocolatey\bin"),
        ] {
            dirs.extend(std::env::var_os(var).map(|v| Path::new(&v).join(rest)));
        }
    } else {
        dirs.extend(
            [
                "/opt/homebrew/bin",
                "/usr/local/bin",
                "/opt/local/bin",
                "/usr/bin",
            ]
            .map(PathBuf::from),
        );
    }
    let look = |name: &str| dirs.iter().map(|d| d.join(name)).find(|p| p.is_file());
    let ffmpeg = first
        .or_else(|| look(&mpeg))
        .ok_or_else(|| MediaError::NoBackend("o ffmpeg não está instalado".into()))?;
    // The pair that came together first: mixing versions is asking for trouble.
    let ffprobe = Some(ffmpeg.with_file_name(&probe))
        .filter(|p| p.is_file())
        .or_else(|| look(&probe))
        .ok_or_else(|| MediaError::NoBackend("o ffprobe não está instalado".into()))?;
    Ok(Tools { ffmpeg, ffprobe })
}

fn command(exe: &Path) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}
/// `file:` keeps a name such as `-y.mp4` or `http:x` from being read as an option or a protocol.
fn file_arg(path: &Path) -> OsString {
    let mut s = OsString::from("file:");
    s.push(path);
    s
}

/// `-fps_mode` replaced `-vsync` in 5.1, and the old name is gone from the newest versions.
fn passthrough_args(t: &Tools) -> [&'static str; 2] {
    static MODERN: OnceLock<Mutex<HashMap<PathBuf, bool>>> = OnceLock::new();
    let mut m = MODERN.get_or_init(Default::default).lock();
    let modern = *m.entry(t.ffmpeg.clone()).or_insert_with(|| {
        let out = command(&t.ffmpeg).arg("-version").stdin(Stdio::null()).output();
        let text = out
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        modern_version(&text)
    });
    if modern {
        ["-fps_mode", "passthrough"]
    } else {
        ["-vsync", "passthrough"]
    }
}
fn modern_version(text: &str) -> bool {
    let v = text.split_whitespace().nth(2).unwrap_or_default();
    let mut n = v
        .trim_start_matches('n')
        .split(|c: char| !c.is_ascii_digit())
        .map(|p| p.parse::<u32>());
    match (n.next(), n.next()) {
        (Some(Ok(major)), Some(Ok(minor))) if major < 100 => (major, minor) >= (5, 1),
        (Some(Ok(major)), _) if major < 100 => major > 5,
        // Builds from git ("N-113007-g...") are recent.
        _ => true,
    }
}

// ------------------------------------------------------------------------------------------- processes

/// The last lines the program wrote: what turns "it failed" into a reason.
#[derive(Clone, Default)]
struct Tail(Arc<Mutex<VecDeque<String>>>);
impl Tail {
    fn push(&self, line: &str) {
        let line = line.trim();
        if line.is_empty() {
            return;
        }
        let mut q = self.0.lock();
        q.push_back(line.chars().take(300).collect());
        if q.len() > 12 {
            q.pop_front();
        }
    }
    fn text(&self) -> String {
        self.0.lock().iter().cloned().collect::<Vec<_>>().join(" | ")
    }
    fn error(&self, what: &str) -> MediaError {
        let t = self.text();
        MediaError::Backend(if t.is_empty() {
            format!("ffmpeg: {what}")
        } else {
            format!("ffmpeg: {what}: {t}")
        })
    }
}

/// A child whose stderr is always being read (a full pipe would freeze it) and that never outlives us.
struct Proc {
    child: Child,
    stdin: Option<ChildStdin>,
    tail: Tail,
    drain: Option<JoinHandle<()>>,
}
impl Proc {
    fn spawn(mut cmd: Command, line: impl Fn(&str) -> bool + Send + 'static) -> Result<Self> {
        let mut child = cmd
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| MediaError::NoBackend(format!("não foi possível iniciar o ffmpeg: {e}")))?;
        let tail = Tail::default();
        let drain = child.stderr.take().map(|err| {
            let tail = tail.clone();
            std::thread::spawn(move || {
                let mut r = BufReader::new(err);
                let mut buf = vec![];
                loop {
                    buf.clear();
                    // Bounded: a program that never ends its line must not fill the memory.
                    match (&mut r).take(64 << 10).read_until(b'\n', &mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            let s = String::from_utf8_lossy(&buf);
                            if !line(&s) {
                                tail.push(&s);
                            }
                        }
                    }
                }
            })
        });
        Ok(Self {
            stdin: child.stdin.take(),
            child,
            tail,
            drain,
        })
    }
    fn write(&mut self, data: &[u8]) -> Result<()> {
        let r = match &mut self.stdin {
            Some(s) => s.write_all(data),
            None => return Err(MediaError::Backend("ffmpeg: já finalizado".into())),
        };
        r.map_err(|e| {
            // It died: wait for its last words before telling why.
            let _ = self.child.wait();
            self.join();
            self.tail.error(&e.to_string())
        })
    }
    fn join(&mut self) {
        if let Some(d) = self.drain.take() {
            let _ = d.join();
        }
    }
    /// Closes its input and waits for a clean exit.
    fn finish(mut self, what: &str) -> Result<()> {
        drop(self.stdin.take());
        let status = self.child.wait()?;
        self.join();
        if status.success() {
            Ok(())
        } else {
            Err(self.tail.error(what))
        }
    }
}
impl Drop for Proc {
    fn drop(&mut self) {
        drop(self.stdin.take());
        // Fails when it already ended, which is fine.
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.join();
    }
}

/// Runs a short command to the end and returns its stdout.
fn capture(cmd: &mut Command) -> Result<Vec<u8>> {
    let out = cmd
        .stdin(Stdio::null())
        .output()
        .map_err(|e| MediaError::NoBackend(format!("não foi possível iniciar o ffmpeg: {e}")))?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    let tail = Tail::default();
    String::from_utf8_lossy(&out.stderr)
        .lines()
        .for_each(|l| tail.push(l));
    Err(MediaError::Unsupported(tail.text()))
}

// ----------------------------------------------------------------------------------------------- probe

#[derive(Debug, Clone, Default)]
struct Probe {
    info: MediaInfo,
    /// Time of the file's first packet; broadcast formats do not start at zero.
    start: Us,
    video: Option<usize>,
    color: ColorSpace,
    rgb: bool,
}

pub fn probe(path: &Path) -> Result<MediaInfo> {
    Ok(probe_full(&find()?, path)?.info)
}

fn probe_full(t: &Tools, path: &Path) -> Result<Probe> {
    let json = capture(
        command(&t.ffprobe)
            .args(["-v", "error", "-show_format", "-show_streams", "-of", "json"])
            .arg(file_arg(path)),
    )?;
    let v: serde_json::Value =
        serde_json::from_slice(&json).map_err(|e| MediaError::Backend(format!("ffprobe: {e}")))?;
    parse_probe(&v).ok_or_else(|| MediaError::Unsupported("o arquivo não tem vídeo nem áudio".into()))
}

fn parse_probe(v: &serde_json::Value) -> Option<Probe> {
    // ffprobe writes numbers as strings, and `N/A` or nothing when it does not know.
    let num = |v: &serde_json::Value| -> Option<f64> {
        v.as_f64()
            .or_else(|| v.as_str()?.parse().ok())
            .filter(|n: &f64| n.is_finite() && n.abs() < 1e9)
    };
    let rate = |v: &serde_json::Value| -> Option<f64> {
        let (a, b) = v.as_str()?.split_once('/')?;
        let r = a.parse::<f64>().ok()? / b.parse::<f64>().ok()?;
        (r.is_finite() && r > 0.0 && r <= 1000.0).then_some(r)
    };
    let streams = v["streams"].as_array()?;
    let of = |kind: &str| {
        streams
            .iter()
            .filter(|s| s["codec_type"] == kind)
            .find(|s| s["disposition"]["attached_pic"] != 1)
    };
    let (video, audio) = (of("video"), of("audio"));
    let format = &v["format"];
    let start = num(&format["start_time"]).unwrap_or(0.0);
    let mut p = Probe {
        start: secs(start),
        ..Default::default()
    };
    p.info.has_audio = audio.is_some();
    let total = num(&format["duration"]).unwrap_or(0.0);
    let main = video.or(audio)?;
    // The end of the track itself: the container's end may be that of a longer sound track.
    let end = num(&main["duration"])
        .filter(|d| *d > 0.0)
        .map(|d| d + (num(&main["start_time"]).unwrap_or(start) - start).max(0.0));
    p.info.duration = secs(end.unwrap_or(total).max(0.0));
    let Some(s) = video else { return Some(p) };
    p.video = s["index"].as_u64().map(|i| i as usize);
    let (mut w, mut h) = (s["width"].as_u64()? as f64, s["height"].as_u64()? as f64);
    if let Some((a, b)) = s["sample_aspect_ratio"].as_str().and_then(|r| r.split_once(':')) {
        if let (Ok(a), Ok(b)) = (a.parse::<f64>(), b.parse::<f64>()) {
            if a > 0.0 && b > 0.0 && (0.1..10.0).contains(&(a / b)) {
                w *= a / b;
            }
        }
    }
    let turn = s["side_data_list"]
        .as_array()
        .and_then(|l| l.iter().find_map(|d| num(&d["rotation"])))
        .or_else(|| num(&s["tags"]["rotate"]))
        .unwrap_or(0.0);
    if (turn / 90.0).round() as i64 % 2 != 0 {
        std::mem::swap(&mut w, &mut h);
    }
    if !(1.0..=32768.0).contains(&w) || !(1.0..=32768.0).contains(&h) {
        return None;
    }
    // 4:2:0 has no odd sizes.
    let even = |v: f64| ((v.round() as u32) & !1).max(2);
    (p.info.width, p.info.height) = (even(w), even(h));
    p.info.fps = rate(&s["avg_frame_rate"])
        .or_else(|| rate(&s["r_frame_rate"]))
        .unwrap_or(30.0);
    let pix = s["pix_fmt"].as_str().unwrap_or_default();
    p.rgb = ["rgb", "bgr", "gbr", "pal8", "gray", "monob", "monow"]
        .iter()
        .any(|k| pix.contains(k));
    p.color = if p.rgb {
        ColorSpace::default()
    } else {
        ColorSpace {
            matrix: match s["color_space"].as_str() {
                Some("bt709") => Matrix::Bt709,
                Some("smpte170m" | "bt470bg" | "fcc") => Matrix::Bt601,
                Some("bt2020nc" | "bt2020c") => Matrix::Bt2020,
                // Untagged: every player guesses by size.
                _ if h.min(w) >= 720.0 => Matrix::Bt709,
                _ => Matrix::Bt601,
            },
            full_range: s["color_range"] == "pc" || pix.starts_with("yuvj"),
        }
    };
    Some(p)
}

// --------------------------------------------------------------------------------------------- decoder

pub fn open_video(path: &Path, opts: DecodeOptions) -> Result<Box<dyn VideoDecoder>> {
    let tools = find()?;
    let probe = probe_full(&tools, path)?;
    if probe.video.is_none() {
        return Err(MediaError::Unsupported("o arquivo não tem vídeo".into()));
    }
    let size = fit(probe.info.width, probe.info.height, opts.max_size);
    let mut d = Decoder {
        tools,
        path: path.into(),
        probe,
        size,
        stream: None,
        queue: VecDeque::new(),
        last: None,
    };
    // A file with a good header and nothing decodable must fail here, where the caller can still react.
    let first = d
        .pull()?
        .ok_or_else(|| MediaError::Unsupported("o vídeo está vazio".into()))?;
    d.queue.push_front(first);
    Ok(Box::new(d))
}
fn fit(w: u32, h: u32, max: Option<u32>) -> (u32, u32) {
    match max {
        Some(m) if m > 0 && w.max(h) > m => {
            let k = m as f64 / w.max(h) as f64;
            let f = |v: u32| (((v as f64 * k / 2.0).round() as u32) * 2).max(2);
            (f(w), f(h))
        }
        _ => (w, h),
    }
}

struct Decoder {
    tools: Tools,
    path: PathBuf,
    probe: Probe,
    size: (u32, u32),
    stream: Option<Stream>,
    /// Frames already read and not handed out yet.
    queue: VecDeque<Arc<Nv12Frame>>,
    last: Option<Arc<Nv12Frame>>,
}

/// Reading a little further is cheaper than starting the program again.
const READ_ON: Us = SEC;

impl VideoDecoder for Decoder {
    fn info(&self) -> &MediaInfo {
        &self.probe.info
    }
    fn next_frame(&mut self) -> Result<Option<Arc<Nv12Frame>>> {
        let f = self.pull()?;
        if f.is_some() {
            self.last = f.clone();
        }
        Ok(f)
    }
    fn seek(&mut self, t: Us) -> Result<()> {
        let t = t.max(0);
        let first = self.last.clone().or_else(|| self.queue.front().cloned());
        if let Some(cur) = first.filter(|f| f.pts <= t && t - f.pts <= READ_ON) {
            if self.last.is_none() {
                self.queue.pop_front();
            }
            return self.read_on(cur, t);
        }
        // Long still stretches are normal in a screen recording, so the frame on screen at `t` may be much older
        // than `t`. The packet index tells where it is; if it lies, step back until a frame is old enough.
        let at = self.locate(t);
        for start in [at, Some(t - 2 * SEC), Some(t - 20 * SEC), Some(0)]
            .into_iter()
            .flatten()
        {
            self.restart(start.max(0))?;
            match self.pull()? {
                Some(f) if f.pts <= t || start <= 0 => return self.read_on(f, t),
                _ if start <= 0 => return Ok(()),
                _ => {}
            }
        }
        Ok(())
    }
}
impl Decoder {
    fn pull(&mut self) -> Result<Option<Arc<Nv12Frame>>> {
        if let Some(f) = self.queue.pop_front() {
            return Ok(Some(f));
        }
        if self.stream.is_none() {
            self.restart(0)?;
        }
        match &mut self.stream {
            Some(s) => s.next(),
            None => Ok(None),
        }
    }
    /// Skips from `cur` to the frame on screen at `t` and leaves it as the next one.
    fn read_on(&mut self, mut cur: Arc<Nv12Frame>, t: Us) -> Result<()> {
        loop {
            match self.pull()? {
                Some(f) if f.pts <= t => cur = f,
                Some(f) => {
                    self.queue.push_front(f);
                    break;
                }
                None => break,
            }
        }
        self.queue.push_front(cur);
        self.last = None;
        Ok(())
    }
    /// Time of the last frame at or before `t`, from the file's index, without decoding.
    fn locate(&self, t: Us) -> Option<Us> {
        let abs = t.min(self.probe.info.duration) + self.probe.start;
        let out = capture(
            command(&self.tools.ffprobe)
                .args(["-v", "error", "-select_streams"])
                .arg(self.probe.video?.to_string())
                .args(["-show_entries", "packet=pts_time,flags", "-of", "csv=p=0"])
                .arg("-read_intervals")
                // Past `t` because packets are stored in decoding order.
                .arg(format!("{:.6}%{:.6}", to_secs(abs), to_secs(abs + SEC / 2)))
                .arg(file_arg(&self.path)),
        );
        let out = match out {
            Ok(o) => o,
            Err(e) => {
                tracing::debug!(error = %e, "packet index unavailable");
                return None;
            }
        };
        String::from_utf8_lossy(&out)
            .lines()
            .filter_map(|l| {
                let (pts, flags) = l.split_once(',')?;
                // `D`: decoded but not shown (cut by an edit list).
                (!flags.contains('D'))
                    .then(|| pts.parse::<f64>().ok().filter(|p| p.is_finite()))
                    .flatten()
            })
            .map(secs)
            .filter(|p| *p <= abs + MS)
            .max()
            .map(|p| p - self.probe.start)
    }
    /// Starts reading at the first frame not before `t`.
    fn restart(&mut self, t: Us) -> Result<()> {
        self.queue.clear();
        self.last = None;
        self.stream = None;
        self.stream = Some(Stream::start(&self.tools, &self.path, &self.probe, self.size, t)?);
        Ok(())
    }
}

enum Stamp {
    Base(f64),
    Pts(i64),
}
fn parse_showinfo(line: &str) -> Option<Stamp> {
    let (head, rest) = line.split_once("] ")?;
    if !head.contains("showinfo") {
        return None;
    }
    if let Some((_, tb)) = rest.split_once("config in time_base:") {
        let (a, b) = tb.trim().split([',', ' ']).next()?.split_once('/')?;
        let tb = a.parse::<f64>().ok()? / b.parse::<f64>().ok()?;
        return (tb.is_finite() && tb > 0.0).then_some(Stamp::Base(tb));
    }
    // The printed seconds have six digits in all, which is 10 ms after a quarter of an hour: only the integer
    // timestamp is exact.
    let (n, pts) = rest.split_once(" pts:")?;
    if !n.trim_start().starts_with("n:") {
        return None;
    }
    let pts = pts.split_whitespace().next()?;
    Some(Stamp::Pts(pts.parse().unwrap_or(i64::MIN)))
}

/// One running ffmpeg. The pictures come through stdout and their real timestamps through the log of the
/// `showinfo` filter: recordings have a variable frame rate and raw video carries no time.
struct Stream {
    rx: Option<Receiver<Result<Arc<Nv12Frame>>>>,
    _proc: Proc,
    reader: Option<JoinHandle<()>>,
}
impl Stream {
    fn start(t: &Tools, path: &Path, p: &Probe, (w, h): (u32, u32), at: Us) -> Result<Self> {
        let mut c = command(&t.ffmpeg);
        // `repeat`: without it equal consecutive log lines are merged and a timestamp goes missing.
        c.args([
            "-hide_banner",
            "-nostdin",
            "-nostats",
            "-loglevel",
            "repeat+info",
            "-copyts",
        ]);
        if at > 0 {
            // One millisecond early, so that rounding cannot skip the frame that was asked for.
            c.arg("-ss").arg(format!("{:.6}", to_secs((at - MS).max(0))));
        }
        c.arg("-i").arg(file_arg(path));
        c.arg("-map").arg(format!("0:{}", p.video.unwrap_or(0)));
        let range = if p.color.full_range { "pc" } else { "tv" };
        let matrix = match p.color.matrix {
            Matrix::Bt709 => "bt709",
            Matrix::Bt601 => "smpte170m",
            Matrix::Bt2020 => "bt2020",
        };
        // Said out loud on both sides, otherwise untagged files are converted between guesses.
        let from = if p.rgb {
            String::new()
        } else {
            format!(":in_range={range}:in_color_matrix={matrix}")
        };
        c.arg("-vf").arg(format!(
            "scale={w}:{h}:flags=bicubic{from}:out_range={range}:out_color_matrix={matrix},\
             format=nv12,showinfo=checksum=0"
        ));
        c.args(passthrough_args(t));
        c.args(["-an", "-sn", "-dn", "-f", "rawvideo", "pipe:1"]);
        c.stdin(Stdio::null()).stdout(Stdio::piped());
        let (stamp_tx, stamp_rx) = crossbeam_channel::unbounded();
        let mut proc = Proc::spawn(c, move |line| match parse_showinfo(line) {
            Some(s) => {
                // The reader is gone only when the stream is being dropped.
                let _ = stamp_tx.send(s);
                true
            }
            None => line.contains("showinfo"),
        })?;
        let out = proc
            .child
            .stdout
            .take()
            .ok_or_else(|| MediaError::Backend("ffmpeg: sem saída".into()))?;
        // A few frames ahead: enough to keep the program busy, little memory at 4K.
        let (tx, rx) = crossbeam_channel::bounded(3);
        let (color, start, tail) = (p.color, p.start, proc.tail.clone());
        let reader = std::thread::spawn(move || {
            read_frames(out, &stamp_rx, &tx, (w, h), color, start, &tail);
        });
        Ok(Self {
            rx: Some(rx),
            _proc: proc,
            reader: Some(reader),
        })
    }
    fn next(&mut self) -> Result<Option<Arc<Nv12Frame>>> {
        match self.rx.as_ref().map(Receiver::recv) {
            Some(Ok(r)) => r.map(Some),
            _ => Ok(None),
        }
    }
}
impl Drop for Stream {
    fn drop(&mut self) {
        // In this order: the reader may be waiting for room in the channel, then for data from the program.
        drop(self.rx.take());
        let _ = self._proc.child.kill();
        if let Some(r) = self.reader.take() {
            let _ = r.join();
        }
    }
}

fn read_frames(
    mut out: ChildStdout,
    stamps: &Receiver<Stamp>,
    tx: &Sender<Result<Arc<Nv12Frame>>>,
    (w, h): (u32, u32),
    color: ColorSpace,
    start: Us,
    tail: &Tail,
) {
    let mut base = None;
    let mut any = false;
    let mut last = Us::MIN;
    loop {
        let mut y = vec![0u8; w as usize * h as usize];
        let mut uv = vec![0u8; w as usize * (h as usize / 2)];
        let got = out.read_exact(&mut y).and_then(|_| out.read_exact(&mut uv));
        if got.is_err() {
            if !any {
                // Let the log arrive before quoting it.
                while !matches!(
                    stamps.recv_timeout(Duration::from_secs(2)),
                    Err(RecvTimeoutError::Disconnected | RecvTimeoutError::Timeout)
                ) {}
                let why = tail.text().to_lowercase();
                if why.contains("error") || why.contains("invalid") {
                    let _ = tx.send(Err(tail.error("não foi possível decodificar o vídeo")));
                }
            }
            return;
        }
        // The filter logs a frame before passing it on, so its timestamp is here or about to be.
        let pts = loop {
            match stamps.recv_timeout(Duration::from_secs(10)) {
                Ok(Stamp::Base(b)) => base = Some(b),
                Ok(Stamp::Pts(p)) => break Some(p),
                Err(_) => break None,
            }
        };
        let (Some(pts), Some(base)) = (pts, base) else {
            let _ = tx.send(Err(MediaError::Backend("ffmpeg: quadro sem horário".into())));
            return;
        };
        let mut pts = if pts == i64::MIN {
            last.max(-1) + 1
        } else {
            secs(pts as f64 * base) - start
        };
        // Broken files repeat or reverse timestamps; everything downstream relies on order.
        if pts <= last {
            pts = last + 1;
        }
        last = pts;
        any = true;
        let f = Nv12Frame {
            width: w,
            height: h,
            pts: pts.max(0),
            y,
            y_stride: w,
            uv,
            uv_stride: w,
            color,
        };
        if tx.send(Ok(Arc::new(f))).is_err() {
            return;
        }
    }
}

// ----------------------------------------------------------------------------------------------- audio

/// Streams the first audio track as interleaved stereo f32 at 48 kHz, silence included when it starts late.
pub fn decode_audio_to(
    path: &Path,
    cancel: &AtomicBool,
    sink: &mut dyn FnMut(&[f32]) -> Result<()>,
) -> Result<()> {
    let t = find()?;
    if !probe_full(&t, path)?.info.has_audio {
        return Err(MediaError::Unsupported("o arquivo não tem áudio".into()));
    }
    let mut c = command(&t.ffmpeg);
    c.args(["-hide_banner", "-nostdin", "-nostats", "-loglevel", "error", "-i"])
        .arg(file_arg(path))
        .args(["-map", "0:a:0", "-vn", "-sn", "-dn"])
        // `first_pts=0` fills a late start and `async=1` the holes, so sample n is always at n / 48000 s.
        .args(["-af", "aresample=48000:async=1:first_pts=0"])
        .args(["-ac", "2", "-f", "f32le", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped());
    let mut p = Proc::spawn(c, |_| false)?;
    let mut out = p
        .child
        .stdout
        .take()
        .ok_or_else(|| MediaError::Backend("ffmpeg: sem saída".into()))?;
    let mut buf = vec![0u8; 256 << 10];
    let mut pcm = Vec::with_capacity(buf.len() / 4);
    let mut have = 0;
    loop {
        check(cancel)?;
        let n = out.read(&mut buf[have..])?;
        have += n;
        let whole = have / 8 * 8;
        pcm.clear();
        pcm.extend(
            buf[..whole]
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])),
        );
        if !pcm.is_empty() {
            sink(&pcm)?;
        }
        buf.copy_within(whole..have, 0);
        have -= whole;
        if n == 0 {
            break;
        }
    }
    p.finish("não foi possível decodificar o áudio")
}

// --------------------------------------------------------------------------------------------- encoder

/// Removed when dropped, whatever the reason.
struct Temp(PathBuf);
impl Temp {
    /// Next to the final file, so that the last step is a rename inside one disk.
    fn beside(path: &Path, what: &str) -> Self {
        let name = format!(".{}.{what}", new_id("takeo"));
        Self(path.with_file_name(name))
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        // Missing after the rename, or when the program never created it.
        let _ = std::fs::remove_file(&self.0);
    }
}

fn candidates(codec: VideoCodec) -> &'static [&'static str] {
    match (codec, cfg!(target_os = "macos")) {
        (VideoCodec::H264, true) => &["h264_videotoolbox", "libx264", "libopenh264"],
        (VideoCodec::Hevc, true) => &["hevc_videotoolbox", "libx265"],
        (VideoCodec::H264, false) => &[
            "h264_nvenc",
            "h264_qsv",
            "h264_amf",
            "h264_mf",
            "libx264",
            "libopenh264",
        ],
        (VideoCodec::Hevc, false) => &["hevc_nvenc", "hevc_qsv", "hevc_amf", "hevc_mf", "libx265"],
    }
}
fn codec_args(name: &str, cfg: &EncoderConfig) -> Vec<String> {
    let mut a: Vec<String> = ["-c:v", name].map(String::from).to_vec();
    let mut add = |v: &[&str]| a.extend(v.iter().map(|s| s.to_string()));
    match name {
        "libx264" => add(&["-preset", "veryfast", "-profile:v", "high", "-pix_fmt", "yuv420p"]),
        "libx265" => add(&[
            "-preset",
            "veryfast",
            "-pix_fmt",
            "yuv420p",
            "-x265-params",
            "log-level=error",
        ]),
        "libopenh264" => add(&["-pix_fmt", "yuv420p"]),
        "h264_videotoolbox" | "hevc_videotoolbox" => add(&["-allow_sw", "1"]),
        "h264_nvenc" | "hevc_nvenc" => add(&["-preset", "p4", "-rc", "vbr"]),
        _ => {}
    }
    let rate = cfg.bitrate as u64;
    a.extend(["-b:v".into(), rate.to_string()]);
    if !name.ends_with("_mf") && name != "libopenh264" {
        a.extend(["-maxrate".into(), (rate * 3 / 2).to_string()]);
        a.extend(["-bufsize".into(), (rate * 2).to_string()]);
    }
    // A keyframe every two seconds keeps seeking quick in every player.
    a.extend(["-g".into(), (cfg.fps * 2).to_string()]);
    if cfg.codec == VideoCodec::Hevc {
        // Without this tag QuickTime does not open it.
        a.extend(["-tag:v".into(), "hvc1".into()]);
    }
    a
}

/// Being listed means it was compiled in, not that this machine has the hardware: only encoding tells.
fn encoder_opens(t: &Tools, name: &str, cfg: &EncoderConfig) -> bool {
    let mut c = command(&t.ffmpeg);
    c.args([
        "-hide_banner",
        "-nostdin",
        "-loglevel",
        "error",
        "-f",
        "lavfi",
        "-i",
    ])
    .arg(format!(
        "color=c=black:s={}x{}:r={}",
        cfg.width, cfg.height, cfg.fps
    ))
    .args(["-vf", "format=nv12", "-frames:v", "4"])
    .args(codec_args(name, cfg))
    .args(["-f", "null", "-"])
    .stdin(Stdio::null())
    .stdout(Stdio::null());
    let Ok(mut p) = Proc::spawn(c, |_| false) else {
        return false;
    };
    let limit = Instant::now() + Duration::from_secs(15);
    loop {
        match p.child.try_wait() {
            Ok(Some(s)) => {
                p.join();
                if !s.success() {
                    tracing::debug!(encoder = name, why = %p.tail.text(), "encoder refused");
                }
                return s.success();
            }
            // A driver that hangs counts as broken; dropping `p` kills it.
            _ if Instant::now() > limit => {
                tracing::warn!(encoder = name, "encoder did not answer");
                return false;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(_) => return false,
        }
    }
}

type Key = (Tools, bool, u32, u32, u32);
fn pick_encoder(t: &Tools, cfg: &EncoderConfig) -> Result<&'static str> {
    static CHOSEN: OnceLock<Mutex<HashMap<Key, &'static str>>> = OnceLock::new();
    let key = (
        t.clone(),
        cfg.codec == VideoCodec::Hevc,
        cfg.width,
        cfg.height,
        cfg.fps,
    );
    let cache = CHOSEN.get_or_init(Default::default);
    if let Some(n) = cache.lock().get(&key) {
        return Ok(n);
    }
    let listed = capture(command(&t.ffmpeg).args(["-hide_banner", "-encoders"]))?;
    let listed = String::from_utf8_lossy(&listed).into_owned();
    let listed: Vec<&str> = listed
        .lines()
        .filter_map(|l| l.split_whitespace().nth(1))
        .collect();
    let name = candidates(cfg.codec)
        .iter()
        .copied()
        .find(|n| listed.contains(n) && encoder_opens(t, n, cfg))
        .ok_or_else(|| {
            MediaError::NoBackend(format!(
                "o ffmpeg instalado não grava {} em {}x{}",
                match cfg.codec {
                    VideoCodec::H264 => "H.264",
                    VideoCodec::Hevc => "HEVC",
                },
                cfg.width,
                cfg.height
            ))
        })?;
    tracing::info!(encoder = name, "ffmpeg encoder chosen");
    cache.lock().insert(key, name);
    Ok(name)
}

pub fn create_encoder(cfg: &EncoderConfig) -> Result<Box<dyn Encoder>> {
    let tools = find()?;
    let name = pick_encoder(&tools, cfg)?;
    let video_file = Temp::beside(&cfg.path, "video.mp4");
    let mut c = command(&tools.ffmpeg);
    c.args(["-hide_banner", "-nostats", "-loglevel", "error", "-y"])
        .args(["-f", "rawvideo", "-pix_fmt", "nv12", "-s"])
        .arg(format!("{}x{}", cfg.width, cfg.height))
        .arg("-r")
        .arg(cfg.fps.to_string())
        .args(["-i", "pipe:0", "-an"])
        // Tells the encoder and the container; without it players guess, and small videos come out greenish.
        .args([
            "-vf",
            "setparams=range=tv:color_primaries=bt709:color_trc=bt709:colorspace=bt709",
        ])
        .args(codec_args(name, cfg))
        .args(["-color_range", "tv", "-colorspace", "bt709"])
        .args(["-color_primaries", "bt709", "-color_trc", "bt709"]);
    if !cfg.audio {
        c.args(["-movflags", "+faststart"]);
    }
    c.args(["-f", "mp4"]).arg(file_arg(&video_file.0));
    c.stdin(Stdio::piped()).stdout(Stdio::null());
    let video = Proc::spawn(c, |_| false)?;
    let audio = if cfg.audio {
        // A process of its own instead of a second pipe: one program reading two pipes stops on whichever is
        // empty while we are blocked writing the other.
        let file = Temp::beside(&cfg.path, "audio.m4a");
        let mut c = command(&tools.ffmpeg);
        c.args(["-hide_banner", "-nostats", "-loglevel", "error", "-y"])
            .args(["-f", "f32le", "-ar", "48000", "-ac", "2", "-i", "pipe:0"])
            .args(["-c:a", "aac", "-b:a", "192k", "-f", "mp4"])
            .arg(file_arg(&file.0));
        c.stdin(Stdio::piped()).stdout(Stdio::null());
        Some((Proc::spawn(c, |_| false)?, file))
    } else {
        None
    };
    Ok(Box::new(FfEncoder {
        video,
        audio,
        video_file,
        tools,
        cfg: cfg.clone(),
        name,
        packed: vec![],
        frames: 0,
        samples: 0,
    }))
}

struct FfEncoder {
    // Before the files: they can only be removed once the programs are gone.
    video: Proc,
    audio: Option<(Proc, Temp)>,
    video_file: Temp,
    tools: Tools,
    cfg: EncoderConfig,
    name: &'static str,
    /// The last frame without padding, kept to fill gaps.
    packed: Vec<u8>,
    frames: u64,
    samples: u64,
}

impl Encoder for FfEncoder {
    fn push_video(&mut self, f: &Nv12Frame) -> Result<()> {
        let (w, h) = (self.cfg.width as usize, self.cfg.height as usize);
        if (f.width as usize, f.height as usize) != (w, h) {
            return Err(MediaError::Unsupported(format!(
                "quadro de {}x{} num vídeo de {w}x{h}",
                f.width, f.height
            )));
        }
        if f.color != ColorSpace::default() {
            return Err(MediaError::Unsupported(
                "o vídeo é gravado em BT.709 com faixa limitada".into(),
            ));
        }
        let (ys, uvs) = (f.y_stride as usize, f.uv_stride as usize);
        let enough = |len: usize, stride: usize, rows: usize| stride >= w && len >= stride * (rows - 1) + w;
        if !enough(f.y.len(), ys, h) || !enough(f.uv.len(), uvs, h / 2) {
            return Err(MediaError::Backend("quadro de vídeo incompleto".into()));
        }
        // Raw video has no timestamps, so the time of a frame is its position in the stream.
        let slot = (f.pts.max(0) as i128 * self.cfg.fps as i128 + SEC as i128 / 2) / SEC as i128;
        let slot = slot as u64;
        if slot < self.frames {
            tracing::debug!(pts = f.pts, "frame in an occupied slot, skipped");
            return Ok(());
        }
        let gap = slot - self.frames;
        if gap > self.cfg.fps as u64 * 600 {
            return Err(MediaError::Backend(format!(
                "salto de {gap} quadros no tempo do vídeo"
            )));
        }
        for _ in 0..gap {
            if self.packed.is_empty() {
                pack(f, w, h, &mut self.packed);
            }
            self.video.write(&self.packed)?;
        }
        pack(f, w, h, &mut self.packed);
        self.video.write(&self.packed)?;
        self.frames = slot + 1;
        Ok(())
    }
    fn push_audio(&mut self, samples: &[f32]) -> Result<()> {
        let Some((p, _)) = &mut self.audio else {
            return Err(MediaError::Backend("este vídeo foi criado sem áudio".into()));
        };
        let mut buf = Vec::with_capacity(samples.len() * 4);
        for s in samples {
            // One NaN silences the encoder's whole block.
            let s = if s.is_finite() { *s } else { 0.0 };
            buf.extend_from_slice(&s.to_le_bytes());
        }
        self.samples += samples.len() as u64 / 2;
        p.write(&buf)
    }
    fn finish(mut self: Box<Self>) -> Result<()> {
        if self.frames == 0 {
            return Err(MediaError::Backend("nenhum quadro para gravar".into()));
        }
        let want = self.frames * 48_000 / self.cfg.fps as u64;
        while self.audio.is_some() && self.samples < want {
            let n = (want - self.samples).min(48_000) as usize;
            self.push_audio(&vec![0.0; n * 2])?;
        }
        let me = *self;
        me.video.finish("não foi possível gravar o vídeo")?;
        let done = match me.audio {
            None => me.video_file,
            Some((p, audio_file)) => {
                p.finish("não foi possível gravar o áudio")?;
                let out = Temp::beside(&me.cfg.path, "final.mp4");
                let mut c = command(&me.tools.ffmpeg);
                c.args([
                    "-hide_banner",
                    "-nostdin",
                    "-nostats",
                    "-loglevel",
                    "error",
                    "-y",
                    "-i",
                ])
                .arg(file_arg(&me.video_file.0))
                .arg("-i")
                .arg(file_arg(&audio_file.0))
                .args(["-map", "0:v:0", "-map", "1:a:0", "-c", "copy"]);
                if me.cfg.codec == VideoCodec::Hevc {
                    c.args(["-tag:v", "hvc1"]);
                }
                c.args(["-movflags", "+faststart", "-f", "mp4"])
                    .arg(file_arg(&out.0));
                c.stdin(Stdio::null()).stdout(Stdio::null());
                Proc::spawn(c, |_| false)?.finish("não foi possível juntar áudio e vídeo")?;
                out
            }
        };
        std::fs::rename(&done.0, &me.cfg.path)?;
        Ok(())
    }
    fn name(&self) -> String {
        format!("ffmpeg {}", self.name)
    }
}
fn pack(f: &Nv12Frame, w: usize, h: usize, out: &mut Vec<u8>) {
    out.clear();
    for (plane, stride, rows) in [
        (&f.y, f.y_stride as usize, h),
        (&f.uv, f.uv_stride as usize, h / 2),
    ] {
        if stride == w {
            out.extend_from_slice(&plane[..w * rows]);
        } else {
            plane
                .chunks(stride)
                .take(rows)
                .for_each(|r| out.extend_from_slice(&r[..w]));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn versions() {
        for (v, new) in [
            ("ffmpeg version 4.4.2-0ubuntu0.22.04.1 Copyright", false),
            ("ffmpeg version 5.0.1", false),
            ("ffmpeg version 5.1", true),
            ("ffmpeg version n7.1-3-gabc", true),
            ("ffmpeg version 8.0-full_build-www.gyan.dev", true),
            ("ffmpeg version N-113007-g8d24a28d06", true),
            ("ffmpeg version 2024-01-01-git-abc", true),
            ("", true),
        ] {
            assert_eq!(modern_version(v), new, "{v}");
        }
    }
    #[test]
    fn what_ffprobe_says_is_not_trusted() {
        for v in [
            json!(null),
            json!([]),
            json!({}),
            json!({"streams": []}),
            json!({"streams": 3}),
            json!({"streams": [{"codec_type": "video"}]}),
            json!({"streams": [{"codec_type": "video", "width": 0, "height": 5}]}),
            json!({"streams": [{"codec_type": "video", "width": 99_999_999, "height": 99_999_999}]}),
            json!({"streams": [{"codec_type": "video", "width": -4, "height": 10}]}),
            json!({"streams": [{"codec_type": "subtitle"}]}),
        ] {
            assert!(parse_probe(&v).is_none(), "{v}");
        }
        let odd = json!({
            "streams": [{
                "codec_type": "video", "index": 0, "width": 641, "height": 1, "avg_frame_rate": "0/0",
                "r_frame_rate": "1e400/1", "sample_aspect_ratio": "0:1", "duration": "nan",
                "side_data_list": [{"rotation": "inf"}], "pix_fmt": 7
            }],
            "format": {"duration": "-12", "start_time": "N/A"}
        });
        let p = parse_probe(&odd).unwrap();
        assert_eq!((p.info.width, p.info.height, p.info.duration), (640, 2, 0));
        assert_eq!(p.info.fps, 30.0);
    }
    #[test]
    fn cover_art_is_not_a_video() {
        let v = json!({
            "streams": [
                {"codec_type": "audio", "index": 0, "duration": "3.5"},
                {"codec_type": "video", "index": 1, "width": 600, "height": 600, "disposition": {"attached_pic": 1}}
            ],
            "format": {"duration": "3.6"}
        });
        let p = parse_probe(&v).unwrap();
        assert!(p.video.is_none() && p.info.has_audio);
        assert_eq!(p.info.duration, 3_500_000);
    }
    #[test]
    fn squeezed_pixels_and_sizes() {
        let v = json!({"streams": [{
            "codec_type": "video", "index": 0, "width": 720, "height": 576, "sample_aspect_ratio": "64:45"
        }]});
        let p = parse_probe(&v).unwrap();
        assert_eq!((p.info.width, p.info.height), (1024, 576));
        assert_eq!(fit(1920, 1080, Some(960)), (960, 540));
        assert_eq!(fit(100, 50, Some(960)), (100, 50));
        let (w, h) = fit(32_000, 2, Some(100));
        assert!(w == 100 && h == 2, "{w}x{h}");
    }
}
