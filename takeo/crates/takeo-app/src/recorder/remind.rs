//! Turning on, in the middle of a recording, what was forgotten.

use super::signs::Part;
use super::{chosen, explain, worker::Job, Phase, Shared, State};
use crate::widgets::Tone;
use takeo_capture::{CaptureError, Extra, PermissionState, RecordStatus};

/// Of one take, and forgotten with it.
#[derive(Debug, Default)]
pub struct Reminders {
    /// What was asked for and is not on yet.
    pub asked: Vec<Asked>,
}
#[derive(Debug)]
pub struct Asked {
    pub what: Extra,
    /// Not while the system does not allow it.
    pub sent: bool,
    /// Nothing failed since then: a warning does not say what it is about.
    coming: bool,
}
impl Reminders {
    pub fn turning(&self, p: Part) -> bool {
        self.asked.iter().any(|a| a.coming && Part::from(&a.what) == p)
    }
}

impl State {
    /// Keeps a status that has just come, and what it says of what was asked for.
    pub fn take_status(&mut self, new: RecordStatus) {
        let failed = new.warnings.len() > self.status.warnings.len();
        (self.parts, self.status) = (new.parts, new);
        for mut a in std::mem::take(&mut self.reminders.asked) {
            if a.sent && Part::from(&a.what).within(self.parts) {
                match &a.what {
                    Extra::Camera(_) => self.prefs.camera_on = true,
                    Extra::Mic(_) => self.prefs.mic_on = true,
                    Extra::System => self.prefs.system_audio = true,
                }
                self.devices.add(a.what);
            } else {
                // It is remembered if it comes on all the same.
                a.coming &= !failed;
                self.reminders.asked.push(a);
            }
        }
    }
}

impl Shared {
    /// Turns on what is not in this recording, with the device of the choices.
    pub fn turn_on(&self, part: Part) {
        let what = {
            let s = self.state();
            match part {
                Part::Camera => chosen(&s.prefs.camera, &s.cameras).map(|d| Extra::Camera(d.id.clone())),
                Part::Mic => chosen(&s.prefs.mic, &s.mics).map(|d| Extra::Mic(d.id.clone())),
                Part::System => Some(Extra::System),
            }
        };
        if let Some(what) = what {
            self.ask_for(what);
        }
    }
    /// Without the permission it is asked for, and this goes on when it comes.
    pub fn ask_for(&self, what: Extra) {
        let part = Part::from(&what);
        let sent = self.platform.permission(part.permission()) == PermissionState::Granted;
        {
            let mut s = self.state();
            if s.phase != Phase::Recording || s.reminders.turning(part) {
                return;
            }
            let r = &mut s.reminders;
            r.asked.retain(|a| Part::from(&a.what) != part);
            r.asked.push(Asked {
                what: what.clone(),
                sent,
                coming: sent,
            });
        }
        if sent {
            if part == Part::Camera {
                self.show_face(true);
            }
            self.job(Job::Add(what));
            self.wake();
        } else {
            self.platform.request_permission(part.permission());
            let why = explain(&CaptureError::Permission(part.permission()));
            self.notice(Tone::Warn, why);
        }
    }
    /// What waited for the system to allow it.
    pub fn ask_again(&self) {
        let waiting: Vec<_> = {
            let s = self.state();
            let all = s.reminders.asked.iter().filter(|a| !a.sent);
            all.map(|a| a.what.clone()).collect()
        };
        for what in waiting {
            if self.platform.permission(Part::from(&what).permission()) == PermissionState::Granted {
                self.ask_for(what);
            }
        }
    }
}
