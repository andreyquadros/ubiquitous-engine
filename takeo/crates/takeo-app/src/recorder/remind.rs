//! What is being left out of a recording, told while there is still time: which reminder is due, what was answered, and
//! turning on what was forgotten. The same watch runs over the choices of the card. How it looks is in `notice`.

use super::camera::Look;
use super::signs::Part;
use super::trial::Trial;
use super::{chosen, explain, worker::Job, Phase, Shared, State};
use crate::widgets::{row, switch, Tone};
use takeo_capture::watch::Now;
use takeo_capture::{CaptureError, Extra, Missing, PermissionState, RecordStatus};
use takeo_core::time::{Us, SEC};

crate::messages! {
    Option: "Avisar quando algo ficar de fora", "Warn me when something is left out";
    OptionWhy: "Se o microfone, a câmera ou o som do computador não estiverem sendo gravados, um aviso aparece na sua tela, nunca no vídeo.", "If the microphone, the camera or the computer sound is not being recorded, a notice appears on your screen, never in the video.";
    MostlyMuted: "O microfone ficou mudo na maior parte da gravação.", "The microphone was muted for most of the recording.";
    MostlyPlaying: "O computador tocou som na maior parte da gravação, e ele ficou de fora.", "The computer was playing sound for most of the recording, and it was left out.";
    MostlyDark: "A câmera ficou sem imagem na maior parte da gravação.", "The camera had no picture for most of the recording.";
}

/// The switch of all this, on the card and in the settings. True when it was turned.
pub fn remind_me(ui: &mut egui::Ui, on: &mut bool) -> bool {
    row(ui, t(K::Option), t(K::OptionWhy), |ui| {
        switch(ui, on, t(K::Option)).changed()
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reminder {
    /// It began without them.
    Without {
        voice: bool,
        image: bool,
    },
    Lost(Missing),
}

/// Of one take, and forgotten with it.
#[derive(Debug, Default)]
pub struct Reminders {
    /// What was answered does not come back.
    fine: Vec<Missing>,
    /// Its sign was pressed: it is said whatever was answered before.
    again: Option<Missing>,
    /// The other microphones are on show.
    pub choosing: bool,
    /// What was asked for and is not on yet.
    pub asked: Vec<Asked>,
    /// Since when, in the time of the take, it is said that the voice or the image is not there.
    begins: Us,
}
#[derive(Debug)]
pub struct Asked {
    pub what: Extra,
    /// In the place of another one that is on.
    swaps: bool,
    /// Not while the system does not allow it.
    pub sent: bool,
}
impl Reminders {
    pub fn turning(&self, p: Part) -> bool {
        self.asked.iter().any(|a| a.sent && Part::from(&a.what) == p)
    }
}

impl State {
    /// What is said now: one thing at a time, the worst first.
    pub fn reminder(&self) -> Option<Reminder> {
        // For who did not look at the signs: they are there all the time.
        const BEGINNING: Us = 12 * SEC;
        let (s, r) = (&self.status, &self.reminders);
        if self.phase != Phase::Recording || s.paused {
            return None;
        }
        let lost = |m: Missing| {
            let due = r.again == Some(m) || (self.prefs.remind && !r.fine.contains(&m));
            let now = due && s.missing.contains(&m) && !r.turning(Part::of(m));
            now.then_some(Reminder::Lost(m))
        };
        let begins = self.prefs.remind && s.elapsed < r.begins + BEGINNING;
        let without = |p: Part, fine: bool| begins && !fine && !p.within(self.parts) && !r.turning(p);
        let voice = without(Part::Mic, self.prefs.no_mic_is_fine);
        // A computer without a camera has nothing to turn on.
        let image = without(Part::Camera, self.prefs.no_camera_is_fine) && !self.cameras.is_empty();
        lost(Missing::Muted)
            .or_else(|| lost(Missing::NoVoice))
            .or_else(|| (voice || image).then_some(Reminder::Without { voice, image }))
            .or_else(|| lost(Missing::Playing))
            .or_else(|| lost(Missing::Dark))
    }
    /// What is plugged in now would be a way out.
    pub fn wants_devices(&self) -> bool {
        let none =
            (!self.parts.mic && self.mics.is_empty()) || (!self.parts.camera && self.cameras.is_empty());
        let another = matches!(self.reminder(), Some(Reminder::Lost(m)) if Part::of(m) == Part::Mic);
        self.phase == Phase::Recording && (none || another)
    }
    /// Keeps a status that has just come, and what it says of what was asked for.
    pub fn take_status(&mut self, new: RecordStatus) {
        let said = self.status.warnings.len();
        let failed = |p: Part| {
            let mut news = new.warnings.iter().skip(said);
            news.any(|w| w.starts_with(p.did_not()))
        };
        let r = &mut self.reminders;
        r.asked.retain(|a| !(a.sent && failed(Part::from(&a.what))));
        (self.parts, self.status) = (new.parts, new);
        // Another microphone is on when nothing is wrong with it. A pause does not tell.
        let hears = !self.status.paused && self.lost(Part::Mic).is_none();
        for a in std::mem::take(&mut self.reminders.asked) {
            let on = Part::from(&a.what).within(self.parts) && (hears || !a.swaps);
            if a.sent && on {
                match &a.what {
                    Extra::Camera(_) => self.prefs.turn_camera(true),
                    Extra::Mic(id) => {
                        self.prefs.turn_mic(true);
                        if a.swaps {
                            self.prefs.mic = Some(id.clone());
                        }
                    }
                    Extra::System => self.prefs.system_audio = true,
                }
                self.devices.add(a.what);
            } else {
                self.reminders.asked.push(a);
            }
        }
        // When it is true again it is another matter.
        let r = &mut self.reminders;
        r.again = r.again.filter(|m| self.status.missing.contains(m));
        r.choosing &= !hears;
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
            // Of the two that were missing, the other one has its time again.
            if let Some(Reminder::Without { .. }) = s.reminder() {
                s.reminders.begins = s.status.elapsed;
            }
            let swaps = part.within(s.parts);
            let r = &mut s.reminders;
            r.asked.retain(|a| Part::from(&a.what) != part);
            r.asked.push(Asked {
                what: what.clone(),
                swaps,
                sent,
            });
            // It was answered of the one that was there.
            r.fine.retain(|m| Part::of(*m) != part);
            r.choosing = false;
            s.give_back = sent;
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
    /// It is not said again: in this take, or, of the voice and the image, until they are turned on.
    pub fn is_fine(&self, r: Reminder) {
        {
            let mut s = self.state();
            match r {
                Reminder::Without { voice, image } => {
                    s.prefs.no_mic_is_fine |= voice;
                    s.prefs.no_camera_is_fine |= image;
                    s.reminders.asked.retain(|a| a.sent);
                }
                Reminder::Lost(m) => {
                    s.reminders.fine.push(m);
                    s.reminders.again = None;
                }
            }
        }
        self.wake();
    }
    pub fn say_again(&self, m: Missing) {
        {
            let mut s = self.state();
            (s.reminders.again, s.give_back) = (Some(m), true);
        }
        self.wake();
    }

    /// The same watch over what the card has open, so that it is known before the recording. `at` is any clock.
    pub fn look_over(&self, at: Us) {
        // Taken before the state, as everywhere.
        let (id, mic) = self
            .meter
            .lock()
            .as_ref()
            .map(|m| (m.0.clone(), m.1.level()))
            .unzip();
        let system = self.system.lock().as_ref().map(|l| l.level());
        let picture = self.view.latest().unwrap_or_default();
        let mut s = self.state();
        let same = s.watched.1 == id;
        let ours = matches!(s.trial, Some(Trial::Listen { .. }));
        let now = Now {
            mic: mic.filter(|_| same),
            // What the test plays is not something to record.
            system: system.filter(|_| !s.prefs.system_audio && !ours),
            camera: (s.look == Look::Live).then_some(&*picture),
        };
        let mut missing = s.watched.0.see(at, now);
        s.watched.1 = id;
        // Nobody has to speak yet: for that there is the test.
        missing.retain(|m| *m != Missing::NoVoice && s.prefs.remind);
        s.status.missing = missing;
    }
}

/// How long each thing was missing in a take.
#[derive(Default)]
pub struct Lost {
    all: Vec<(Missing, Us)>,
    lasted: Us,
    /// How long the microphone gave something as loud as a voice.
    voice: Us,
}
impl Lost {
    pub fn see(&mut self, s: &RecordStatus) {
        let step = s.elapsed - std::mem::replace(&mut self.lasted, s.elapsed);
        if s.mic_level > 0.005 {
            self.voice += step;
        }
        for m in &s.missing {
            match self.all.iter_mut().find(|a| a.0 == *m) {
                Some(a) => a.1 += step,
                None => self.all.push((*m, step)),
            }
        }
    }
    /// For the end: what was missing most of the time, but not what the person said was fine. Of a microphone that never
    /// gave a voice the automatic edit tells: it listens to the whole take.
    pub fn most(&self, s: &State) -> Vec<&'static str> {
        let all = self
            .all
            .iter()
            .filter(|(m, time)| s.prefs.remind && !s.reminders.fine.contains(m) && time * 2 > self.lasted);
        all.filter_map(|(m, _)| match m {
            // A few bumps are not one.
            Missing::Muted => (self.voice > 2 * SEC).then_some(K::MostlyMuted),
            Missing::NoVoice => None,
            Missing::Playing => Some(K::MostlyPlaying),
            Missing::Dark => Some(K::MostlyDark),
        })
        .map(t)
        .collect()
    }
}
