//! What the pictures of a recording tell: where the face is, whether the screen moves by itself, and with both, when
//! it is better to look at the person than at the screen.

use crate::decode::Reader;
use crate::{face, ProjectDir, Result};
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use takeo_core::autoedit::AutoEditOptions;
use takeo_core::model::{CameraSpan, FaceAt, Id, MediaRef, Project, Take};
use takeo_core::time::Us;
use takeo_media::{DecodeOptions, Nv12Frame};

/// What the automatic edit does with the camera, on its own.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CameraMoments {
    /// All of `Origin::Auto`: they replace the automatic ones of the project.
    pub spans: Vec<CameraSpan>,
    /// Faces found on the way, by take. A take that already had them is not here.
    pub faces: HashMap<Id, Vec<FaceAt>>,
}

/// Looks for the face in the camera's picture along a take; `Take::faces` receives the answer. Empty when nobody is
/// seen, and for a take without camera. Blocks for as long as it takes to decode the file.
pub fn find_faces(
    dir: &ProjectDir,
    take: &Take,
    progress: &mut dyn FnMut(f32),
    cancel: &AtomicBool,
) -> Result<Vec<FaceAt>> {
    let Some(camera) = &take.camera else {
        progress(1.0);
        return Ok(vec![]);
    };
    face::follow(
        &mut film(dir, camera, face::WHOLE)?,
        take.duration,
        progress,
        cancel,
    )
}

/// The small pictures of a file, by take time.
fn film(
    dir: &ProjectDir,
    file: &MediaRef,
    size: u32,
) -> Result<impl FnMut(Us) -> Result<Option<Arc<Nv12Frame>>>> {
    let options = DecodeOptions { max_size: Some(size) };
    let (mut reader, offset) = (Reader::open(&dir.resolve(&file.path), options)?, file.offset);
    Ok(move |t| Ok(reader.at(t - offset)?.map(|s| s.frame)))
}

/// Where the automatic edit would put the camera with `options`, over the cuts, zooms and texts as they are.
pub fn camera_moments(
    _dir: &ProjectDir,
    _p: &Project,
    _options: &AutoEditOptions,
    progress: &mut dyn FnMut(f32),
    _cancel: &AtomicBool,
) -> Result<CameraMoments> {
    progress(1.0);
    Ok(CameraMoments::default())
}
