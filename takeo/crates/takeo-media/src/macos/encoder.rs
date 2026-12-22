//! Exports. The writer wants its two tracks interleaved and stops taking one of them until the other arrives.
//! Whatever it does not take yet waits here, so the order in which the caller delivers a chunk cannot deadlock.

use super::apple::{HeldBuffer, SendBox, NS};
use super::pixels;
use super::writer::{backend, ticks, Core, Tags, VideoSpec, RATE};
use crate::*;
use objc2::rc::autoreleasepool;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Without any progress for this long the export is stuck, not slow.
const STALL: Duration = Duration::from_secs(30);
/// How long the writer may take over one frame before it is believed to be waiting for sound.
const PATIENCE: Duration = Duration::from_millis(100);
/// Audio frames per sample buffer.
const CHUNK: usize = 4096;

fn sound_ns(frames: i64) -> i64 {
    (frames as i128 * NS as i128 / RATE as i128) as i64
}

pub struct ExportEncoder {
    core: Core,
    cfg: EncoderConfig,
    video: VecDeque<(HeldBuffer, i64)>,
    /// Time of the newest frame received.
    front: Option<i64>,
    /// Interleaved samples from `head` on are still to be written.
    pcm: Vec<f32>,
    head: usize,
    /// Stereo frames given to the writer.
    sent: i64,
    /// How far ahead of the picture (ns) the sound was when the writer still wanted more of it. It is not
    /// documented, and it changes along the file.
    lead: i64,
    finished: bool,
}

impl ExportEncoder {
    pub fn create(cfg: &EncoderConfig) -> Result<Self> {
        let spec = VideoSpec {
            path: cfg.path.clone(),
            width: cfg.width,
            height: cfg.height,
            fps: cfg.fps,
            codec: cfg.codec,
            bitrate: cfg.bitrate,
            tags: Tags::Bt709,
        };
        Ok(Self {
            core: Core::create(spec, false, cfg.audio)?,
            cfg: cfg.clone(),
            video: VecDeque::new(),
            front: None,
            pcm: vec![],
            head: 0,
            sent: 0,
            lead: 0,
            finished: false,
        })
    }

    /// Stereo frames received so far.
    fn received(&self) -> i64 {
        self.sent + ((self.pcm.len() - self.head) / 2) as i64
    }

    fn stuck(&self, why: &str) -> MediaError {
        let ready = |r| if r { "pronto" } else { "ocupado" };
        backend(format!(
            "a exportação parou: {why} (som {} em {} ms, faltam {} ms; imagem {} em {} ms, faltam {} quadros)",
            ready(self.core.audio_ready()),
            sound_ns(self.sent) / 1_000_000,
            sound_ns(self.received() - self.sent) / 1_000_000,
            ready(self.core.video_ready()),
            self.core.last_video.unwrap_or(-1) / 1_000_000,
            self.video.len(),
        ))
    }

    /// Hands the writer everything it accepts now. `true` if it took something.
    fn pump(&mut self) -> Result<bool> {
        self.core.check()?;
        let mut any = false;
        loop {
            let mut step = false;
            // Sound first: it is what the picture waits for.
            while self.head < self.pcm.len() && self.core.audio_ready() {
                let to = (self.head + CHUNK * 2).min(self.pcm.len());
                self.core.append_audio(&self.pcm[self.head..to], self.sent)?;
                self.sent += ((to - self.head) / 2) as i64;
                self.head = to;
                step = true;
            }
            if self.core.video_ready() {
                if let Some((buf, ns)) = self.video.pop_front() {
                    self.core.append_video(&buf.0, ns)?;
                    self.lead = self.lead.min((sound_ns(self.sent) - ns).max(0));
                    step = true;
                }
            }
            if !step {
                break;
            }
            any = true;
        }
        if self.head * 2 > self.pcm.len() {
            self.pcm.drain(..self.head);
            self.head = 0;
        }
        Ok(any)
    }

    /// Waits for the encoder to catch up with the pictures, unless what it lacks is sound that has not come.
    fn drain(&mut self) -> Result<()> {
        let mut progress = Instant::now();
        loop {
            if self.pump()? {
                progress = Instant::now();
            }
            let Some(&(_, next)) = self.video.front() else {
                return Ok(());
            };
            // It has taken all the sound there is and still refuses the picture: more sound is what it needs.
            let ahead = sound_ns(self.received()) - next;
            let hungry = self.cfg.audio && self.head == self.pcm.len();
            if hungry && progress.elapsed() > PATIENCE {
                self.lead = self.lead.max(ahead + NS / 4);
            }
            let starved = hungry && ahead <= self.lead;
            // Two seconds of frames: twice the largest chunk callers are asked for.
            if starved && self.video.len() <= self.cfg.fps as usize * 2 {
                return Ok(());
            }
            if progress.elapsed() > STALL {
                return Err(self.stuck(if starved {
                    "o som ficou mais de dois segundos atrás da imagem"
                } else {
                    "o codificador não responde"
                }));
            }
            std::thread::sleep(Duration::from_micros(300));
        }
    }

    fn close(&mut self) -> Result<()> {
        let Some(last) = self.front else {
            return Err(backend("nenhum quadro para exportar"));
        };
        let mut end = last + NS / self.cfg.fps as i64;
        if self.cfg.audio {
            // Both tracks end together: players show black, or stop, where one of them is missing.
            let want = ((end as i128 * RATE as i128 + NS as i128 / 2) / NS as i128) as i64;
            let missing = (want - self.received()).max(0) as usize;
            self.pcm.resize(self.pcm.len() + missing * 2, 0.0);
            end = end.max(sound_ns(self.received()));
        }
        let (mut audio_open, mut video_open) = (self.cfg.audio, true);
        let mut progress = Instant::now();
        loop {
            if self.pump()? {
                progress = Instant::now();
            }
            if audio_open && self.head == self.pcm.len() {
                self.core.end_track(false)?;
                audio_open = false;
            }
            if video_open && self.video.is_empty() {
                self.core.end_track(true)?;
                video_open = false;
            }
            if !audio_open && !video_open {
                break;
            }
            if progress.elapsed() > STALL {
                return Err(self.stuck("o codificador não responde"));
            }
            std::thread::sleep(Duration::from_micros(300));
        }
        self.core.finish(end)
    }
}

impl Encoder for ExportEncoder {
    fn push_video(&mut self, f: &Nv12Frame) -> Result<()> {
        if (f.width, f.height) != (self.cfg.width, self.cfg.height) {
            return Err(MediaError::Unsupported(format!(
                "quadro de {}x{} num vídeo de {}x{}",
                f.width, f.height, self.cfg.width, self.cfg.height
            )));
        }
        if f.color != ColorSpace::default() {
            return Err(MediaError::Unsupported(format!("quadro em {:?}", f.color)));
        }
        let ns = f.pts.checked_mul(1000).filter(|ns| *ns >= 0);
        // The writer takes a frame that goes back in time and dies at the next one, far from the cause.
        let newer = |ns: &i64| self.front.is_none_or(|l| ticks(*ns) > ticks(l));
        let Some(ns) = ns.filter(newer) else {
            return Err(backend(format!("quadro fora de ordem: {} µs", f.pts)));
        };
        autoreleasepool(|_| {
            let buf = self.core.buffer()?;
            pixels::fill(&buf, f)?;
            self.video.push_back((SendBox(buf), ns));
            self.front = Some(ns);
            self.drain()
        })
    }
    fn push_audio(&mut self, samples: &[f32]) -> Result<()> {
        if !self.cfg.audio {
            return Err(backend("arquivo criado sem trilha de áudio"));
        }
        if !samples.len().is_multiple_of(2) {
            return Err(backend("áudio estéreo com número ímpar de amostras"));
        }
        // One NaN silences the AAC encoder until the end of the file.
        self.pcm
            .extend(samples.iter().map(|v| if v.is_finite() { *v } else { 0.0 }));
        autoreleasepool(|_| self.drain())
    }
    fn finish(mut self: Box<Self>) -> Result<()> {
        let r = autoreleasepool(|_| self.close());
        self.finished = r.is_ok();
        r
    }
    fn name(&self) -> String {
        match self.core.spec.effective_codec() {
            VideoCodec::H264 => "VideoToolbox (H.264)".into(),
            VideoCodec::Hevc => "VideoToolbox (HEVC)".into(),
        }
    }
}
impl Drop for ExportEncoder {
    fn drop(&mut self) {
        if !self.finished {
            autoreleasepool(|_| self.core.cancel());
        }
    }
}
