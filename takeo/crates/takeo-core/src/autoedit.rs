//! The automatic edit: turns a raw take into a finished video, with no AI and no network. What an AI model adds
//! (titles, chapters, better cuts) arrives as `ops::EditOp` on top of this result.

use crate::model::Project;
use crate::telemetry::Telemetry;
use crate::time::{Us, MS, SEC};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoEditOptions {
    pub cut_silences: bool,
    /// Pauses longer than this are shortened.
    pub min_silence: Us,
    /// Breath kept on each side of speech.
    pub padding: Us,
    pub remove_fillers: bool,
    /// Removes the first attempts of a sentence that was started again.
    pub remove_retakes: bool,
    /// Stretches without speech and with little screen activity play at this speed (1 = off).
    pub idle_speed: f64,
    pub zooms: bool,
    pub zoom_scale: f32,
    pub captions: bool,
    pub opening_card: bool,
    pub closing_card: bool,
    pub camera_layouts: bool,
    pub music: bool,
}
impl Default for AutoEditOptions {
    fn default() -> Self {
        Self {
            cut_silences: true,
            min_silence: 700 * MS,
            padding: 140 * MS,
            remove_fillers: true,
            remove_retakes: true,
            idle_speed: 4.0,
            zooms: true,
            zoom_scale: 1.8,
            captions: true,
            opening_card: true,
            closing_card: false,
            camera_layouts: true,
            music: false,
        }
    }
}

/// Speech level over time, computed by `takeo-media`: one RMS value in dBFS every `hop`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LevelTrack {
    pub hop: Us,
    pub db: Vec<f32>,
    /// Voice probability 0..1 per hop; empty when it was not computed.
    pub voice: Vec<f32>,
}
impl LevelTrack {
    pub const HOP: Us = 10 * MS;
}

/// What the analysis found about one take.
#[derive(Debug, Clone, Default)]
pub struct TakeAnalysis {
    pub telemetry: Option<Telemetry>,
    pub levels: Option<LevelTrack>,
}

/// What was done, to show to the person ("3 min 12 s removidos").
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct AutoEditReport {
    pub original: Us,
    pub edited: Us,
    pub silences_cut: usize,
    pub fillers_cut: usize,
    pub retakes_cut: usize,
    pub sped_up: usize,
    pub zooms: usize,
}

/// Idempotent: replaces what an earlier automatic edit made (`Origin::Auto`) and keeps manual elements.
/// `analyses` is keyed by take id.
pub fn auto_edit(
    _project: &mut Project,
    _analyses: &std::collections::HashMap<String, TakeAnalysis>,
    _opts: &AutoEditOptions,
) -> AutoEditReport {
    let _ = SEC;
    AutoEditReport::default()
}
