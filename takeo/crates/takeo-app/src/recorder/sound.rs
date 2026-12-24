//! A few seconds of sound that exist only in memory: what the microphone heard, to be played back, and the chime that
//! shows whether the sound of the computer arrives.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Error, ErrorKind, FromSample, SizedSample};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use takeo_media::resample::Resampler;

/// One channel.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sound {
    pub rate: u32,
    pub samples: Vec<f32>,
}
impl Sound {
    pub fn lasts(&self) -> Duration {
        Duration::from_secs_f64(self.samples.len() as f64 / f64::from(self.rate.max(1)))
    }
    /// Louder than an empty room, and for longer than a knock on the table.
    pub fn has_voice(&self) -> bool {
        // -40 dB.
        let loud = self.samples.iter().filter(|v| v.abs() > 0.01).count();
        loud * 50 > self.samples.len()
    }
    /// The same sound for a device that works at another rate.
    fn at(&self, rate: u32) -> Vec<f32> {
        let mut out = vec![];
        let mut r = Resampler::new(self.rate, rate, 1);
        r.push(&self.samples, &mut out);
        r.finish(&mut out);
        out
    }
}

/// Two soft notes, a fifth apart, that die away like a bell.
pub fn chime() -> Sound {
    const RATE: u32 = 48_000;
    const LASTS: f32 = 1.6;
    let note = |t: f32, hz: f32| {
        if t < 0.0 {
            return 0.0;
        }
        let wave = |k: f32| (std::f32::consts::TAU * hz * k * t).sin();
        let rise = 1.0 - (-t * 400.0).exp();
        rise * (-t * 4.0).exp() * (wave(1.0) + 0.25 * wave(2.0))
    };
    let samples = (0..(RATE as f32 * LASTS) as u32).map(|i| {
        let t = i as f32 / RATE as f32;
        let fade = ((LASTS - t) / 0.2).min(1.0);
        0.25 * fade * (note(t, 659.26) + note(t - 0.18, 987.77))
    });
    Sound {
        rate: RATE,
        samples: samples.collect(),
    }
}

/// Plays until the end, or until `stop`, and only then returns: the stream needs a thread of its own, because on Windows
/// the audio wants COM in another mode than the one of the interface.
pub fn play(sound: &Sound, stop: &dyn Fn() -> bool) -> Result<(), Error> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or_else(|| Error::with_message(ErrorKind::DeviceNotAvailable, "no output"))?;
    let config = device.default_output_config()?;
    let format = config.sample_format();
    let config = config.config();
    let samples = sound.at(config.sample_rate);
    let (end, ended) = channel();
    use cpal::SampleFormat as F;
    let stream = match format {
        F::F32 => card::<f32>(&device, config, samples, end),
        F::F64 => card::<f64>(&device, config, samples, end),
        F::I16 => card::<i16>(&device, config, samples, end),
        F::U16 => card::<u16>(&device, config, samples, end),
        F::I24 => card::<cpal::I24>(&device, config, samples, end),
        F::I32 => card::<i32>(&device, config, samples, end),
        F::U32 => card::<u32>(&device, config, samples, end),
        F::I8 => card::<i8>(&device, config, samples, end),
        F::U8 => card::<u8>(&device, config, samples, end),
        f => Err(Error::with_message(ErrorKind::UnsupportedConfig, f.to_string())),
    }?;
    stream.play()?;
    // A device may accept the sound and never ask for it.
    let limit = Instant::now() + sound.lasts() + Duration::from_secs(3);
    while !stop() && Instant::now() < limit {
        match ended.recv_timeout(Duration::from_millis(20)) {
            Ok(Ok(())) => {
                // The end is still on its way to the speakers.
                std::thread::sleep(Duration::from_millis(200));
                return Ok(());
            }
            Ok(Err(e)) => return Err(e),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    Ok(())
}
fn card<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    samples: Vec<f32>,
    end: Sender<Result<(), Error>>,
) -> Result<cpal::Stream, Error> {
    let channels = usize::from(config.channels);
    let mut from = samples.into_iter();
    let broken = end.clone();
    device.build_output_stream(
        config,
        move |out: &mut [T], _: &cpal::OutputCallbackInfo| {
            fill(out, channels, &mut from);
            if from.len() == 0 {
                let _ = end.send(Ok(()));
            }
        },
        move |e| {
            use ErrorKind::*;
            // The others are only news: the stream goes on.
            if !matches!(e.kind(), DeviceChanged | RealtimeDenied | Xrun) {
                let _ = broken.send(Err(e));
            }
        },
        None,
    )
}
/// The left and the right say the same, the other speakers stay quiet, and so does everything after the end.
fn fill<T: SizedSample + FromSample<f32>>(
    out: &mut [T],
    channels: usize,
    from: &mut impl Iterator<Item = f32>,
) {
    for frame in out.chunks_mut(channels.max(1)) {
        let v = T::from_sample(from.next().unwrap_or(0.0));
        for (i, o) in frame.iter_mut().enumerate() {
            *o = if i < 2 { v } else { T::EQUILIBRIUM };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, seconds: f32, loud: f32) -> Sound {
        let samples = (0..(rate as f32 * seconds) as u32)
            .map(|i| loud * (std::f32::consts::TAU * 220.0 * i as f32 / rate as f32).sin());
        Sound {
            rate,
            samples: samples.collect(),
        }
    }

    #[test]
    fn a_voice_is_not_a_room_nor_a_knock() {
        assert!(tone(48_000, 4.0, 0.1).has_voice());
        // One word in four seconds of a quiet room.
        let mut word = tone(16_000, 4.0, 0.002);
        word.samples[8_000..12_000].copy_from_slice(&tone(16_000, 0.25, 0.05).samples);
        assert!(word.has_voice());
        assert!(!tone(48_000, 4.0, 0.002).has_voice());
        let mut knock = tone(48_000, 4.0, 0.0);
        knock.samples[90_000..91_000].fill(0.9);
        assert!(!knock.has_voice());
        assert!(!Sound::default().has_voice());
    }
    #[test]
    fn the_same_sound_at_another_rate_lasts_the_same() {
        let s = tone(44_100, 1.0, 0.5);
        for rate in [8_000, 44_100, 48_000, 96_000] {
            let other = Sound {
                rate,
                samples: s.at(rate),
            };
            let d = other.lasts().as_secs_f32() - 1.0;
            assert!(d.abs() < 0.001, "{rate}: {d}");
            let peak = other.samples.iter().fold(0f32, |m, v| m.max(v.abs()));
            assert!((peak - 0.5).abs() < 0.03, "{rate}: {peak}");
        }
    }
    #[test]
    fn every_kind_of_speakers_gets_it_right() {
        let play = |channels: usize| {
            let mut out = vec![9.0f32; channels * 3];
            fill(&mut out, channels, &mut [0.5, -0.25].into_iter());
            out
        };
        assert_eq!(play(1), [0.5, -0.25, 0.0]);
        assert_eq!(play(2), [0.5, 0.5, -0.25, -0.25, 0.0, 0.0]);
        assert_eq!(
            play(4),
            [0.5, 0.5, 0.0, 0.0, -0.25, -0.25, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]
        );
        // Silence is not zero in every format.
        let mut out = [1u8; 4];
        fill(&mut out, 2, &mut [1.0].into_iter());
        assert_eq!(out, [255, 255, 128, 128]);
    }
    #[test]
    fn the_chime_is_heard_and_does_not_click() {
        let c = chime();
        let peak = c.samples.iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!((0.2..0.6).contains(&peak), "{peak}");
        assert!(c.samples[0].abs() < 0.001 && c.samples.last().unwrap().abs() < 0.001);
        let jump = c.samples.windows(2).map(|w| (w[1] - w[0]).abs());
        assert!(jump.fold(0f32, f32::max) < 0.1);
        assert!(c.has_voice());
    }
}
