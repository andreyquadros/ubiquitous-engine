use crate::*;

pub fn probe(_path: &Path) -> Result<MediaInfo> {
    Err(MediaError::NoBackend("nativo".into()))
}
pub fn open_video(_path: &Path, _opts: DecodeOptions) -> Result<Box<dyn VideoDecoder>> {
    Err(MediaError::NoBackend("nativo".into()))
}
pub fn create_encoder(_cfg: &EncoderConfig) -> Result<Box<dyn Encoder>> {
    Err(MediaError::NoBackend("nativo".into()))
}
/// Interleaved stereo f32 at 48 kHz of the file's (first) audio track, whole.
pub fn decode_audio(_path: &Path) -> Result<Vec<f32>> {
    Err(MediaError::NoBackend("nativo".into()))
}
