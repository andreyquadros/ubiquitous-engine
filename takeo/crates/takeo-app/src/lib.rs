//! The interface. `app` is the shell (home, settings, windows), `recorder` everything until a take exists and
//! `editor` everything after it.

pub mod app;
pub mod brand;
pub mod dialogs;
#[cfg(target_os = "macos")]
pub mod documents;
pub mod editor;
#[cfg(test)]
mod fake;
pub mod focus;
pub mod home;
pub mod i18n;
pub mod icons;
pub mod instance;
pub mod library;
pub mod onboarding;
pub mod platform;
pub mod prefs;
#[cfg(target_os = "macos")]
pub mod quit;
pub mod recorder;
pub mod rehearsal;
pub mod said;
pub mod secrets;
pub mod selftest;
pub mod settings;
mod spaces;
#[cfg(test)]
mod tests;
pub mod theme;
pub mod trial;
pub mod update;
pub mod voice;
pub mod widgets;
