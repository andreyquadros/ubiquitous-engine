//! Resumable, verified and cancellable download of a model.

use crate::models::{file, installed, models, ModelInfo};
use crate::{Result, SpeechError};
use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};
use ureq::http::header;

const POLL: Duration = Duration::from_millis(25);
/// Longest silence of the server, and longest wait for its first answer.
const PATIENCE: Duration = Duration::from_secs(45);
/// Room left on the disk after the download: a full system disk breaks more than this app.
const SPARE: u64 = 200 << 20;

/// Downloads to a temporary file, resumes if interrupted, checks the hash and only then installs.
/// `progress` receives (bytes so far, total).
///
/// A cancelled or failed download keeps what arrived, and the next call goes on from there.
pub fn download(
    models_dir: &Path,
    id: &str,
    progress: &mut dyn FnMut(u64, u64),
    cancel: &AtomicBool,
) -> Result<PathBuf> {
    let m = models()
        .iter()
        .find(|m| m.id == id)
        .ok_or_else(|| SpeechError::ModelMissing(id.to_string()))?;
    if let Some(path) = installed(models_dir, id) {
        progress(m.bytes, m.bytes);
        return Ok(path);
    }
    fetch(models_dir, m, Duration::from_secs(1), progress, cancel)
}

enum Fail {
    Final(SpeechError),
    /// Worth another attempt; the text is for the person when the attempts run out.
    Again(String),
}
impl From<std::io::Error> for Fail {
    fn from(e: std::io::Error) -> Self {
        Self::Final(e.into())
    }
}
fn give_up(text: impl Into<String>) -> Fail {
    Fail::Final(SpeechError::Download(text.into()))
}

fn fetch(
    dir: &Path,
    m: &ModelInfo,
    backoff: Duration,
    progress: &mut dyn FnMut(u64, u64),
    cancel: &AtomicBool,
) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let dest = file(dir, m.id);
    let part = dest.with_extension("partial");
    let mut f = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&part)?;
    // Two copies of the app writing to the same file would only find out at the end, by the hash.
    match f.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            return Err(SpeechError::Download(
                "este modelo já está sendo baixado em outra janela".into(),
            ))
        }
        // Some network folders have no locks; the hash still protects the result.
        Err(TryLockError::Error(e)) => tracing::warn!(error = %e, "model download without a lock"),
    }
    let mut have = f.metadata()?.len();
    if have > m.bytes {
        f.set_len(0)?;
        have = 0;
    }
    let free = fs4::available_space(dir)?;
    let need = (m.bytes - have).saturating_add(SPARE);
    if free < need {
        return Err(SpeechError::Download(format!(
            "espaço insuficiente em disco: são necessários {} MB livres e há {} MB",
            need.div_ceil(1 << 20),
            free >> 20
        )));
    }

    let agent = agent(m.url);
    let mut failures = 0;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(SpeechError::Cancelled);
        }
        let before = f.metadata()?.len();
        let text = match attempt(&agent, m, &mut f, progress, cancel) {
            Ok(()) => break,
            Err(Fail::Final(e)) => return Err(e),
            Err(Fail::Again(text)) => text,
        };
        // A bad connection that still moves forward is not a reason to stop.
        failures = if f.metadata()?.len() > before {
            1
        } else {
            failures + 1
        };
        if failures > 4 {
            return Err(SpeechError::Download(text));
        }
        tracing::debug!(model = m.id, failures, text, "model download will be retried");
        wait(backoff * 2u32.pow(failures - 1), cancel)?;
    }
    f.sync_all()?;
    drop(f);
    std::fs::rename(&part, &dest)?;
    Ok(dest)
}

/// Goes from the size of the file to the whole model, hash included.
fn attempt(
    agent: &ureq::Agent,
    m: &ModelInfo,
    f: &mut File,
    progress: &mut dyn FnMut(u64, u64),
    cancel: &AtomicBool,
) -> Result<(), Fail> {
    let mut have = f.metadata()?.len();
    let resumed = have > 0;
    progress(have, m.bytes);
    if have < m.bytes {
        // The network lives on a thread of its own, so that a cancel is obeyed at once even while the server is
        // quiet. Only this side touches the file: a thread left behind cannot spoil the next download.
        let (tx, rx) = mpsc::sync_channel(8);
        let (agent, url) = (agent.clone(), m.url);
        std::thread::Builder::new()
            .name("takeo-model-download".into())
            .spawn(move || receive(&agent, url, have, &tx))?;
        let mut told = Instant::now();
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(Fail::Final(SpeechError::Cancelled));
            }
            match rx.recv_timeout(POLL) {
                Ok(Msg::Start { at, length }) => {
                    if at != have {
                        f.set_len(at)?;
                        have = at;
                    }
                    // A login page of the network, or another file: not worth downloading to find out.
                    if length.is_some_and(|l| l != m.bytes - at) {
                        return Err(give_up("o servidor respondeu com outro arquivo"));
                    }
                    f.seek(SeekFrom::Start(at))?;
                }
                Ok(Msg::Data(d)) => {
                    if d.len() as u64 > m.bytes - have {
                        f.set_len(0)?;
                        return Err(give_up("o servidor enviou um arquivo maior que o esperado"));
                    }
                    f.write_all(&d)?;
                    have += d.len() as u64;
                    if told.elapsed() >= Duration::from_millis(100) {
                        told = Instant::now();
                        progress(have, m.bytes);
                    }
                }
                Ok(Msg::Reject) => {
                    f.set_len(0)?;
                    return Err(Fail::Again("o servidor recusou a continuação".into()));
                }
                Ok(Msg::End) => break,
                Ok(Msg::Fail(e)) => return Err(e),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(Fail::Again("a conexão falhou".into()))
                }
            }
        }
        progress(have, m.bytes);
        if have < m.bytes {
            return Err(Fail::Again("a conexão foi interrompida".into()));
        }
    }
    if hash(f, cancel)? != m.sha256 {
        f.set_len(0)?;
        return Err(match resumed {
            true => Fail::Again("a parte já baixada estava corrompida".into()),
            // Hundreds of megabytes again and again would not help.
            false => give_up("o arquivo chegou corrompido"),
        });
    }
    Ok(())
}

fn hash(f: &mut File, cancel: &AtomicBool) -> Result<String, Fail> {
    f.rewind()?;
    let (mut h, mut buf) = (Sha256::new(), vec![0; 1 << 20]);
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Fail::Final(SpeechError::Cancelled));
        }
        match f.read(&mut buf)? {
            0 => break,
            n => h.update(&buf[..n]),
        }
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn wait(d: Duration, cancel: &AtomicBool) -> Result<()> {
    let end = Instant::now() + d;
    while Instant::now() < end {
        if cancel.load(Ordering::Relaxed) {
            return Err(SpeechError::Cancelled);
        }
        std::thread::sleep(POLL.min(d));
    }
    Ok(())
}

// --------------------------------------------------------------------------------------------- network

enum Msg {
    Start {
        at: u64,
        length: Option<u64>,
    },
    Data(Vec<u8>),
    /// What we have is not a beginning of what the server has.
    Reject,
    End,
    Fail(Fail),
}

fn agent(url: &str) -> ureq::Agent {
    // aws-lc, which rustls prefers for its post-quantum exchange, needs NASM to be built on Windows.
    #[allow(deprecated)]
    let crypto = rustls::crypto::ring::default_provider();
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(Arc::new(crypto))
        .build();
    let host = ureq::http::Uri::try_from(url)
        .ok()
        .and_then(|u| u.host().map(str::to_string))
        .unwrap_or_default();
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .https_only(url.starts_with("https:"))
        .user_agent(concat!("takeo/", env!("CARGO_PKG_VERSION")))
        // A compressed answer would have offsets of its own.
        .accept_encoding("identity")
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(PATIENCE))
        .timeout_per_read(Some(PATIENCE))
        .proxy(takeo_ai::proxy::for_host(&host))
        .tls_config(tls)
        .build()
        .new_agent()
}

/// Everything ends when the other side stops listening.
fn receive(agent: &ureq::Agent, url: &str, from: u64, tx: &mpsc::SyncSender<Msg>) {
    let last = match stream(agent, url, from, tx) {
        Ok(m) => m,
        Err(e) => Msg::Fail(network(&e)),
    };
    let _ = tx.send(last);
}

fn stream(agent: &ureq::Agent, url: &str, from: u64, tx: &mpsc::SyncSender<Msg>) -> Result<Msg, ureq::Error> {
    let mut req = agent.get(url);
    if from > 0 {
        req = req.header(header::RANGE, format!("bytes={from}-"));
    }
    let mut res = req.call()?;
    let head = |k| res.headers().get(k).and_then(|v| v.to_str().ok());
    let at = match res.status().as_u16() {
        200 => 0,
        // `bytes 100-199/200`
        206 => match head(header::CONTENT_RANGE)
            .and_then(|v| v.strip_prefix("bytes ")?.split_once('-')?.0.parse().ok())
        {
            Some(at) if at == from => at,
            _ => return Ok(Msg::Reject),
        },
        416 => return Ok(Msg::Reject),
        s @ (408 | 429 | 500..=599) => {
            return Ok(Msg::Fail(Fail::Again(format!("servidor indisponível ({s})"))))
        }
        s => return Ok(Msg::Fail(give_up(format!("o servidor recusou o pedido ({s})")))),
    };
    let length = head(header::CONTENT_LENGTH).and_then(|v| v.parse().ok());
    if tx.send(Msg::Start { at, length }).is_err() {
        return Ok(Msg::End);
    }
    let mut body = res.body_mut().with_config().limit(u64::MAX).reader();
    let mut buf = vec![0; 128 << 10];
    loop {
        match body.read(&mut buf) {
            Ok(0) => return Ok(Msg::End),
            Ok(n) => {
                if tx.send(Msg::Data(buf[..n].to_vec())).is_err() {
                    return Ok(Msg::End);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e.into()),
        }
    }
}

fn network(e: &ureq::Error) -> Fail {
    use ureq::Error as E;
    Fail::Again(match e {
        E::HostNotFound => "endereço não encontrado; confira a conexão com a internet".into(),
        E::Timeout(_) | E::BodyStalled => "tempo esgotado".into(),
        E::ConnectionFailed => "não foi possível conectar".into(),
        E::ConnectProxyFailed(_) => return give_up("o proxy da rede recusou a conexão"),
        E::RequireHttpsOnly(_) | E::BadUri(_) | E::TooManyRedirects => return give_up(e.to_string()),
        e => e.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::{TcpListener, TcpStream};

    /// Answers each connection with the next function and hands back the `Range` headers it saw.
    type Answer = Box<dyn FnOnce(&mut TcpStream) + Send>;
    fn serve(answers: Vec<Answer>) -> (String, mpsc::Receiver<Option<String>>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/m.bin", l.local_addr().unwrap());
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for a in answers {
                let (mut s, _) = l.accept().unwrap();
                let range = BufReader::new(s.try_clone().unwrap())
                    .lines()
                    .map_while(|l| l.ok().filter(|l| !l.is_empty()))
                    .find_map(|l| l.to_ascii_lowercase().strip_prefix("range: ").map(str::to_string));
                tx.send(range).unwrap();
                a(&mut s);
            }
        });
        (url, rx)
    }
    /// `claimed`: the length in the header, which may be more than what is sent before hanging up.
    fn answer(head: &'static str, claimed: usize, body: Vec<u8>) -> Answer {
        Box::new(move |s| {
            let _ = write!(
                s,
                "HTTP/1.1 {head}\r\nContent-Length: {claimed}\r\nConnection: close\r\n\r\n"
            );
            let _ = s.write_all(&body);
        })
    }
    fn data() -> Vec<u8> {
        (0..300_000u32).map(|i| (i * 31 / 8) as u8).collect()
    }
    fn model(url: String, body: &[u8]) -> ModelInfo {
        ModelInfo {
            id: "t",
            label: "",
            url: url.leak(),
            bytes: body.len() as u64,
            sha256: Sha256::digest(body)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
                .leak(),
            recommended: false,
        }
    }
    fn get(dir: &Path, m: &ModelInfo) -> (Result<PathBuf>, Vec<(u64, u64)>) {
        let mut seen = vec![];
        let r = fetch(
            dir,
            m,
            Duration::from_millis(1),
            &mut |a, b| seen.push((a, b)),
            &AtomicBool::new(false),
        );
        (r, seen)
    }

    #[test]
    fn a_dropped_connection_is_resumed_where_it_stopped() {
        let (d, dir) = (data(), tempfile::tempdir().unwrap());
        let (url, asked) = serve(vec![
            answer("200 OK", d.len(), d[..100_000].to_vec()),
            answer(
                "206 Partial Content\r\nContent-Range: bytes 100000-299999/300000",
                200_000,
                d[100_000..].to_vec(),
            ),
        ]);
        let (r, seen) = get(dir.path(), &model(url, &d));
        let path = r.unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), d);
        assert_eq!(
            asked.iter().collect::<Vec<_>>(),
            [None, Some("bytes=100000-".into())]
        );
        assert_eq!(seen.last(), Some(&(300_000, 300_000)));
        assert!(!path.with_extension("partial").exists());
    }

    #[test]
    fn a_server_without_ranges_starts_again() {
        let (d, dir) = (data(), tempfile::tempdir().unwrap());
        std::fs::write(dir.path().join("ggml-t.partial"), &d[..1000]).unwrap();
        let (url, asked) = serve(vec![answer("200 OK", d.len(), d.clone())]);
        let path = get(dir.path(), &model(url, &d)).0.unwrap();
        assert_eq!(std::fs::read(path).unwrap(), d);
        assert_eq!(asked.recv().unwrap(), Some("bytes=1000-".into()));
    }

    #[test]
    fn a_wrong_beginning_is_thrown_away() {
        let (d, dir) = (data(), tempfile::tempdir().unwrap());
        // Same size, other bytes: only the hash can tell.
        std::fs::write(dir.path().join("ggml-t.partial"), vec![7; d.len()]).unwrap();
        let (url, asked) = serve(vec![answer("200 OK", d.len(), d.clone())]);
        let path = get(dir.path(), &model(url, &d)).0.unwrap();
        assert_eq!(std::fs::read(path).unwrap(), d);
        assert_eq!(asked.iter().collect::<Vec<_>>(), [None]);

        // Too long, and a continuation at another place than the one asked for.
        std::fs::remove_file(dir.path().join("ggml-t.bin")).unwrap();
        std::fs::write(dir.path().join("ggml-t.partial"), &d[..50]).unwrap();
        let (url, asked) = serve(vec![
            answer(
                "206 Partial Content\r\nContent-Range: bytes 0-299999/300000",
                d.len(),
                d.clone(),
            ),
            answer("200 OK", d.len(), d.clone()),
        ]);
        let path = get(dir.path(), &model(url, &d)).0.unwrap();
        assert_eq!(std::fs::read(path).unwrap(), d);
        assert_eq!(asked.iter().collect::<Vec<_>>(), [Some("bytes=50-".into()), None]);
    }

    #[test]
    fn a_corrupt_file_is_never_installed() {
        let (d, dir) = (data(), tempfile::tempdir().unwrap());
        let mut bad = d.clone();
        bad[5] ^= 1;
        let (url, _asked) = serve(vec![answer("200 OK", d.len(), bad)]);
        let (r, _) = get(dir.path(), &model(url, &d));
        assert!(
            matches!(&r, Err(SpeechError::Download(t)) if t.contains("corrompido")),
            "{r:?}"
        );
        assert!(!dir.path().join("ggml-t.bin").exists());
        // The next call starts from the beginning.
        let (url, asked) = serve(vec![answer("200 OK", d.len(), d.clone())]);
        get(dir.path(), &model(url, &d)).0.unwrap();
        assert_eq!(asked.recv().unwrap(), None);
    }

    #[test]
    fn other_answers_are_refused() {
        let d = data();
        for (a, expected) in [
            (answer("404 Not Found", 3, b"no\n".to_vec()), "404"),
            (answer("200 OK", 6, b"<html>".to_vec()), "outro arquivo"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let (url, _asked) = serve(vec![a]);
            let (r, _) = get(dir.path(), &model(url, &d));
            assert!(
                matches!(&r, Err(SpeechError::Download(t)) if t.contains(expected)),
                "{r:?}"
            );
            assert!(!dir.path().join("ggml-t.bin").exists());
        }
    }

    #[test]
    fn a_busy_server_is_tried_again_and_a_dead_one_is_given_up() {
        let (d, dir) = (data(), tempfile::tempdir().unwrap());
        let (url, _asked) = serve(vec![
            answer("503 Service Unavailable", 0, vec![]),
            answer("200 OK", d.len(), d.clone()),
        ]);
        get(dir.path(), &model(url, &d)).0.unwrap();

        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let (r, _) = get(dir.path(), &model(format!("http://{port}/x"), &d));
        assert!(matches!(r, Err(SpeechError::Download(_))), "{r:?}");
    }

    #[test]
    fn a_cancel_is_obeyed_while_the_server_is_quiet_and_keeps_what_arrived() {
        let (d, dir) = (data(), tempfile::tempdir().unwrap());
        let (first, n) = (d[..100_000].to_vec(), d.len());
        let (url, _asked) = serve(vec![Box::new(move |s| {
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {n}\r\n\r\n");
            let _ = s.write_all(&first);
            std::thread::sleep(Duration::from_secs(20));
        })]);
        let m = model(url, &d);
        let cancel = Arc::new(AtomicBool::new(false));
        let c = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            c.store(true, Ordering::Relaxed);
        });
        let t = Instant::now();
        let r = fetch(dir.path(), &m, Duration::from_millis(1), &mut |_, _| {}, &cancel);
        assert!(matches!(r, Err(SpeechError::Cancelled)), "{r:?}");
        assert!(t.elapsed() < Duration::from_secs(5));
        let left = std::fs::metadata(dir.path().join("ggml-t.partial"))
            .unwrap()
            .len();
        assert_eq!(left, 100_000);
    }

    #[test]
    fn two_downloads_of_the_same_model_do_not_mix() {
        let (d, dir) = (data(), tempfile::tempdir().unwrap());
        let other = File::create(dir.path().join("ggml-t.partial")).unwrap();
        other.lock().unwrap();
        let (r, _) = get(dir.path(), &model("http://127.0.0.1:9/x".into(), &d));
        assert!(
            matches!(&r, Err(SpeechError::Download(t)) if t.contains("outra janela")),
            "{r:?}"
        );
    }

    #[test]
    fn a_full_disk_is_noticed_before_the_download() {
        let dir = tempfile::tempdir().unwrap();
        let m = ModelInfo {
            bytes: 1 << 60,
            ..model("http://127.0.0.1:9/x".into(), b"")
        };
        let (r, _) = get(dir.path(), &m);
        assert!(
            matches!(&r, Err(SpeechError::Download(t)) if t.contains("espaço")),
            "{r:?}"
        );
    }

    #[test]
    fn unknown_models_are_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let r = download(dir.path(), "../x", &mut |_, _| {}, &AtomicBool::new(false));
        assert!(matches!(r, Err(SpeechError::ModelMissing(_))), "{r:?}");
    }
}
