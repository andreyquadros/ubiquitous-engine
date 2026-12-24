//! Where the face is at every moment, steady enough to frame a picture around it.

use crate::geom::Rect;
use crate::model::{FaceAt, Take};
use crate::time::Us;

#[derive(Debug, Clone)]
pub struct FacePath {
    seen: Vec<FaceAt>,
}
impl FacePath {
    /// `None` when no face was found in the take.
    pub fn new(take: &Take) -> Option<Self> {
        let seen = take.faces.clone().filter(|f| !f.is_empty())?;
        Some(Self { seen })
    }
    /// At `t` in take time, 0..1 of the camera's picture.
    pub fn at(&self, t: Us) -> Option<Rect> {
        let i = self.seen.partition_point(|f| f.t <= t).saturating_sub(1);
        self.seen.get(i).map(|f| f.at)
    }
}
