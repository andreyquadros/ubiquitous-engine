//! The editor of one project: preview, timeline, inspector, assistant and export.

use crate::app::{Go, Shell};
use takeo_core::model::Project;
use takeo_engine::ProjectDir;

pub struct Editor {}
impl Editor {
    /// With `auto`, starts the automatic edit at once and shows its progress.
    pub fn open(
        _ctx: &egui::Context,
        _shell: &Shell,
        _dir: ProjectDir,
        _project: Project,
        _auto: bool,
    ) -> anyhow::Result<Self> {
        Ok(Self {})
    }
    /// Channels and state machines; also runs while the window is hidden.
    pub fn logic(&mut self, _ctx: &egui::Context, _shell: &mut Shell) {}
    pub fn ui(&mut self, _ui: &mut egui::Ui, _frame: &mut eframe::Frame, _shell: &mut Shell) -> Option<Go> {
        None
    }
    /// Files dropped on the window or chosen in the shell's menu.
    pub fn import(&mut self, _files: Vec<std::path::PathBuf>) {}
    /// Saves what is pending. Called before leaving the project and before the program ends.
    pub fn save(&mut self) -> anyhow::Result<()> {
        Ok(())
    }
    /// Something that would be lost by closing now (an export running), ready to show.
    pub fn busy(&self) -> Option<String> {
        None
    }
}
