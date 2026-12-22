//! Windows of the system. They are created on the interface's thread, as macOS demands, and awaited on another.

use crate::settings::Settings;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

pub const IMAGES: &[&str] = &["png", "jpg", "jpeg", "webp"];
pub const SOUNDS: &[&str] = &["mp3", "wav", "m4a", "aac", "flac", "ogg"];
pub const VIDEOS: &[&str] = &["mp4", "mov", "mkv", "webm", "m4v", "avi"];

/// What reaches outside the window. Replaced in the tests, which have none and must not touch the person's files.
#[derive(Clone, Copy)]
pub struct Dialogs {
    pub open: fn(&eframe::Frame, &egui::Context, &str, &[&str]) -> Receiver<Option<PathBuf>>,
    pub save: fn(&eframe::Frame, &egui::Context, &str, &str, &str) -> Receiver<Option<PathBuf>>,
    pub reveal: fn(&Path) -> std::io::Result<()>,
    pub remember: fn(&Settings) -> anyhow::Result<()>,
}
impl Default for Dialogs {
    fn default() -> Self {
        Self {
            open,
            save,
            reveal,
            remember: Settings::save,
        }
    }
}

fn wait(
    ctx: &egui::Context,
    f: impl std::future::Future<Output = Option<rfd::FileHandle>> + Send + 'static,
) -> Receiver<Option<PathBuf>> {
    let (tx, rx) = channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        // The receiver is gone when the project was closed meanwhile.
        let _ = tx.send(pollster::block_on(f).map(|f| f.path().to_path_buf()));
        ctx.request_repaint_of(egui::ViewportId::ROOT);
    });
    rx
}
fn open(frame: &eframe::Frame, ctx: &egui::Context, name: &str, ext: &[&str]) -> Receiver<Option<PathBuf>> {
    let d = rfd::AsyncFileDialog::new()
        .add_filter(name, ext)
        .set_parent(frame);
    wait(ctx, d.pick_file())
}
fn save(
    frame: &eframe::Frame,
    ctx: &egui::Context,
    title: &str,
    name: &str,
    ext: &str,
) -> Receiver<Option<PathBuf>> {
    let mut d = rfd::AsyncFileDialog::new()
        .set_title(title)
        .add_filter(ext.to_uppercase(), &[ext])
        .set_file_name(format!("{name}.{ext}"))
        .set_parent(frame);
    if let Some(dir) = dirs::video_dir().or_else(dirs::home_dir) {
        d = d.set_directory(dir);
    }
    wait(ctx, d.save_file())
}
fn reveal(file: &Path) -> std::io::Result<()> {
    use std::process::Command;
    #[cfg(target_os = "macos")]
    let mut c = {
        let mut c = Command::new("open");
        c.arg("-R").arg(file);
        c
    };
    #[cfg(windows)]
    let mut c = {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new("explorer");
        // Explorer does not follow the usual quoting: `/select,` and the path are one argument.
        c.raw_arg(format!("/select,\"{}\"", file.display()));
        c
    };
    #[cfg(not(any(target_os = "macos", windows)))]
    let mut c = {
        let mut c = Command::new("xdg-open");
        c.arg(file.parent().unwrap_or(file));
        c
    };
    let mut child = c.spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

pub fn has(file: &Path, ext: &[&str]) -> bool {
    file.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ext.iter().any(|x| x.eq_ignore_ascii_case(e)))
}
/// Without what file systems refuse.
pub fn file_name(s: &str) -> String {
    let clean: String = s
        .chars()
        .map(|c| {
            if c.is_control() || r#"/\:*?"<>|"#.contains(c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean: String = clean.trim_matches('.').trim().chars().take(100).collect();
    if clean.is_empty() {
        "Takeo".into()
    } else {
        clean
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn titles_become_names_every_system_accepts() {
        assert_eq!(file_name("Aula 1: \"olá\" / fim?"), "Aula 1 olá fim");
        assert_eq!(file_name(" .. "), "Takeo");
        assert!(has(Path::new("/a/B.MP4"), VIDEOS));
        assert!(!has(Path::new("/a/mp4"), VIDEOS));
    }
}
