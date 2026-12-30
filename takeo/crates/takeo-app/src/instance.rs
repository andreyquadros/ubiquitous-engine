//! Single instance + "open this project" forwarding over a local socket / named pipe.
use interprocess::local_socket::{prelude::*, GenericNamespaced, ListenerOptions, Name, Stream, ToNsName};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;

pub enum Instance {
    Primary(interprocess::local_socket::Listener),
    AlreadyRunning,
}

fn name(id: &str) -> std::io::Result<Name<'_>> {
    id.to_ns_name::<GenericNamespaced>()
}

pub fn acquire(id: &str, args: &[PathBuf]) -> std::io::Result<Instance> {
    // Connect first: works even when the listener would accept a stale name.
    if let Ok(mut s) = Stream::connect(name(id)?) {
        serde_json::to_writer(&mut s, args)?;
        s.write_all(b"\n")?;
        return Ok(Instance::AlreadyRunning);
    }
    // try_overwrite: macOS sockets are files in /tmp and outlive a crash.
    ListenerOptions::new()
        .name(name(id)?)
        .try_overwrite(true)
        .create_sync()
        .map(Instance::Primary)
}

pub fn listen(l: interprocess::local_socket::Listener, on_open: impl Fn(Vec<PathBuf>) + Send + 'static) {
    std::thread::Builder::new()
        .name("instance".into())
        .spawn(move || {
            for conn in l.incoming().flatten() {
                let mut line = String::new();
                if BufReader::new(conn).read_line(&mut line).is_ok() {
                    on_open(serde_json::from_str(&line).unwrap_or_default());
                }
            }
        })
        .expect("thread");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn second_instance_forwards_args() {
        let id = format!("takeo-test-{}", std::process::id());
        let Instance::Primary(l) = acquire(&id, &[]).unwrap() else {
            panic!()
        };
        let (tx, rx) = std::sync::mpsc::channel();
        listen(l, move |p| tx.send(p).unwrap());
        assert!(matches!(
            acquire(&id, &["/a/ção.takeo".into()]).unwrap(),
            Instance::AlreadyRunning
        ));
        assert_eq!(
            rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            vec![PathBuf::from("/a/ção.takeo")]
        );
    }
}
