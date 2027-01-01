# egui-winit 0.38.1, with three changes

A copy of [egui-winit](https://github.com/emilk/egui/tree/0.38.1/crates/egui-winit), by Emil Ernerfeldt and the
contributors of egui, under the MIT and Apache 2.0 licences beside this file. Takeo uses it in place of the published one
(`[patch.crates-io]` in `takeo/Cargo.toml`) because eframe gives no way to say these things about a window. They are
marked with `Takeo:` in `src/lib.rs`. Two are for Windows, in `create_winit_window_attributes`:

- A transparent window has no redirection surface. Windows paints that surface white when the window is born, and it was
  seen around the controls of the recorder and over most of the screen behind the countdown and the pen.
- `with_has_shadow(false)` also takes away the shadow that Windows puts around a window without a title bar.

And one is in `process_viewport_command`: a window is dragged even if it does not have the focus yet, except on X11. The
controls of the recorder are over another program, and the focus comes a moment after they are pressed.

To move to another version of egui: copy the new `egui-winit` here, make the same changes, or delete this folder and the
patch if eframe already offers them. `takeo-app --rehearsal <folder>` photographs the windows; the CI does it on
Windows and on macOS.
