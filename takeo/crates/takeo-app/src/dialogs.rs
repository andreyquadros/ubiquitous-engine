//! Native dialogs. The dialog must be created on the UI thread (macOS panics otherwise); the wait must not block it.
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};

crate::messages! {
    Videos: "Vídeos e projetos", "Videos and projects";
    Media: "Vídeos, sons e imagens", "Videos, sounds and pictures";
    Pictures: "Imagens", "Pictures";
}

pub const VIDEO: &[&str] = &["mp4", "mov", "mkv", "webm", "m4v"];
const MEDIA: &[&str] = &[
    "mp4", "mov", "mkv", "webm", "m4v", "wav", "mp3", "m4a", "png", "jpg", "jpeg", "webp",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    /// Something to open: a video or a project.
    Open,
    Picture,
    Folder,
}

pub fn pick(what: Pick, frame: &eframe::Frame, ctx: &egui::Context) -> Receiver<Vec<PathBuf>> {
    let d = rfd::AsyncFileDialog::new().set_parent(frame);
    let ctx = ctx.clone();
    match what {
        Pick::Folder => {
            let fut = d.pick_folder();
            wait(ctx, async move { fut.await.into_iter().collect() })
        }
        Pick::Open => {
            // A project is a single item in Finder and a folder in Explorer, where its document is what one picks.
            let kinds = [VIDEO, &["takeo", "json"]].concat();
            wait_files(ctx, d.add_filter(t(K::Videos), &kinds).pick_files())
        }
        Pick::Picture => wait_files(
            ctx,
            d.add_filter(t(K::Pictures), &["png", "jpg", "jpeg", "webp"])
                .pick_files(),
        ),
    }
}
pub fn pick_media(frame: &eframe::Frame, ctx: &egui::Context) -> Receiver<Vec<PathBuf>> {
    let fut = rfd::AsyncFileDialog::new()
        .set_parent(frame)
        .add_filter(t(K::Media), MEDIA)
        .pick_files();
    wait_files(ctx.clone(), fut)
}
fn wait_files(
    ctx: egui::Context,
    fut: impl std::future::Future<Output = Option<Vec<rfd::FileHandle>>> + Send + 'static,
) -> Receiver<Vec<PathBuf>> {
    wait(ctx, async move { fut.await.unwrap_or_default() })
}
fn wait(
    ctx: egui::Context,
    fut: impl std::future::Future<Output = Vec<rfd::FileHandle>> + Send + 'static,
) -> Receiver<Vec<PathBuf>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let files = pollster::block_on(fut);
        let _ = tx.send(files.iter().map(|f| f.path().to_path_buf()).collect());
        ctx.request_repaint();
    });
    rx
}
