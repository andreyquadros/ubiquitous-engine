//! One HTTP exchange at a time, on a helper thread, so that a cancel is obeyed at once even while the server is
//! thinking; and the retry policy, which is the same for every provider.

use crate::{AiError, Result};
use serde_json::Value;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

const POLL: Duration = Duration::from_millis(25);
const MAX_ANSWER: u64 = 64 << 20;
/// A longer wait than this is a used-up quota, not a queue: better to tell the person.
const MAX_WAIT: Duration = Duration::from_secs(60);

#[derive(Clone)]
pub(crate) struct Request {
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
    /// `None` is a GET.
    pub body: Option<(String, Arc<Vec<u8>>)>,
    /// Longest silence accepted from the server.
    pub patience: Duration,
}
pub(crate) struct Response {
    pub status: u16,
    pub retry_after: Option<Duration>,
    pub body: Vec<u8>,
}

/// A failed attempt.
#[derive(Debug)]
pub(crate) struct Fail {
    pub error: AiError,
    /// HTTP status, 0 when there was no answer.
    pub status: u16,
    pub retry: bool,
    pub after: Option<Duration>,
}
impl Fail {
    pub fn fatal(error: AiError) -> Self {
        Self {
            error,
            status: 0,
            retry: false,
            after: None,
        }
    }
    pub fn transient(error: AiError) -> Self {
        Self {
            retry: true,
            ..Self::fatal(error)
        }
    }
}

pub(crate) struct Http {
    agent: ureq::Agent,
    secret: String,
    pub attempts: u32,
    pub backoff: Duration,
}
impl Http {
    pub fn new(host: &str, secret: &str) -> Self {
        // aws-lc, which rustls prefers for its post-quantum exchange, needs NASM to be built on Windows.
        #[allow(deprecated)]
        let crypto = rustls::crypto::ring::default_provider();
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::Rustls)
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .unversioned_rustls_crypto_provider(Arc::new(crypto))
            .build();
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            // Following a redirect would hand the key to whoever answers there.
            .max_redirects(0)
            .max_redirects_will_error(false)
            .user_agent(concat!("takeo/", env!("CARGO_PKG_VERSION")))
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_global(Some(Duration::from_secs(30 * 60)))
            .proxy(crate::proxy::for_host(host))
            .tls_config(tls)
            .build()
            .new_agent();
        Self {
            agent,
            secret: secret.to_string(),
            attempts: 4,
            backoff: Duration::from_secs(1),
        }
    }

    /// Sends until `read` accepts the answer, the error is final or the attempts run out.
    pub fn run<T>(
        &self,
        req: &Request,
        cancel: &AtomicBool,
        read: impl Fn(&Response) -> Result<T, Fail>,
    ) -> Result<T, Fail> {
        let mut attempt = 1;
        loop {
            let fail = match self.once(req, cancel) {
                Ok(r) if (200..300).contains(&r.status) => match read(&r) {
                    Ok(v) => return Ok(v),
                    Err(f) => f,
                },
                Ok(r) => self.classify(&r),
                Err(f) => f,
            };
            let wait = fail.after.unwrap_or_else(|| self.pause(attempt));
            if !fail.retry || attempt >= self.attempts || wait > MAX_WAIT {
                return Err(fail);
            }
            tracing::debug!(status = fail.status, attempt, ?wait, "AI request will be retried");
            sleep(wait, cancel).map_err(Fail::fatal)?;
            attempt += 1;
        }
    }

    /// 1, 2, 4... times the base, plus up to a quarter so that several copies do not come back together.
    fn pause(&self, attempt: u32) -> Duration {
        let base = self.backoff * 2u32.saturating_pow(attempt - 1);
        let noise = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_micros() % 1000);
        base + base * noise / 4000
    }

    fn once(&self, req: &Request, cancel: &AtomicBool) -> Result<Response, Fail> {
        if cancel.load(Ordering::Relaxed) {
            return Err(Fail::fatal(AiError::Cancelled));
        }
        let gone = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::sync_channel(1);
        let (agent, job, flag) = (self.agent.clone(), req.clone(), gone.clone());
        std::thread::Builder::new()
            .name("takeo-ai-http".into())
            .spawn(move || {
                // Nobody is listening after a cancel; that is not an error.
                let _ = tx.send(exchange(&agent, &job, &flag));
            })
            .map_err(|e| Fail::fatal(AiError::Network(e.to_string())))?;
        loop {
            match rx.recv_timeout(POLL) {
                Ok(Ok(r)) => return Ok(r),
                Ok(Err(e)) => return Err(self.network(e)),
                Err(mpsc::RecvTimeoutError::Timeout) if cancel.load(Ordering::Relaxed) => {
                    // The thread closes the connection at its next read, which stops the generation too.
                    gone.store(true, Ordering::Relaxed);
                    return Err(Fail::fatal(AiError::Cancelled));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(Fail::fatal(AiError::Network("a conexão falhou".into())))
                }
            }
        }
    }

    fn network(&self, e: ureq::Error) -> Fail {
        let retry = matches!(
            e,
            ureq::Error::Io(_)
                | ureq::Error::Timeout(_)
                | ureq::Error::ConnectionFailed
                | ureq::Error::BodyStalled
                | ureq::Error::Protocol(_)
        );
        // The details only help who reads the log.
        let details = self.redact(&e.to_string());
        tracing::warn!("network: {details}");
        let text = match &e {
            ureq::Error::Timeout(_) | ureq::Error::BodyStalled => "tempo esgotado".to_string(),
            ureq::Error::ConnectProxyFailed(_) => "o proxy recusou a conexão".to_string(),
            // A name that is not found, a connection that is refused or cut.
            ureq::Error::Io(_) | ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => {
                "não foi possível chegar ao serviço; confira a internet".to_string()
            }
            _ => details,
        };
        Fail {
            retry,
            ..Fail::fatal(AiError::Network(text))
        }
    }

    /// Servers sometimes quote the request in their errors. Bounded, one line, without the key.
    pub fn redact(&self, s: &str) -> String {
        let s = if self.secret.is_empty() {
            s.to_string()
        } else {
            s.replace(&self.secret, "[chave]")
        };
        crate::json::clean(&s, 300)
    }

    fn classify(&self, r: &Response) -> Fail {
        let e = ServerError::read(&r.body);
        let text = if e.message.is_empty() {
            format!("erro {}", r.status)
        } else {
            self.redact(&e.message)
        };
        let has = |codes: &[&str]| e.codes.iter().any(|c| codes.contains(&c.as_str()));
        let (error, retry) = match r.status {
            401 => (AiError::BadKey, false),
            // Gemini answers a wrong key with a 400.
            400 if has(&["API_KEY_INVALID"]) || e.message.starts_with("API key not valid") => {
                (AiError::BadKey, false)
            }
            402 => (AiError::Quota(text), false),
            429 => {
                // The balance is over: waiting does not bring it back.
                let final_ = has(&[
                    "insufficient_quota",
                    "enforced_spend_limit_reached",
                    "billing_error",
                    "billing_hard_limit_reached",
                ]);
                (AiError::Quota(text), !final_)
            }
            404 => (
                AiError::BadAnswer(format!("modelo ou endereço não encontrado: {text}")),
                false,
            ),
            300..=399 => (
                AiError::BadAnswer("o servidor redirecionou o pedido; confira o endereço".into()),
                false,
            ),
            408 | 409 | 500..=599 => (
                AiError::BadAnswer(format!("serviço indisponível ({}): {text}", r.status)),
                true,
            ),
            _ => (AiError::BadAnswer(text), false),
        };
        Fail {
            error,
            status: r.status,
            retry,
            after: r.retry_after,
        }
    }
}

/// What the providers put in an error body, in any of their shapes.
#[derive(Default)]
pub(crate) struct ServerError {
    pub message: String,
    pub codes: Vec<String>,
}
impl ServerError {
    fn read(body: &[u8]) -> Self {
        serde_json::from_slice::<Value>(body)
            .map(|v| Self::from_value(&v))
            .unwrap_or_default()
    }
    pub fn from_value(v: &Value) -> Self {
        // Gemini wraps the object in a list.
        let v = v.get(0).unwrap_or(v);
        let e = v.get("error").unwrap_or(v);
        let mut out = Self {
            message: e
                .as_str()
                .or_else(|| e.get("message").and_then(Value::as_str))
                .unwrap_or("")
                .to_string(),
            codes: vec![],
        };
        for k in ["type", "code", "status"] {
            out.codes
                .extend(e.get(k).and_then(Value::as_str).map(str::to_string));
        }
        match e.get("details") {
            Some(Value::Array(a)) => out.codes.extend(
                a.iter()
                    .filter_map(|d| d.get("reason")?.as_str())
                    .map(str::to_string),
            ),
            Some(d) => out
                .codes
                .extend(d.get("error_code").and_then(Value::as_str).map(str::to_string)),
            None => {}
        }
        out
    }
}

pub(crate) fn sleep(d: Duration, cancel: &AtomicBool) -> Result<()> {
    let end = std::time::Instant::now() + d;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(AiError::Cancelled);
        }
        let left = end.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return Ok(());
        }
        std::thread::sleep(left.min(POLL));
    }
}

fn exchange(agent: &ureq::Agent, req: &Request, gone: &AtomicBool) -> Result<Response, ureq::Error> {
    let mut res = match &req.body {
        None => {
            let mut b = agent.get(&req.url);
            for (k, v) in &req.headers {
                b = b.header(*k, v);
            }
            b.config().timeout_per_read(Some(req.patience)).build().call()?
        }
        Some((kind, bytes)) => {
            let mut b = agent.post(&req.url).header("content-type", kind);
            for (k, v) in &req.headers {
                b = b.header(*k, v);
            }
            b.config()
                .timeout_per_read(Some(req.patience))
                .build()
                .send(bytes.as_slice())?
        }
    };
    let head = |k: &str| {
        res.headers()
            .get(k)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite() && *v >= 0.0 && *v < 1e9)
    };
    let retry_after = head("retry-after-ms")
        .map(|ms| ms / 1000.0)
        .or_else(|| head("retry-after"))
        .map(Duration::from_secs_f64);
    let status = res.status().as_u16();
    let mut reader = res.body_mut().with_config().limit(MAX_ANSWER).reader();
    let (mut body, mut buf) = (Vec::new(), vec![0u8; 16 << 10]);
    loop {
        if gone.load(Ordering::Relaxed) {
            return Err(ureq::Error::ConnectionFailed);
        }
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => body.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(ureq::Error::from(e)),
        }
    }
    Ok(Response {
        status,
        retry_after,
        body,
    })
}
