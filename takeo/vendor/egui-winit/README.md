# egui-winit 0.38.1, with two changes for Windows

A copy of [egui-winit](https://github.com/emilk/egui/tree/0.38.1/crates/egui-winit), by Emil Ernerfeldt and the
contributors of egui, under the MIT and Apache 2.0 licences beside this file. Takeo uses it in place of the published one
(`[patch.crates-io]` in `takeo/Cargo.toml`) because eframe gives no way to say these two things about a window. Both are
marked with `Takeo:` in `src/lib.rs`, in `create_winit_window_attributes`:

- A transparent window has no redirection surface. Windows paints that surface white when the window is born, and it was
  seen around the controls of the recorder and over most of the screen behind the countdown and the pen.
- `with_has_shadow(false)` also takes away the shadow that Windows puts around a window without a title bar.

To move to another version of egui: copy the new `egui-winit` here, make the same two changes, or delete this folder and
the patch if eframe already offers them. `takeo-app --rehearsal <folder>` photographs the windows; the CI does it on
Windows and on macOS.
