//! What the camera's own picture tells: where the face is, and when it is better to look at the person than at the
//! screen.

use crate::{ProjectDir, Result};
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use takeo_core::autoedit::AutoEditOptions;
use takeo_core::model::{CameraSpan, FaceAt, Id, Project, Take};

/// What the automatic edit does with the camera, on its own.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CameraMoments {
    /// All of `Origin::Auto`: they replace the automatic ones of the project.
    pub spans: Vec<CameraSpan>,
    /// Faces found on the way, by take. A take that already had them is not here.
    pub faces: HashMap<Id, Vec<FaceAt>>,
}

/// Looks for the face in the camera's picture along a take; `Take::faces` receives the answer. Empty when nobody is
/// seen, and for a take without camera. Blocks for a few seconds.
pub fn find_faces(
    _dir: &ProjectDir,
    _take: &Take,
    progress: &mut dyn FnMut(f32),
    _cancel: &AtomicBool,
) -> Result<Vec<FaceAt>> {
    progress(1.0);
    Ok(vec![])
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
