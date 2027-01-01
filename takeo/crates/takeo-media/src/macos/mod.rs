//! VideoToolbox through AVFoundation: `AVAssetReader` decodes, `AVAssetWriter` encodes, both in hardware.
//!
//! An Objective-C exception cannot be caught from Rust: it aborts the process. AVFoundation raises them for every
//! broken precondition, so each one is checked before the call instead of handled after it.

pub mod apple;
mod decoder;
mod encoder;
mod pixels;
#[cfg(test)]
mod tests;
mod writer;

use crate::*;

pub fn probe(path: &Path) -> Result<MediaInfo> {
    decoder::probe(path)
}
pub fn open_video(path: &Path, opts: DecodeOptions) -> Result<Box<dyn VideoDecoder>> {
    Ok(Box::new(decoder::Decoder::open(path, opts)?))
}
pub fn create_encoder(cfg: &EncoderConfig) -> Result<Box<dyn Encoder>> {
    Ok(Box::new(encoder::ExportEncoder::create(cfg)?))
}
/// Interleaved stereo f32 at 48 kHz of the file's (first) audio track, whole. Sample 0 is time 0 of the file.
pub fn decode_audio(path: &Path) -> Result<Vec<f32>> {
    decoder::decode_audio(path)
}
