//! A project to try the program with, without recording anything.

use crate::{finish_recording, project, NewProject, ProjectDir, Result};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use takeo_core::ink::{InkPoint, InkStroke, InkTool};
use takeo_core::model::Project;
use takeo_core::time::{Us, MS};
use takeo_media::synth;

/// Creates `parent/<name>.takeo` with a made-up recording: screen, voice, system sound, mouse and a mark of the
/// pen, still unedited. The automatic edit is up to the caller, as after a real recording.
pub fn demo_project(
    parent: &Path,
    new: &NewProject,
    progress: &mut dyn FnMut(f32),
    cancel: &AtomicBool,
) -> Result<(ProjectDir, Project)> {
    let name = if new.name.trim().is_empty() {
        "Demonstração"
    } else {
        new.name.trim()
    };
    let dir = ProjectDir::create(parent, name)?;
    let made = synth::demo_take_with(&dir.dir, synth::DemoOptions::default(), progress, cancel)
        .map_err(anyhow::Error::from)
        .and_then(|take| {
            if let Some(path) = &take.telemetry {
                mark_the_new_report(&dir, path)?;
            }
            finish_recording(&dir, None, take, new)
        });
    match made {
        Ok(p) => Ok((dir, p)),
        Err(e) => {
            // Nobody asked for half a demonstration.
            if let Err(e) = std::fs::remove_dir_all(&dir.dir) {
                tracing::warn!(error = %e, "demonstration folder left behind");
            }
            Err(crate::explain(e, ""))
        }
    }
}

/// Somebody circles what has just appeared in the list, where the pointer is resting.
fn mark_the_new_report(dir: &ProjectDir, path: &str) -> Result<()> {
    const FROM: Us = 17_250 * MS;
    let mut t = dir.read_telemetry(path)?;
    let Some(at) = t.cursor_at(FROM) else {
        return Ok(());
    };
    let point = |ms: Us, x: f32, y: f32| InkPoint {
        t: FROM + ms * MS,
        x: (at.x + x).clamp(0.0, 1.0),
        y: (at.y + y).clamp(0.0, 1.0),
    };
    t.ink.push(InkStroke {
        tool: InkTool::Ellipse,
        points: vec![point(0, -0.13, -0.05), point(700, 0.13, 0.05)],
        ..Default::default()
    });
    project::replace(&dir.resolve(path), &serde_json::to_vec(&t)?)?;
    Ok(())
}
