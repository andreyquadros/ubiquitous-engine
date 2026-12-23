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
    let new = &NewProject {
        name: name.into(),
        ..new.clone()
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

/// Somebody circles the "new" badge of the report that has just appeared, and clears it before scrolling.
fn mark_the_new_report(dir: &ProjectDir, path: &str) -> Result<()> {
    let point = |t: Us, x: f32, y: f32| InkPoint { t, x, y };
    let mut t = dir.read_telemetry(path)?;
    t.ink.push(InkStroke {
        tool: InkTool::Ellipse,
        points: vec![point(16_200 * MS, 0.45, 0.265), point(16_800 * MS, 0.555, 0.355)],
        erased: Some(17_250 * MS),
        ..Default::default()
    });
    project::replace(&dir.resolve(path), &serde_json::to_vec(&t)?)?;
    Ok(())
}
