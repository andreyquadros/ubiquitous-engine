//! From words to caption cues, and to SRT/VTT.

use crate::model::Project;
use crate::time::Us;
use crate::timeline::TimelineMap;

/// One caption on screen, in timeline time.
#[derive(Debug, Clone, PartialEq)]
pub struct Cue {
    pub start: Us,
    pub end: Us,
    pub words: Vec<CueWord>,
    /// Index in `words` where each line starts; the first is always 0.
    pub lines: Vec<usize>,
}
#[derive(Debug, Clone, PartialEq)]
pub struct CueWord {
    pub text: String,
    pub start: Us,
    pub end: Us,
}
impl Cue {
    /// Lines joined with `\n`.
    pub fn text(&self) -> String {
        let mut s = String::new();
        for (i, w) in self.words.iter().enumerate() {
            if i > 0 {
                s.push(if self.lines.contains(&i) { '\n' } else { ' ' });
            }
            s.push_str(&w.text);
        }
        s
    }
}

/// Cues for the whole video in the language of `project.captions.lang`.
pub fn cues(_project: &Project, _map: &TimelineMap) -> Vec<Cue> {
    vec![]
}
pub fn to_srt(_cues: &[Cue]) -> String {
    String::new()
}
pub fn to_vtt(_cues: &[Cue]) -> String {
    String::new()
}
