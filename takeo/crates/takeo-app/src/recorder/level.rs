//! The microphone's level before recording: people see that the right one is listening, and that it is not muted.
//! While recording, the level comes from the recording itself.

use crate::platform::Meter;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, SizedSample};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use takeo_capture::DeviceInfo;

struct Mic {
    level: Arc<AtomicU32>,
    /// Closing it ends the thread that owns the stream.
    _stop: Sender<()>,
}
impl Meter for Mic {
    fn level(&self) -> f32 {
        f32::from_bits(self.level.load(Relaxed))
    }
}

/// `None` when the device cannot be opened: the recording itself will say why.
pub fn listen(mic: &DeviceInfo) -> Option<Box<dyn Meter>> {
    let (stop, stopped) = channel::<()>();
    let level = Arc::new(AtomicU32::new(0));
    let (mic, out) = (mic.clone(), level.clone());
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
    Some(Box::new(Mic { level, _stop: stop }))
}

fn open(mic: &DeviceInfo, level: Arc<AtomicU32>) -> Result<cpal::Stream, cpal::Error> {
    let host = cpal::default_host();
    let mut devices = host.input_devices()?;
    let same = |d: &cpal::Device| {
        d.id().is_ok_and(|i| i.id() == mic.id) || d.description().is_ok_and(|x| x.name() == mic.name)
    };
    let device = devices
        .find(same)
        .or_else(|| mic.default.then(|| host.default_input_device()).flatten())
        .ok_or_else(|| cpal::Error::with_message(cpal::ErrorKind::DeviceNotAvailable, mic.name.clone()))?;
    let cfg = device.default_input_config()?;
    let stream = match cfg.sample_format() {
        SampleFormat::F32 => build::<f32>(&device, &cfg, level, |v| v.abs()),
        SampleFormat::I16 => build::<i16>(&device, &cfg, level, |v| f32::from(v).abs() / 32768.0),
        SampleFormat::I32 => build::<i32>(&device, &cfg, level, |v| (v as f32).abs() / 2_147_483_648.0),
        SampleFormat::U16 => build::<u16>(&device, &cfg, level, |v| (f32::from(v) - 32768.0).abs() / 32768.0),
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
    level: Arc<AtomicU32>,
    peak: fn(T) -> f32,
) -> Result<cpal::Stream, cpal::Error> {
    let stopped = level.clone();
    d.build_input_stream::<T, _, _>(
        c.config(),
        move |data, _| {
            let now = data.iter().fold(0f32, |m, v| m.max(peak(*v))).min(1.0);
            // Falls slowly, so that it can be read at the rate of the interface.
            let shown = f32::from_bits(level.load(Relaxed)) * 0.88;
            level.store(now.max(shown).to_bits(), Relaxed);
        },
        move |e| {
            tracing::debug!("microphone level: {e}");
            stopped.store(0, Relaxed);
        },
        None,
    )
}
