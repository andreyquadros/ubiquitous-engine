//! What a recording is losing without the person knowing: a muted microphone, a covered camera, a video that plays while
//! the sound of the computer is off. Only from what is already open: what the person turned off is never listened to.

use crate::CameraPicture;
use takeo_core::time::Us;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Missing {
    /// The microphone is on and nothing comes from it, not even noise: it is muted.
    Muted,
    /// The microphone works, but no voice was heard since it was turned on: it may be another one of the list.
    NoVoice,
    /// The computer is playing something and its sound is not being recorded.
    Playing,
    /// The camera sees nothing: its cover is closed, or there is no light.
    Dark,
}

/// What each source gives now. `None` for what is off, or cannot be known.
#[derive(Debug, Clone, Copy, Default)]
pub struct Now<'a> {
    /// Peaks, 0..1.
    pub mic: Option<f32>,
    /// Only while it is left out.
    pub system: Option<f32>,
    pub camera: Option<&'a CameraPicture>,
}

/// Looks at the sources some times a second. Serves the recording and the choices before it.
#[derive(Debug, Default)]
pub struct Watch {}
impl Watch {
    /// `at` never goes back: the time of the take, or of any clock.
    pub fn see(&mut self, _at: Us, _now: Now) -> Vec<Missing> {
        vec![]
    }
}
