//! What one frame looks like, as a flat list of simple things to draw.
//!
//! `SceneContext::frame` turns *project + time* into a `Frame`. All decisions (easing, camera path, caption
//! timing, layout) are taken here, in plain testable code; the GPU crate only knows how to draw a dozen
//! primitives. The preview and the export draw the same `Frame`, so what is seen is what is exported.

mod draw;
pub use draw::*;

use crate::model::{Id, Project};
use crate::telemetry::Telemetry;
use crate::time::Us;
use crate::timeline::TimelineMap;
use std::collections::HashMap;
use std::sync::Arc;

/// Everything that is worth computing once per edit instead of once per frame: the timeline map, the smoothed
/// cursor, the camera path (a spring simulated over the whole timeline, so that seeking gives the same picture
/// as playing) and the caption cues. Building it for a 30-minute project must take well under 100 ms.
pub struct SceneContext {
    pub project: Arc<Project>,
    pub map: TimelineMap,
}
pub type TelemetryMap = HashMap<Id, Arc<Telemetry>>;

impl SceneContext {
    pub fn new(project: Arc<Project>, _telemetry: &TelemetryMap) -> Self {
        let map = TimelineMap::new(&project);
        Self { project, map }
    }
    pub fn duration(&self) -> Us {
        self.map.duration
    }
    /// The picture at timeline time `t` for a canvas of `width` x `height`. `captions` false leaves the captions
    /// out (export with separate subtitles).
    pub fn frame(&self, _t: Us, width: u32, height: u32, _captions: bool) -> Frame {
        Frame {
            width,
            height,
            layers: vec![],
        }
    }
}
