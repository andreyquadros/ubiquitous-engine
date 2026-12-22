//! Native dialogs. The dialog must be created on the UI thread (macOS panics otherwise); the wait must not block it.
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};

pub fn pick_media(frame: &eframe::Frame, ctx: &egui::Context) -> Receiver<Vec<PathBuf>> {
    let (tx, rx) = channel();
    let fut = rfd::AsyncFileDialog::new()
        .add_filter(
            "Media",
            &["mp4", "mov", "mkv", "webm", "wav", "mp3", "m4a", "png", "jpg"],
        )
        .set_parent(frame)
        .pick_files();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let files = pollster::block_on(fut).unwrap_or_default();
        let _ = tx.send(files.iter().map(|f| f.path().to_path_buf()).collect());
        ctx.request_repaint();
    });
    rx
}
