//! What a recording is losing without the person knowing: a muted microphone, a covered camera, a video that plays while
//! the sound of the computer is off. Only from what is already open: what the person turned off is never listened to.

use crate::CameraPicture;
use takeo_core::time::{Us, MS, SEC};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Missing {
    /// The microphone is on and nothing comes from it, not even noise: it is muted.
    Muted,
    /// The microphone works, but no voice was heard since it was turned on: it may be another one of the list.
    NoVoice,
    /// The computer is playing something and its sound is not being recorded.
    Playing,
    /// The camera is on and shows nothing: its cover is closed, there is no light, or it stopped sending pictures.
    Dark,
}

/// What each source gives now. `None` for what is off, or cannot be known: when it is back, nothing is known of it.
/// Another microphone is another source: one look with `None` between the two.
#[derive(Debug, Clone, Copy, Default)]
pub struct Now<'a> {
    /// Peaks, 0..1.
    pub mic: Option<f32>,
    /// Only while it is left out.
    pub system: Option<f32>,
    /// An empty one while it is on and sends none.
    pub camera: Option<&'a CameraPicture>,
}

/// Looks at the sources some times a second. Serves the recording and the choices before it.
#[derive(Debug, Default)]
pub struct Watch {
    last: Option<Us>,
    mic: Mic,
    system: System,
    camera: Camera,
}
impl Watch {
    /// A look tells of the last moments only. Who looks seldom gets the same answers, later.
    const REACH: Us = 250 * MS;

    /// `at` never goes back: the time of the take, or of any clock.
    pub fn see(&mut self, at: Us, now: Now) -> Vec<Missing> {
        let step = (at - self.last.replace(at).unwrap_or(at)).clamp(0, Self::REACH);
        if now.mic.is_none() {
            self.mic = Mic::default();
        }
        if now.system.is_none() {
            self.system = System::default();
        }
        if now.camera.is_none() {
            self.camera = Camera::default();
        }
        [
            now.mic.and_then(|v| self.mic.hear(v, step)),
            now.system.and_then(|v| self.system.hear(v, step)),
            now.camera.and_then(|p| self.camera.look(p, step)),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}

#[derive(Debug)]
struct Mic {
    heard: bool,
    /// How long there has been nothing, until now.
    nothing: Us,
    /// How long there was something in all, and how much of it was a voice.
    something: Us,
    voice: Us,
    /// The quietest it was lately, without the moments of nothing.
    floor: f32,
    /// The last two looks that were compared, and the time since then.
    before: [f32; 2],
    since: Us,
}
impl Default for Mic {
    fn default() -> Self {
        Self {
            heard: false,
            nothing: 0,
            something: 0,
            voice: 0,
            floor: 1.0,
            before: [0.0; 2],
            since: 0,
        }
    }
}
impl Mic {
    /// -86 dBFS. A muted microphone gives zeros, or the last bit of 16 (-90 dBFS). One that works never gets here: the
    /// noise of the circuit of a laptop, alone, has its peaks at -80 dBFS before any gain (-26 dBFS for 94 dB of sound,
    /// 65 dB above its noise), and what is measured in quiet rooms is -60 to -50 dBFS.
    const NOTHING: f32 = 5e-5;
    /// The programs of video calls wait for four seconds. A device may take one to begin.
    const NEVER_HEARD: Us = 5 * SEC;
    /// Programs that clean the voice (Krisp, NVIDIA Broadcast, the voice isolation of macOS) send zeros between the
    /// sentences, and who shows something says nothing for a while.
    const WENT_QUIET: Us = 30 * SEC;
    const NO_VOICE: Us = 15 * SEC;

    /// -50 dBFS. A voice is 60 dB loud at a metre and 66 at half (ISO 3382-3), with peaks 12 dB above: from that same
    /// microphone without any gain they are at -42 dBFS, and people speak lower than that, or sit back.
    const LOUD: f32 = 0.003;
    /// And 8 dB above the quietest moment: a fan can be as loud as that, but it never pauses.
    const STANDS_OUT: f32 = 2.5;
    /// The first moments do not count: a device may begin from nothing.
    const SETTLES: Us = SEC;
    /// 2 dB in a second. A microphone that corrects itself takes up to ten seconds to find its level, and the noise
    /// rises with it.
    const RISES: f32 = 0.25;
    /// The meters fall to 0.53 in this time after a key or a bump, which are only one instant.
    const APART: Us = 50 * MS;
    const HOLDS: f32 = 0.8;
    /// Three bumps in a row stay below it, and a real voice takes two or three seconds to reach it. Typing without a
    /// pause gets there too, and well: that microphone is near the person.
    const SPOKEN: Us = 300 * MS;

    fn hear(&mut self, level: f32, step: Us) -> Option<Missing> {
        if level > Self::NOTHING {
            self.heard = true;
            self.nothing = 0;
            self.something += step;
        } else {
            self.nothing += step;
        }
        self.since += step;
        if self.since >= Self::APART {
            let [last, older] = self.before;
            // The meter also falls for a moment when a busy computer delivers late.
            let lately = level.max(last).max(older);
            if level > Self::NOTHING && self.something >= Self::SETTLES {
                let risen = self.floor * (1.0 + Self::RISES * self.since as f32 / SEC as f32);
                self.floor = lately.min(risen);
            }
            let loud = Self::LOUD.max(self.floor * Self::STANDS_OUT);
            if level.min(last) >= loud && level >= last * Self::HOLDS {
                self.voice += self.since;
            }
            (self.before, self.since) = ([level, last], 0);
        }
        let patience = if self.heard {
            Self::WENT_QUIET
        } else {
            Self::NEVER_HEARD
        };
        if self.nothing >= patience {
            Some(Missing::Muted)
        } else {
            (self.something >= Self::NO_VOICE && self.voice < Self::SPOKEN).then_some(Missing::NoVoice)
        }
    }
}

#[derive(Debug, Default)]
struct System {
    plays: Us,
    quiet: Us,
}
impl System {
    /// -60 dBFS: nobody hears less than that. Programs that keep the device open send zeros or a faint noise.
    const PLAYS: f32 = 1e-3;
    /// The longest of the alert sounds of macOS lasts 2.2 s, and the meters take half a second to fall after a loud one.
    const LASTS: Us = 3 * SEC;
    /// Between two words. Two messages in a row have more than this between them.
    const GAP: Us = 400 * MS;
    /// Between two sentences, or two videos.
    const OVER: Us = 5 * SEC;

    fn hear(&mut self, level: f32, step: Us) -> Option<Missing> {
        let playing = self.plays >= Self::LASTS;
        if level >= Self::PLAYS {
            self.plays += step;
            self.quiet = 0;
        } else {
            self.quiet += step;
            if self.quiet >= if playing { Self::OVER } else { Self::GAP } {
                self.plays = 0;
            }
        }
        (self.plays >= Self::LASTS).then_some(Missing::Playing)
    }
}

#[derive(Debug, Default)]
struct Camera {
    dark: Us,
}
impl Camera {
    /// Of 255, in the strongest of the three colours: a screen lights a face in blue.
    const LIT: usize = 32;
    /// A covered lens gives black and the noise of a sensor that does its best to see: grains of all colours, some
    /// brighter than that. Little of it is left in the mean of these points, side by side.
    const POINTS: usize = 16;
    /// A hundredth of them is still several.
    const SAMPLES: usize = 800;
    /// Of the samples: the face of somebody a metre and a half away takes this much of the picture of a webcam, and
    /// may be all that the screen lights.
    const ENOUGH: f32 = 0.01;
    /// A camera begins black, and finds the light of the room in a second or two.
    const DARK: Us = 3 * SEC;

    fn look(&mut self, p: &CameraPicture, step: Us) -> Option<Missing> {
        let pieces = p.rgba.chunks_exact(4 * Self::POINTS);
        // An odd step walks through all the columns.
        let every = (pieces.len() / Self::SAMPLES) | 1;
        let is_lit = |piece: &[u8]| {
            (0..3).any(|colour| {
                let sum: usize = piece[colour..].iter().step_by(4).map(|v| *v as usize).sum();
                sum >= Self::LIT * Self::POINTS
            })
        };
        let samples = pieces.step_by(every);
        // More light to take it back than to say it, or a picture at the limit would make it blink.
        let more = if self.dark >= Self::DARK { 1.5 } else { 1.0 };
        let enough = samples.len() as f32 * Self::ENOUGH * more;
        let lit = samples.filter(|piece| is_lit(piece)).count() as f32;
        // An empty picture has no samples at all.
        self.dark = if lit <= enough { self.dark + step } else { 0 };
        (self.dark >= Self::DARK).then_some(Missing::Dark)
    }
}

#[cfg(test)]
mod tests {
    use super::Missing::*;
    use super::*;

    /// A clock, and what was said each time it changed.
    #[derive(Default)]
    struct Run {
        watch: Watch,
        at: Us,
        said: Vec<Missing>,
    }
    impl Run {
        /// Looks every `ms` for `secs`; `now` receives the time since the beginning of this part, in seconds.
        /// The result has the time of each change, too.
        fn every<'a>(&mut self, ms: Us, secs: f32, now: impl Fn(f32) -> Now<'a>) -> Vec<(f32, Vec<Missing>)> {
            let (from, mut out) = (self.at, vec![]);
            while self.at - from < (secs * 1e6) as Us {
                self.at += ms * MS;
                let t = (self.at - from) as f32 / 1e6;
                let said = self.watch.see(self.at, now(t));
                if said != self.said {
                    self.said.clone_from(&said);
                    out.push((t, said));
                }
            }
            out
        }
        fn mic(&mut self, secs: f32, level: impl Fn(f32) -> f32) -> Vec<(f32, Vec<Missing>)> {
            self.every(80, secs, |t| mic(level(t)))
        }
        fn system(&mut self, secs: f32, level: impl Fn(f32) -> f32) -> Vec<(f32, Vec<Missing>)> {
            self.every(80, secs, |t| Now {
                system: Some(level(t)),
                ..Now::default()
            })
        }
        fn camera(&mut self, secs: f32, p: &CameraPicture) -> Vec<(f32, Vec<Missing>)> {
            self.every(80, secs, |_| Now {
                camera: Some(p),
                ..Now::default()
            })
        }
    }
    fn mic<'a>(level: f32) -> Now<'a> {
        Now {
            mic: Some(level),
            ..Now::default()
        }
    }
    /// The only change was this one, near this time.
    fn once(changes: &[(f32, Vec<Missing>)], at: f32, said: &[Missing]) {
        assert!(
            matches!(changes, [(t, s)] if (t - at).abs() < 0.6 && s == said),
            "{changes:?}, not {said:?} at {at}"
        );
    }
    /// The same numbers in 0..1 every time.
    fn random(t: f32) -> f32 {
        ((t * 1000.0).round() * 12.9898)
            .sin()
            .mul_add(43758.547, 0.0)
            .rem_euclid(1.0)
    }
    /// What a meter shows of sounds that begin at `at` with this peak: 0.88 for each hundredth of a second.
    fn falling(t: f32, at: f32, peak: f32) -> f32 {
        if t < at {
            0.0
        } else {
            peak * 0.88f32.powf((t - at) * 100.0)
        }
    }

    /// The peaks of eleven seconds of a public speech from an old tape, twenty to a second: 'a' is the loudest, each
    /// letter is 2 dB less. Four sentences, and the noise between them.
    const SPEECH: &[u8] = b"zrpqpqebabhkncaaaaabbbbbbknbaaccbcebbbcbjhhnoopppopppqpqpopppppqpfbbbbbbbjlnonpndbbbb\
        clompppopoppqoppponpoopfbbkkfbbclkbabklfddghkcdijfdefjleeidbbbdfgjlnnonnopopophcbbbbcmmibcjllddddejkeejjffgij\
        ggfcbcifbdllkklolklnjkjihf";
    /// As a meter shows it, with its loudest at `peak`. What is below `gate` is sent as zeros.
    fn speech(t: f32, peak: f32, gate: f32) -> f32 {
        let at = |i: usize| {
            let v = 10f32.powf((SPEECH[i % SPEECH.len()] - b'a') as f32 / -10.0);
            peak * if v < gate { 0.0 } else { v }
        };
        let i = (t * 20.0) as usize;
        (0..8.min(i + 1))
            .map(|k| at(i - k) * 0.53f32.powi(k as i32))
            .fold(0.0, f32::max)
    }

    #[test]
    fn a_microphone_that_never_gave_anything_is_muted_and_noise_takes_it_back_at_once() {
        // Zeros, the last bit of 16, and a device that has not sent a thing.
        for level in [0.0, 3.1e-5, f32::NAN] {
            let mut r = Run::default();
            once(&r.mic(20.0, |_| level), 5.0, &[Muted]);
            once(&r.mic(1.0, |_| 0.002), 0.08, &[]);
        }
        // The quietest room, with the quietest microphone.
        assert_eq!(Run::default().mic(14.0, |t| 1e-4 * (1.0 + random(t))), []);
    }

    #[test]
    fn a_voice_that_goes_quiet_is_not_a_muted_microphone_until_much_later() {
        let mut r = Run::default();
        assert_eq!(r.mic(20.0, |t| speech(t, 0.5, 0.05)), []);
        assert_eq!(r.mic(25.0, |_| 0.0), [], "who listens to a question");
        assert_eq!(r.mic(5.0, |t| speech(t, 0.5, 0.05)), []);
        once(&r.mic(60.0, |_| 0.0), 30.0, &[Muted]);
        once(&r.mic(5.0, |t| speech(t + 0.3, 0.5, 0.05)), 0.08, &[]);
        assert_eq!(r.mic(25.0, |_| 0.0), []);
    }

    #[test]
    fn a_real_voice_is_heard_however_quiet_and_clean_it_is() {
        // Peaks from 0 to -42 dBFS; the pauses with the noise of the tape, or with nothing.
        for peak in [1.0, 0.3, 0.1, 0.0316, 0.008] {
            for gate in [0.0, 0.05] {
                for ms in [16, 50, 80, 100, 130] {
                    let mut r = Run::default();
                    // A person takes time to begin, and stops for longer than the sentences last.
                    let noise = peak * 0.02 * if gate > 0.0 { 0.0 } else { 1.0 };
                    let begins = r.every(ms, 4.0, |_| mic(noise));
                    let speaks = r.every(ms, 11.0, |t| mic(speech(t, peak, gate)));
                    let stops = r.every(ms, 20.0, |_| mic(noise));
                    let again = r.every(ms, 40.0, |t| mic(speech(t, peak, gate)));
                    let all = [begins, speaks, stops, again].concat();
                    assert_eq!(all, [], "{peak} {gate} {ms}");
                }
            }
        }
    }

    #[test]
    fn a_room_without_a_voice_is_told_until_the_first_real_one() {
        let room = |t: f32| 0.003 * (1.0 + random(t));
        let mut r = Run::default();
        once(&r.mic(30.0, room), 15.0, &[NoVoice]);
        // Keys pressed one by one, somebody who bumps into the table, a door.
        let knocks = |t: f32| {
            let key = falling(t % 2.0, 0.5, 0.4);
            let bump = (0..3)
                .map(|i| falling(t % 9.0, 1.0 + i as f32 * 0.06, 0.9))
                .fold(0.0, f32::max);
            room(t).max(key).max(bump)
        };
        assert_eq!(r.mic(18.0, knocks), []);
        let voice = r.mic(11.0, |t| room(t).max(speech(t, 0.2, 0.0)));
        assert!(
            matches!(&voice[..], [(t, s)] if *t < 2.5 && s.is_empty()),
            "{voice:?}"
        );
        assert_eq!(r.mic(300.0, room), [], "it was heard: this is the right one");
        // Another microphone.
        r.every(80, 0.08, |_| Now::default());
        once(&r.mic(20.0, room), 15.0, &[NoVoice]);
    }

    #[test]
    fn a_fan_is_not_a_voice_even_when_it_is_louder_than_one() {
        // From one that is hardly there to -20 dBFS.
        for peak in [0.004, 0.03, 0.1] {
            let fan = |t: f32| peak * (0.55 + 0.45 * random(t));
            let mut r = Run::default();
            once(&r.mic(60.0, fan), 15.0, &[NoVoice]);
            let voice = r.mic(11.0, |t| fan(t).max(speech(t, (peak * 6.0).max(0.1), 0.0)));
            assert!(matches!(&voice[..], [(_, s)] if s.is_empty()), "{peak} {voice:?}");
        }
    }

    #[test]
    fn noise_is_not_a_voice_because_it_was_quieter_a_moment_ago() {
        // Of a cheap microphone, and of a fan beside it.
        for peak in [0.006, 0.1] {
            let noise = |t: f32| peak * (0.7 + 0.3 * random(t));
            let begins = |t: f32| noise(t) * (t / 0.8).min(1.0);
            // It corrects itself for ten seconds, as if somebody spoke too low.
            let corrects = |t: f32| noise(t) * 10f32.powf((t - 10.0).min(0.0) * 0.06);
            // A tenth of a second that comes late, because the computer is busy.
            let late = |t: f32| match t % 5.0 {
                t if t < 0.1 => falling(t, 0.0, peak * 0.8),
                t => noise(t),
            };
            let all: [&dyn Fn(f32) -> f32; 3] = [&begins, &corrects, &late];
            for (i, level) in all.into_iter().enumerate() {
                for ms in [16, 50, 80, 100, 130] {
                    let said = Run::default().every(ms, 40.0, |t| mic(level(t)));
                    assert!(
                        matches!(&said[..], [(_, s)] if s[..] == [NoVoice]),
                        "{peak} {i} {ms}: {said:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_muted_microphone_is_never_also_one_without_a_voice() {
        let mut r = Run::default();
        once(&r.mic(16.0, |_| 0.004), 15.0, &[NoVoice]);
        // Somebody mutes it.
        once(&r.mic(60.0, |_| 0.0), 30.0, &[Muted]);
        once(&r.mic(5.0, |_| 0.004), 0.08, &[NoVoice]);
    }

    #[test]
    fn a_message_is_not_a_video() {
        let mut r = Run::default();
        assert_eq!(r.system(20.0, |t| falling(t % 3.0, 1.0, 0.5)), [], "short ones");
        // The longest, one after the other: loud until its end, and then the meter still has to fall.
        let alert = |t: f32| match t % 3.4 {
            t if t < 2.2 => 0.5,
            t => falling(t, 2.2, 0.5),
        };
        assert_eq!(r.system(20.0, alert), []);
        // A program that only keeps the device open.
        assert_eq!(r.system(60.0, |t| 5e-4 * random(t)), []);
    }

    #[test]
    fn what_plays_is_told_while_it_plays_and_does_not_blink() {
        let music = |t: f32| 0.05 + 0.4 * random(t);
        let mut r = Run::default();
        once(&r.system(10.0, music), 3.0, &[Playing]);
        // A video lesson: sentences, with silence between them.
        let lesson = |t: f32| if t % 7.0 < 4.0 { 0.0 } else { music(t) };
        assert_eq!(r.system(70.0, lesson), []);
        once(&r.system(60.0, |_| 0.0), 5.0, &[]);
        once(&r.system(20.0, |t| speech(t, 0.7, 0.0)), 3.0, &[Playing]);
        // Its sound is recorded from now on.
        once(&r.every(80, 1.0, |_| mic(0.3)), 0.08, &[]);
        once(&r.system(4.0, music), 3.0, &[Playing]);
    }

    /// A small picture of a camera, by the brightness of each point, 0..1 of the width and of the height.
    fn picture(at: impl Fn(f32, f32) -> [f32; 3]) -> CameraPicture {
        let (width, height) = (640, 360);
        let rgba = (0..width * height)
            .flat_map(|i| {
                let [r, g, b] = at((i % width) as f32 / 640.0, (i / width) as f32 / 360.0);
                [r as u8, g as u8, b as u8, 255]
            })
            .collect();
        CameraPicture {
            width,
            height,
            rgba,
            number: 1,
        }
    }
    /// The noise of a sensor around `mean`, and a point in a thousand that is always lit.
    fn sensor(x: f32, y: f32, mean: f32, noise: f32) -> f32 {
        let n = random(x * 7.0 + y * 531.0);
        mean + noise * (n - 0.5) + if n > 0.999 { 90.0 } else { 0.0 }
    }
    /// `high` is the part of the height that it takes: 0.4 at arm's length.
    fn face(x: f32, y: f32, high: f32) -> bool {
        (x - 0.5).powi(2) * 3.2 + (y - 0.45).powi(2) < (high / 2.0).powi(2)
    }

    #[test]
    fn a_covered_camera_is_told_and_a_dark_room_is_not() {
        let covered = picture(|x, y| [sensor(x, y, 12.0, 12.0); 3]);
        // A cheap one, which raises everything to see something.
        let grains = picture(|x, y| [0.1, 0.4, 0.7].map(|c| sensor(x, y + c, 14.0, 60.0)));
        for black in [
            &covered,
            &grains,
            &picture(|_, _| [0.0; 3]),
            &CameraPicture::default(),
        ] {
            once(&Run::default().camera(20.0, black), 3.0, &[Dark]);
        }
        // Only the screen lights the face, in blue. Near, and more than a metre away.
        let night = |high: f32| {
            picture(move |x, y| {
                let v = sensor(x, y, 8.0, 12.0);
                if face(x, y, high) {
                    [v, v + 14.0, v + 34.0]
                } else {
                    [v; 3]
                }
            })
        };
        // Nearer than a camera should be, in black.
        let shirt = picture(|x, y| {
            if y < 0.1 {
                [90.0; 3]
            } else {
                [sensor(x, y, 10.0, 12.0); 3]
            }
        });
        // Somebody far away, in a room with the lights off and a window.
        let window = picture(|x, y| {
            if x > 0.85 && y < 0.5 {
                [200.0; 3]
            } else {
                [sensor(x, y, 6.0, 12.0); 3]
            }
        });
        for (what, p) in [
            ("night", &night(0.4)),
            ("far", &night(0.2)),
            ("shirt", &shirt),
            ("window", &window),
        ] {
            let mut r = Run::default();
            assert_eq!(r.camera(20.0, p), [], "{what}");
            // The cover opens.
            once(&r.camera(20.0, &covered), 3.0, &[Dark]);
            once(&r.camera(20.0, p), 0.08, &[]);
        }
    }

    #[test]
    fn a_camera_that_opens_in_the_dark_is_waited_for_and_the_limit_does_not_blink() {
        let of = |lit: f32| picture(|_, y| if y < lit { [60.0; 3] } else { [4.0; 3] });
        let mut r = Run::default();
        assert_eq!(r.camera(2.5, &of(0.0)), []);
        assert_eq!(r.camera(5.0, &of(0.5)), []);
        once(&r.camera(5.0, &of(0.005)), 3.0, &[Dark]);
        assert_eq!(r.camera(5.0, &of(0.0125)), [], "hardly more light");
        once(&r.camera(5.0, &of(0.1)), 0.08, &[]);
        assert_eq!(r.camera(5.0, &of(0.0125)), [], "hardly less");
    }

    #[test]
    fn it_does_not_matter_how_often_it_looks() {
        let room = |t: f32| 0.004 * (1.0 + random(t));
        for ms in [5, 16, 33, 100, 200] {
            let see = |t: f32| Now {
                mic: Some(room(t)),
                system: Some(0.2),
                camera: None,
            };
            let mut r = Run::default();
            let said = r.every(ms, 20.0, see);
            let near = |i: usize, at: f32| (said[i].0 - at).abs() < 0.5;
            assert!(said.len() == 2 && near(0, 3.0) && near(1, 15.0), "{ms}: {said:?}");
            assert_eq!(said[1].1, [NoVoice, Playing]);
        }
        // Who comes back after a minute knows only of now.
        let mut r = Run::default();
        assert_eq!(r.every(60_000, 240.0, |_| mic(0.0)), []);
        assert!(!r.every(60_000, 1200.0, |_| mic(0.0)).is_empty());
        // And nothing breaks when the time stops.
        assert_eq!(r.watch.see(0, mic(0.0)), [Muted]);
    }

    #[test]
    fn what_is_off_is_forgotten() {
        let mut r = Run::default();
        let black = picture(|_, _| [0.0; 3]);
        let all = Now {
            mic: Some(0.0),
            system: Some(0.5),
            camera: Some(&black),
        };
        r.every(80, 10.0, |_| all);
        assert_eq!(r.said, [Muted, Playing, Dark]);
        once(&r.every(80, 1.0, |_| Now::default()), 0.08, &[]);
        assert_eq!(r.every(80, 2.0, |_| all), [], "from the beginning again");
    }
}
