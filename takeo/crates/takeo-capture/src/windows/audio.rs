//! Microphone and system sound through WASAPI.

use super::rules::Drift;
use crate::common::{Feed, Health, Peak, RATE};
use crate::*;
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use takeo_media::os::sys::{self, err, qpc_hns, Ctx, ThreadCtx, HNS};
use windows::core::{w, Interface, HSTRING};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::E_ACCESSDENIED;
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::Multimedia::WAVE_FORMAT_IEEE_FLOAT;
use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::VT_LPWSTR;

const CHANNELS: usize = 2;
/// Packets may arrive this late (ns). Silence is only made up behind it, or it would take the place of real sound.
const LATE: i64 = 200_000_000;

#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    /// Everything the computer plays.
    System,
    /// `None` follows the default one.
    Microphone(Option<String>),
}

fn device_id(d: &IMMDevice) -> windows::core::Result<String> {
    // SAFETY: the string is allocated for us and freed once, after it is copied.
    unsafe {
        let p = d.GetId()?;
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        Ok(s)
    }
}
fn enumerator() -> sys::Result<IMMDeviceEnumerator> {
    // SAFETY: creates an owned object on a thread with COM.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.ctx("MMDeviceEnumerator")
}

pub fn microphones() -> sys::Result<Vec<DeviceInfo>> {
    let _rt = sys::Runtime::new()?;
    let en = enumerator()?;
    // SAFETY: getters that return owned objects. The string of the variant is only read when its type says that it
    // is one, and belongs to the variant, which outlives the copy.
    unsafe {
        let default = en
            .GetDefaultAudioEndpoint(eCapture, eConsole)
            .and_then(|d| device_id(&d))
            .ok();
        let list = en.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
        let mut v = vec![];
        for i in 0..list.GetCount()? {
            // One that is being unplugged must not hide the others.
            let Ok(d) = list.Item(i) else { continue };
            let Ok(id) = device_id(&d) else { continue };
            let name = d
                .OpenPropertyStore(STGM_READ)
                .and_then(|s| s.GetValue(&PKEY_Device_FriendlyName))
                .ok()
                .and_then(|p| {
                    let u = &p.Anonymous.Anonymous;
                    let text = u.vt == VT_LPWSTR && !u.Anonymous.pwszVal.is_null();
                    text.then(|| u.Anonymous.pwszVal.to_string().ok()).flatten()
                });
            v.push(DeviceInfo {
                default: default.as_ref() == Some(&id),
                name: name.unwrap_or_else(|| format!("Microfone {}", i + 1)),
                id,
            });
        }
        v.sort_by_key(|d| !d.default);
        Ok(v)
    }
}

struct Client {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    id: String,
}
impl Client {
    fn open(input: &Input) -> sys::Result<Self> {
        let en = enumerator()?;
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_IEEE_FLOAT as u16,
            nChannels: CHANNELS as u16,
            nSamplesPerSec: RATE,
            nAvgBytesPerSec: RATE * CHANNELS as u32 * 4,
            nBlockAlign: (CHANNELS * 4) as u16,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        // The system converts whatever the device has (96 kHz, 7.1, a headset in mono) to this format.
        let mut flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        if *input == Input::System {
            flags |= AUDCLNT_STREAMFLAGS_LOOPBACK;
        }
        // SAFETY: the format outlives the call that reads it, and the objects are owned by smart pointers.
        unsafe {
            let device = match input {
                Input::System => en
                    .GetDefaultAudioEndpoint(eRender, eConsole)
                    .ctx("nenhuma saída de som")?,
                Input::Microphone(None) => en
                    .GetDefaultAudioEndpoint(eCapture, eConsole)
                    .ctx("nenhum microfone")?,
                Input::Microphone(Some(id)) => en
                    .GetDevice(&HSTRING::from(id.as_str()))
                    .ctx("microfone não encontrado")?,
            };
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None).ctx("IMMDevice::Activate")?;
            // A second of memory, so that a computer under load loses nothing.
            client
                .Initialize(AUDCLNT_SHAREMODE_SHARED, flags, HNS, 0, &format, None)
                .ctx("IAudioClient::Initialize")?;
            let capture: IAudioCaptureClient = client.GetService().ctx("IAudioCaptureClient")?;
            client.Start().ctx("IAudioClient::Start")?;
            Ok(Self {
                client,
                capture,
                id: device_id(&device)?,
            })
        }
    }
    /// Hands over what arrived: the samples, or none when the packet is silence, how many, and the time of the first
    /// (100 ns units).
    fn drain(&self, mut f: impl FnMut(Option<&[f32]>, usize, i64)) -> sys::Result<()> {
        // SAFETY: between `GetBuffer` and `ReleaseBuffer` the pointer is valid for `n` frames of the format asked
        // for in `open`, aligned for f32 because it holds them. The slice ends with the call of `f`.
        unsafe {
            while self.capture.GetNextPacketSize().ctx("GetNextPacketSize")? > 0 {
                let (mut p, mut n, mut flags, mut time) = (std::ptr::null_mut(), 0, 0, 0);
                self.capture
                    .GetBuffer(&mut p, &mut n, &mut flags, None, Some(&mut time))
                    .ctx("GetBuffer")?;
                // An empty buffer is a success, and there is nothing to give back.
                if n == 0 {
                    break;
                }
                let has = |f: _AUDCLNT_BUFFERFLAGS| flags & f.0 as u32 != 0;
                let frames = n as usize;
                let nominal = qpc_hns() - frames as i64 * HNS / RATE as i64;
                let time = if has(AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR) || time == 0 {
                    nominal
                } else {
                    // Already in 100 ns units, unlike the counter itself.
                    time as i64
                };
                let silent = has(AUDCLNT_BUFFERFLAGS_SILENT) || p.is_null();
                let data = (!silent).then(|| std::slice::from_raw_parts(p as *const f32, frames * CHANNELS));
                f(data, frames, time);
                self.capture.ReleaseBuffer(n).ctx("ReleaseBuffer")?;
            }
        }
        Ok(())
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        // SAFETY: no arguments.
        let _ = unsafe { self.client.Stop() };
    }
}

pub struct Capture {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}
impl Capture {
    /// Fails when the device cannot be opened now. If it goes away later it is a warning, and it is opened again.
    pub fn start(input: Input, feed: Feed, health: Arc<Health>) -> Result<Self> {
        let mic = input != Input::System;
        let first = input.clone();
        Self::spawn(
            if mic { "takeo-mic" } else { "takeo-system" },
            move || Client::open(&first),
            move |c, stop| run(input, c, &feed, &health, stop),
        )
        .map_err(|e| match e.hr {
            E_ACCESSDENIED if mic => CaptureError::Permission(Permission::Microphone),
            // Most of these errors do not say what they are about.
            _ if mic => CaptureError::Device(format!("microfone: {e}")),
            _ => CaptureError::Device(e.to_string()),
        })
    }
    /// `open` and then `run` on a thread of its own, until it is dropped.
    fn spawn<T>(
        name: &str,
        open: impl FnOnce() -> sys::Result<T> + Send + 'static,
        run: impl FnOnce(T, &AtomicBool) + Send + 'static,
    ) -> sys::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let stopping = stop.clone();
        let thread = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                let _com = ThreadCtx::enter(w!("Pro Audio"));
                match open() {
                    Ok(device) => {
                        let _ = tx.send(Ok(()));
                        run(device, &stopping);
                    }
                    Err(e) => {
                        let _ = tx.send(Err(e));
                    }
                }
            })
            .map_err(|e| err(e.to_string()))?;
        let me = Self {
            stop,
            thread: Some(thread),
        };
        rx.recv_timeout(Duration::from_secs(10))
            .unwrap_or_else(|_| Err(err("o áudio não responde")))?;
        Ok(me)
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Release);
        if let Some(t) = self.thread.take() {
            super::join_for(t, Duration::from_secs(3), "audio");
        }
    }
}

/// The meter of an output, or the one of each program that plays there, which does not know its volume.
struct Meters(Vec<(IAudioMeterInformation, Option<ISimpleAudioVolume>)>);
impl Meters {
    fn open(ourselves: bool) -> sys::Result<Self> {
        // SAFETY: getters that return owned objects or plain values.
        unsafe {
            let output = enumerator()?
                .GetDefaultAudioEndpoint(eRender, eConsole)
                .ctx("nenhuma saída de som")?;
            if ourselves {
                let all = output.Activate(CLSCTX_ALL, None).ctx("IMMDevice::Activate")?;
                return Ok(Self(vec![(all, None)]));
            }
            let programs: IAudioSessionManager2 =
                output.Activate(CLSCTX_ALL, None).ctx("IMMDevice::Activate")?;
            let list = programs.GetSessionEnumerator()?;
            let mut meters = vec![];
            for i in 0..list.GetCount()? {
                let Ok(program) = list.GetSession(i) else { continue };
                let who = program
                    .cast::<IAudioSessionControl2>()
                    .and_then(|p| p.GetProcessId());
                if who.is_ok_and(|id| id == std::process::id()) {
                    continue;
                }
                if let (Ok(meter), Ok(volume)) = (program.cast(), program.cast()) {
                    meters.push((meter, Some(volume)));
                }
            }
            Ok(Self(meters))
        }
    }
    /// An output that is gone is silent.
    fn peak(&self) -> f32 {
        // SAFETY: getters.
        let volume = |v: &ISimpleAudioVolume| unsafe {
            match v.GetMute() {
                Ok(mute) if mute.as_bool() => 0.0,
                _ => v.GetMasterVolume().unwrap_or(1.0),
            }
        };
        let one = |(meter, program): &(IAudioMeterInformation, Option<ISimpleAudioVolume>)| {
            // SAFETY: a getter.
            let loud = unsafe { meter.GetPeakValue() }.unwrap_or(0.0);
            loud * program.as_ref().map_or(1.0, volume)
        };
        self.0.iter().map(one).fold(0.0, f32::max)
    }
}

/// How loud the computer is, from its meters: nothing is captured. What we play ourselves is not always of interest.
pub fn listen(ourselves: bool) -> Result<(Peak, Capture)> {
    let open = move || Meters::open(ourselves);
    let peak = Peak::default();
    let shown = peak.clone();
    let meter = Capture::spawn("takeo-level", open, move |mut meters, stop| {
        let mut checked = Instant::now();
        while !stop.load(Acquire) {
            shown.push(meters.peak());
            // Headphones plugged in, or a program that opens now: the sound is there from now on.
            if checked.elapsed() > Duration::from_secs(1) {
                checked = Instant::now();
                if let Ok(m) = open() {
                    meters = m;
                }
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    });
    let meter = meter.map_err(|e| CaptureError::Device(e.to_string()))?;
    Ok((peak, meter))
}

fn run(input: Input, first: Client, feed: &Feed, health: &Health, stop: &AtomicBool) {
    let zeros = vec![0f32; RATE as usize / 100 * CHANNELS];
    let (what, flow) = match input {
        Input::System => ("o som do computador", eRender),
        Input::Microphone(_) => ("o microfone", eCapture),
    };
    let follows = !matches!(input, Input::Microphone(Some(_)));
    let mut client = Some(first);
    let mut drift = Drift::default();
    let (mut retry, mut check) = (Instant::now(), Instant::now());
    let mut buf: Vec<f32> = vec![];
    loop {
        // Read before the last look, so that what was captured until the stop is not lost.
        let stopping = stop.load(Acquire);
        if let Some(c) = &client {
            let r = c.drain(|data, frames, time| {
                let (at, nudge) = drift.place(time * 100, frames);
                buf.clear();
                match data {
                    Some(d) => buf.extend_from_slice(d),
                    None => buf.resize(frames * CHANNELS, 0.0),
                }
                if nudge < 0 {
                    buf.truncate((frames - 1) * CHANNELS);
                } else if nudge > 0 {
                    buf.extend_from_within((frames - 1) * CHANNELS..);
                }
                feed.push(at, &buf);
            });
            if let Err(e) = r {
                // Unplugged, disabled, or its format was changed in the control panel.
                tracing::warn!("{what}: {e}");
                health.warn(format!("{what} foi desconectado durante a gravação"));
                client = None;
                retry = Instant::now();
            }
        } else if retry.elapsed() > Duration::from_millis(300) {
            retry = Instant::now();
            client = Client::open(&input)
                .or_else(|e| match input {
                    // Better the voice through another microphone than no voice.
                    Input::Microphone(Some(_)) => Client::open(&Input::Microphone(None)),
                    _ => Err(e),
                })
                .inspect(|c| drop(feed.works(&c.id)))
                .ok();
        }
        if stopping {
            return;
        }
        // Headphones plugged in: the old device still answers, but nothing plays there any more.
        if follows && check.elapsed() > Duration::from_secs(1) {
            check = Instant::now();
            // SAFETY: a getter that returns an owned object.
            let now = enumerator()
                .ok()
                .and_then(|e| unsafe { e.GetDefaultAudioEndpoint(flow, eConsole) }.ok())
                .and_then(|d| device_id(&d).ok());
            if let (Some(c), Some(now)) = (&client, now) {
                if now != c.id {
                    if let Ok(c) = Client::open(&input) {
                        let _ = feed.works(&c.id);
                        client = Some(c);
                    }
                }
            }
        }
        // The system sends nothing while nothing plays; without this the meter would stay where it was. Before the
        // first sound there is nothing to write: a track that was silent all along is not kept.
        if let Some(from) = drift.next() {
            let missing = (qpc_hns() * 100 - LATE - from).max(0) as i128 * RATE as i128 / 1_000_000_000;
            for _ in 0..(missing as usize * CHANNELS / zeros.len()).min(1000) {
                if let Some(at) = drift.next() {
                    drift.fill(zeros.len() / CHANNELS);
                    feed.push(at, &zeros);
                }
            }
        }
        std::thread::sleep(Duration::from_millis(8));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::{AudioTrack, SessionClock};

    /// With whatever devices the machine has; without any it says so.
    #[test]
    fn a_track_lasts_as_long_as_the_clock() {
        let dir = tempfile::tempdir().unwrap();
        println!("{:?}", microphones());
        for (input, name) in [(Input::Microphone(None), "mic"), (Input::System, "system")] {
            let clock = Arc::new(SessionClock::default());
            let path = dir.path().join(format!("{name}.wav"));
            let track = Arc::new(AudioTrack::new(path.clone(), clock.clone()));
            let feed = track.feed();
            let capture = match Capture::start(input, feed.clone(), Arc::default()) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("SKIPPED {name}: {e}");
                    continue;
                }
            };
            feed.works(name).unwrap();
            std::thread::sleep(Duration::from_millis(300));
            let from = qpc_hns() * 100;
            clock.anchor(from);
            std::thread::sleep(Duration::from_millis(2000));
            let level = track.level();
            let end = qpc_hns() * 100;
            clock.pause(end);
            drop(capture);
            if track.finish().unwrap().is_none() {
                println!("{name}: nothing was heard, and no file was left");
                assert!(!path.exists());
                continue;
            }
            let wav = std::fs::read(&path).unwrap();
            let pcm: Vec<i16> = wav[44..]
                .chunks_exact(4)
                .map(|c| i16::from_le_bytes([c[0], c[1]]))
                .collect();
            let took = (end - from) as f64 / 1e9;
            let seconds = pcm.len() as f64 / 48_000.0;
            let peak = pcm.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
            let ups = pcm.windows(2).filter(|w| w[0] <= 0 && w[1] > 0).count();
            println!("{name}: {seconds:.3} s of {took:.3} s, peak {peak}, meter {level:.3}, {ups} waves");
            assert!(seconds > took - 0.35 && seconds < took + 0.05);
            // Set where a 440 Hz tone is known to play.
            if std::env::var_os("TAKEO_TEST_TONE").is_some() {
                let hz = ups as f64 / seconds;
                assert!((hz - 440.0).abs() < 5.0, "{hz} Hz");
            }
        }
    }
}
