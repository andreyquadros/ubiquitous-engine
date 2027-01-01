//! The microphone before recording: people see that the right one is listening, and that it is not muted, and can hear
//! themselves. While recording, the level comes from the recording itself.

use super::sound::Sound;
use crate::platform::Meter;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use parking_lot::Mutex;
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use takeo_capture::DeviceInfo;

/// What the stream leaves for the others.
#[derive(Default)]
struct Ear {
    /// The loudest of the last moments, and when it was heard.
    peak: Mutex<Option<(f32, Instant)>>,
    /// Only while somebody asked to hear it, and only here.
    kept: Mutex<Option<Sound>>,
}
/// Nobody asks for more than this.
const MOST: Duration = Duration::from_secs(10);
impl Ear {
    /// Sound comes in pieces, and one may be late: a steady one would flicker if it fell between them.
    const HOLD: Duration = Duration::from_millis(50);

    /// Falls slowly, so that it can be read at the rate of the interface, and with the time: Bluetooth sends a few large
    /// pieces, and a key pressed once would seem to last as long as a word.
    fn level(&self, now: Instant) -> f32 {
        self.peak.lock().map_or(0.0, |(v, from)| {
            let falling = now.saturating_duration_since(from).saturating_sub(Self::HOLD);
            v * 0.88f32.powf(falling.as_secs_f32() * 100.0)
        })
    }
    fn hear<T: Copy>(&self, data: &[T], channels: usize, rate: u32, now: Instant)
    where
        f32: FromSample<T>,
    {
        let samples = || data.iter().map(|v| f32::from_sample_(*v));
        let loudest = samples().fold(0f32, |m, v| m.max(v.abs())).min(1.0);
        // What is quieter counts when the level has fallen that far.
        if loudest >= self.level(now) {
            *self.peak.lock() = Some((loudest, now));
        }
        if let Some(k) = &mut *self.kept.lock() {
            k.rate = rate;
            if k.lasts() < MOST {
                // An interface with many inputs has the microphone in one of them: it is not divided by all.
                let share = channels.clamp(1, 2) as f32;
                let mut all = samples();
                k.samples.extend(
                    data.chunks(channels.max(1))
                        .map(|c| (all.by_ref().take(c.len()).sum::<f32>() / share).clamp(-1.0, 1.0)),
                );
            }
        }
    }
}
struct Mic {
    ear: Arc<Ear>,
    /// Closing it ends the thread that owns the stream.
    _stop: Sender<()>,
}
impl Meter for Mic {
    fn level(&self) -> f32 {
        self.ear.level(Instant::now())
    }
    fn keep(&self) {
        *self.ear.kept.lock() = Some(Sound::default());
    }
    fn take(&self, lasts: Duration) -> Option<Sound> {
        let mut k = self.ear.kept.lock();
        k.take_if(|k| k.lasts() >= lasts)
    }
}

/// `None` when the device cannot be opened: the recording itself will say why.
pub fn listen(mic: &DeviceInfo) -> Option<Box<dyn Meter>> {
    let (stop, stopped) = channel::<()>();
    let ear = Arc::new(Ear::default());
    let (mic, out) = (mic.clone(), ear.clone());
    // A thread of its own: on Windows the audio wants COM in another mode than the one of the interface.
    std::thread::Builder::new()
        .name("takeo-mic-level".into())
        .spawn(move || match open(&mic, out) {
            Ok(stream) => {
                let _ = stopped.recv();
                drop(stream);
            }
            Err(e) => tracing::debug!("microphone level: {e}"),
        })
        .ok()?;
    Some(Box::new(Mic { ear, _stop: stop }))
}

fn open(mic: &DeviceInfo, ear: Arc<Ear>) -> Result<cpal::Stream, cpal::Error> {
    let host = cpal::default_host();
    let all: Vec<_> = host.input_devices()?.collect();
    let named = |d: &&cpal::Device| d.description().is_ok_and(|x| x.name() == mic.name);
    let device = all
        .iter()
        .find(|d| d.id().is_ok_and(|i| i.id() == mic.id))
        // Two equal microphones have the same name: it only counts when none has the identifier.
        .or_else(|| all.iter().find(named))
        .cloned()
        .or_else(|| mic.default.then(|| host.default_input_device()).flatten())
        .ok_or_else(|| cpal::Error::with_message(cpal::ErrorKind::DeviceNotAvailable, mic.name.clone()))?;
    let cfg = device.default_input_config()?;
    let stream = match cfg.sample_format() {
        SampleFormat::F32 => build::<f32>(&device, &cfg, ear),
        SampleFormat::I16 => build::<i16>(&device, &cfg, ear),
        SampleFormat::I24 => build::<cpal::I24>(&device, &cfg, ear),
        SampleFormat::I32 => build::<i32>(&device, &cfg, ear),
        SampleFormat::U16 => build::<u16>(&device, &cfg, ear),
        SampleFormat::U8 => build::<u8>(&device, &cfg, ear),
        f => Err(cpal::Error::with_message(
            cpal::ErrorKind::UnsupportedConfig,
            f.to_string(),
        )),
    }?;
    stream.play()?;
    Ok(stream)
}
fn build<T: SizedSample + 'static>(
    d: &cpal::Device,
    c: &cpal::SupportedStreamConfig,
    ear: Arc<Ear>,
) -> Result<cpal::Stream, cpal::Error>
where
    f32: FromSample<T>,
{
    let stopped = ear.clone();
    let (channels, rate) = (usize::from(c.channels()), c.sample_rate());
    d.build_input_stream::<T, _, _>(
        c.config(),
        move |data, _| ear.hear(data, channels, rate, Instant::now()),
        move |e| {
            tracing::debug!("microphone level: {e}");
            *stopped.peak.lock() = None;
        },
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_was_asked_for_is_kept() {
        let ear = Arc::new(Ear::default());
        let mic = Mic {
            ear: ear.clone(),
            _stop: channel().0,
        };
        let second = |v: f32| ear.hear(&vec![v; 16_000], 2, 8_000, Instant::now());
        second(0.5);
        assert_eq!(mic.take(Duration::ZERO), None);
        mic.keep();
        second(0.25);
        assert_eq!(mic.take(Duration::from_secs(2)), None);
        second(-0.25);
        let s = mic.take(Duration::from_secs(2)).unwrap();
        assert_eq!((s.rate, s.samples.len()), (8_000, 16_000));
        assert_eq!((s.samples[0], s.samples[15_999]), (0.25, -0.25));
        // It belongs to whoever took it, and nothing else is kept.
        second(0.1);
        assert_eq!(mic.take(Duration::ZERO), None);
        // Nobody took it: it does not grow forever.
        mic.keep();
        (0..30).for_each(|_| second(0.1));
        assert_eq!(mic.take(Duration::ZERO).unwrap().lasts(), MOST);
    }
    #[test]
    fn the_level_falls_with_the_time_and_not_with_the_pieces() {
        let from = Instant::now();
        let at = |ms: usize| from + Duration::from_millis(ms as u64);
        // A key, and then nothing: a device that sends a hundred pieces a second, and one that sends five.
        for every in [10, 20, 200] {
            let ear = Ear::default();
            ear.hear(&[0.5f32; 8], 1, 8_000, at(0));
            assert_eq!(ear.level(at(0)), 0.5);
            for ms in (every..=400).step_by(every) {
                ear.hear(&[0f32; 8], 1, 8_000, at(ms));
            }
            let (soon, later) = (ear.level(at(100)), ear.level(at(400)));
            assert!(
                (0.25..0.3).contains(&soon) && later < 0.01,
                "{every}: {soon} {later}"
            );
        }
        // Another sound counts as soon as it is louder than what is left of the last one.
        let ear = Ear::default();
        for (ms, v, level) in [(0, 0.5, 0.5), (60, 0.1, 0.44), (300, 0.1, 0.1), (310, 0.3, 0.3)] {
            ear.hear(&[v; 8], 1, 8_000, at(ms));
            assert!(
                (ear.level(at(ms)) - level).abs() < 0.001,
                "{ms}: {}",
                ear.level(at(ms))
            );
        }
    }
    #[test]
    fn a_voice_in_one_input_of_many_is_heard() {
        let ear = Ear::default();
        *ear.kept.lock() = Some(Sound::default());
        let mut data = vec![0i16; 8 * 100];
        data.iter_mut().skip(2).step_by(8).for_each(|v| *v = 8_192);
        let now = Instant::now();
        ear.hear(&data, 8, 48_000, now);
        let s = ear.kept.lock().take().unwrap();
        assert_eq!((s.samples.len(), s.samples[0]), (100, 0.125));
        assert_eq!(ear.level(now), 0.25);
        // Silence is not zero in every format.
        let ear = Ear::default();
        ear.hear(&[128u8; 64], 1, 8_000, now);
        assert_eq!(ear.level(now), 0.0);
    }
}
