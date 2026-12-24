//! "Test" in the card: a few seconds of the microphone played back, and a chime for the sound of the computer. A level
//! that moves may be the one of the wrong microphone; only hearing oneself convinces.

use super::{card_id, sound, Phase, Shared};
use std::cell::Cell;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How far the test of the microphone is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Trial {
    /// Somebody should be speaking, until then.
    Speak { until: Instant },
    /// What was heard is being played, until then.
    Listen { until: Instant },
    /// Whoever heard themselves can record.
    Done,
    /// The microphone is muted, or it is another one.
    Silence,
    /// The computer has nowhere to play it.
    NoSpeaker,
}
/// The same for the sound of the computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chime {
    Playing,
    Heard,
    /// It played, and did not arrive here.
    Silence,
    NoSpeaker,
}

const SPEAK: Duration = Duration::from_secs(4);
/// For a microphone that opens late or sends nothing.
const PATIENCE: Duration = Duration::from_secs(2);

impl Shared {
    /// Starts the test, or stops the one that is running.
    pub fn try_mic(self: &Arc<Self>) {
        let first = Trial::Speak {
            until: Instant::now() + SPEAK,
        };
        {
            let mut s = self.state();
            if s.phase != Phase::Setup {
                return;
            }
            if let Some(Trial::Speak { .. } | Trial::Listen { .. }) = s.trial {
                s.trial = None;
                return;
            }
            s.trial = Some(first);
        }
        let sh = self.clone();
        super::spawn("takeo-mic-test", move || mic(&sh, first));
    }
    pub fn play_chime(self: &Arc<Self>) {
        {
            let mut s = self.state();
            if s.chime == Some(Chime::Playing) {
                return;
            }
            s.chime = Some(Chime::Playing);
        }
        let sh = self.clone();
        super::spawn("takeo-chime", move || {
            let loudest = Cell::new(0f32);
            // Asked many times a second while it plays: a good moment to see whether it arrives.
            let watch = || {
                let level = sh.system.lock().as_ref().map_or(0.0, |s| s.level());
                loudest.set(loudest.get().max(level));
                sh.state().chime != Some(Chime::Playing)
            };
            let end = match sh.platform.play(&sound::chime(), &watch) {
                Err(e) => {
                    tracing::warn!("chime: {e:#}");
                    Chime::NoSpeaker
                }
                Ok(()) if loudest.get() > 0.01 => Chime::Heard,
                Ok(()) => Chime::Silence,
            };
            {
                let mut s = sh.state();
                // Turned off in the meantime, nobody is waiting for the answer.
                if s.chime == Some(Chime::Playing) {
                    s.chime = Some(end);
                }
            }
            sh.repaint(card_id());
        });
    }
    /// Moves on only if nobody stopped this test, or started another, in the meantime.
    fn go_on(&self, from: Trial, to: Trial) -> bool {
        let mut s = self.state();
        let mine = s.trial == Some(from);
        if mine {
            s.trial = Some(to);
        }
        drop(s);
        self.repaint(card_id());
        mine
    }
}

fn mic(sh: &Shared, first: Trial) {
    let took = |lasts| sh.meter.lock().as_ref().and_then(|m| m.1.take(lasts));
    if let Some(m) = &*sh.meter.lock() {
        m.1.keep();
    }
    let limit = Instant::now() + SPEAK + PATIENCE;
    let heard = loop {
        if let Some(h) = took(SPEAK) {
            break h;
        }
        if sh.state().trial != Some(first) {
            took(Duration::ZERO);
            return;
        }
        if Instant::now() > limit {
            break took(Duration::ZERO).unwrap_or_default();
        }
        std::thread::sleep(Duration::from_millis(40));
    };
    if !heard.has_voice() {
        sh.go_on(first, Trial::Silence);
        return;
    }
    let playing = Trial::Listen {
        until: Instant::now() + heard.lasts(),
    };
    if !sh.go_on(first, playing) {
        return;
    }
    let end = match sh.platform.play(&heard, &|| sh.state().trial != Some(playing)) {
        Ok(()) => Trial::Done,
        Err(e) => {
            tracing::warn!("microphone test: {e:#}");
            Trial::NoSpeaker
        }
    };
    sh.go_on(playing, end);
}
