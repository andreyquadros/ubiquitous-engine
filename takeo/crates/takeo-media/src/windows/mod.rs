//! Windows backend: Media Foundation, with the graphics card where there is one. `takeo-capture` records with the
//! same writer, so the pieces are public.

pub mod d3d;
pub mod decoder;
pub mod mp4;
pub mod pcm;
pub mod pixels;
pub mod sys;
pub mod watch;
pub mod writer;

use crate::*;
use std::time::Duration;
use sys::HNS;
use windows::Win32::Foundation::*;
use windows::Win32::Media::MediaFoundation::*;
use writer::{Mp4Writer, WriterConfig};

fn error(e: sys::Error, path: &Path) -> MediaError {
    let file = e.hr == ERROR_FILE_NOT_FOUND.to_hresult() || e.hr == ERROR_PATH_NOT_FOUND.to_hresult();
    if file && !path.exists() {
        return MediaError::NotFound(path.into());
    }
    match e.hr {
        MF_E_UNSUPPORTED_BYTESTREAM_TYPE
        | MF_E_INVALID_FILE_FORMAT
        | MF_E_TOPO_CODEC_NOT_FOUND
        | MF_E_INVALIDMEDIATYPE
        | MF_E_INVALIDSTREAMNUMBER
        | MF_E_UNSUPPORTED_FORMAT => MediaError::Unsupported(e.to_string()),
        _ => MediaError::Backend(e.to_string()),
    }
}

pub fn probe(path: &Path) -> Result<MediaInfo> {
    decoder::probe(path).map_err(|e| error(e, path))
}

struct Reader(decoder::Decoder, PathBuf);
impl VideoDecoder for Reader {
    fn info(&self) -> &MediaInfo {
        self.0.info()
    }
    fn seek(&mut self, t: Us) -> Result<()> {
        self.0.seek(t).map_err(|e| error(e, &self.1))
    }
    fn next_frame(&mut self) -> Result<Option<Arc<Nv12Frame>>> {
        self.0.next_picture().map_err(|e| error(e, &self.1))
    }
}
pub fn open_video(path: &Path, opts: DecodeOptions) -> Result<Box<dyn VideoDecoder>> {
    let d = decoder::Decoder::open(path, opts.max_size).map_err(|e| error(e, path))?;
    tracing::debug!(path = %path.display(), gpu = d.on_gpu(), info = ?d.info(), "decoder");
    Ok(Box::new(Reader(d, path.into())))
}

/// Interleaved stereo f32 at 48 kHz of the file's (first) audio track, whole.
pub fn decode_audio(path: &Path) -> Result<Vec<f32>> {
    decoder::decode_audio(path).map_err(|e| error(e, path))
}

struct Export {
    /// `None` once the file is finished or given up.
    writer: Option<Mp4Writer>,
    name: String,
    cfg: EncoderConfig,
    last: Option<Us>,
}
pub fn create_encoder(cfg: &EncoderConfig) -> Result<Box<dyn Encoder>> {
    let even = |v: u32| v >= 2 && v.is_multiple_of(2);
    if !even(cfg.width) || !even(cfg.height) || cfg.fps == 0 || cfg.bitrate == 0 {
        return Err(MediaError::Unsupported(format!(
            "vídeo de {}x{} a {} quadros/s e {} bit/s",
            cfg.width, cfg.height, cfg.fps, cfg.bitrate
        )));
    }
    let writer = Mp4Writer::create(
        &WriterConfig {
            path: cfg.path.clone(),
            width: cfg.width,
            height: cfg.height,
            fps: cfg.fps,
            bitrate: cfg.bitrate,
            codec: cfg.codec,
            audio: cfg.audio,
            fragmented: false,
            live: false,
        },
        // The frames come from memory, so the way through textures has nothing to offer.
        None,
    )
    .map_err(|e| {
        let _ = std::fs::remove_file(&cfg.path);
        error(e, cfg.path.parent().unwrap_or(&cfg.path))
    })?;
    Ok(Box::new(Export {
        name: writer.name(),
        writer: Some(writer),
        cfg: cfg.clone(),
        last: None,
    }))
}
impl Export {
    fn writer(&mut self) -> Result<&mut Mp4Writer> {
        self.writer
            .as_mut()
            .ok_or_else(|| MediaError::Backend("o vídeo já foi encerrado".into()))
    }
}
impl Encoder for Export {
    fn push_video(&mut self, f: &Nv12Frame) -> Result<()> {
        let (w, h) = (self.cfg.width, self.cfg.height);
        if (f.width, f.height) != (w, h) {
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
        if self.last.is_some_and(|l| f.pts <= l) {
            return Err(MediaError::Backend("quadros de vídeo fora de ordem".into()));
        }
        let path = self.cfg.path.clone();
        let writer = self.writer()?;
        let mut complete = true;
        let s = sys::memory_sample(writer.frame_len(), |b| {
            let (y, uv) = ((&f.y[..], f.y_stride as usize), (&f.uv[..], f.uv_stride as usize));
            complete = pixels::pack_nv12(y, uv, (w as usize, h as usize), b);
        })
        .map_err(|e| error(e, &path))?;
        if !complete {
            return Err(MediaError::Backend("quadro de vídeo incompleto".into()));
        }
        writer
            .write(s, f.pts.saturating_mul(10))
            .map_err(|e| error(e, &path))?;
        self.last = Some(f.pts);
        Ok(())
    }
    fn push_audio(&mut self, samples: &[f32]) -> Result<()> {
        let path = self.cfg.path.clone();
        self.writer()?.write_audio(samples).map_err(|e| error(e, &path))
    }
    fn finish(mut self: Box<Self>) -> Result<()> {
        let Some(w) = self.writer.take() else {
            return Err(MediaError::Backend("o vídeo já foi encerrado".into()));
        };
        let r = match self.last {
            None => {
                drop(w);
                Err(MediaError::Backend("o vídeo não tem nenhum quadro".into()))
            }
            // Rounded from the end of the frame, so that the length of the file is exact.
            Some(t) => w
                .finish(
                    t.saturating_mul(10) + HNS / self.cfg.fps as i64,
                    Duration::from_secs(10),
                )
                .map_err(|e| error(e, &self.cfg.path)),
        };
        if r.is_err() {
            let _ = std::fs::remove_file(&self.cfg.path);
        }
        r
    }
    fn name(&self) -> String {
        self.name.clone()
    }
}
impl Drop for Export {
    fn drop(&mut self) {
        // The file is closed first: Windows does not delete an open one.
        if let Some(w) = self.writer.take() {
            drop(w);
            let _ = std::fs::remove_file(&self.cfg.path);
        }
    }
}
