//! Shortcuts that work in any program while the recorder is open.

use crate::settings::Shortcuts;
use global_hotkey::hotkey::{HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    Record,
    Pause,
    Restart,
    Mark,
    Pen,
    Board,
    Clear,
    /// Escape, only while drawing or choosing an area.
    Leave,
}
/// In the order in which they take their keys. The newest is the last: a key that somebody had already given to another
/// one stays with it.
pub const ACTIONS: [Action; 7] = [
    Action::Record,
    Action::Pause,
    Action::Mark,
    Action::Pen,
    Action::Board,
    Action::Clear,
    Action::Restart,
];

impl Shortcuts {
    pub fn get(&self, a: Action) -> &str {
        match a {
            Action::Record => &self.record,
            Action::Pause => &self.pause,
            Action::Restart => &self.restart,
            Action::Mark => &self.mark,
            Action::Pen => &self.pen,
            Action::Board => &self.board,
            Action::Clear => &self.clear,
            Action::Leave => "Escape",
        }
    }
    pub fn set(&mut self, a: Action, v: String) {
        match a {
            Action::Record => self.record = v,
            Action::Pause => self.pause = v,
            Action::Restart => self.restart = v,
            Action::Mark => self.mark = v,
            Action::Pen => self.pen = v,
            Action::Board => self.board = v,
            Action::Clear => self.clear = v,
            Action::Leave => {}
        }
    }
    /// The keys as people read them, `["Ctrl", "Alt", "R"]`. Empty when off or unreadable.
    pub fn keys(&self, a: Action) -> Vec<String> {
        parse(self.get(a)).map_or(vec![], |h| {
            if cfg!(target_os = "macos") {
                names(&h, ["Ctrl", "Option", "Shift", "Cmd"])
            } else {
                names(&h, ["Ctrl", "Alt", "Shift", "Win"])
            }
        })
    }
    pub fn text(&self, a: Action) -> String {
        self.keys(a).join(" ")
    }
    /// The keys as the recording writes them down.
    pub fn recorded(&self) -> Vec<Vec<String>> {
        ACTIONS
            .iter()
            .filter_map(|a| parse(self.get(*a)))
            .map(|h| {
                if cfg!(target_os = "macos") {
                    names(&h, ["⌃", "⌥", "⇧", "⌘"])
                } else {
                    names(&h, ["Ctrl", "Alt", "Shift", "Win"])
                }
            })
            .collect()
    }
}

fn parse(s: &str) -> Option<HotKey> {
    s.parse().ok()
}
/// Control, alt, shift, system.
fn names(h: &HotKey, mods: [&str; 4]) -> Vec<String> {
    let has = [
        Modifiers::CONTROL,
        Modifiers::ALT,
        Modifiers::SHIFT,
        Modifiers::META,
    ];
    let mut v: Vec<String> = has
        .iter()
        .zip(mods)
        .filter(|(m, _)| h.mods.contains(**m))
        .map(|(_, n)| n.to_string())
        .collect();
    let key = h.key.to_string();
    let key = key
        .strip_prefix("Key")
        .or_else(|| key.strip_prefix("Digit"))
        .unwrap_or(&key);
    v.push(key.into());
    v
}

/// What was pressed in the settings, in the form that is stored. `None` while only modifiers are down, or when the
/// combination would take a plain key away from every other program.
pub fn from_press(m: egui::Modifiers, key: egui::Key) -> Option<String> {
    let name = key.name();
    let key = match name.len() {
        1 if name.starts_with(|c: char| c.is_ascii_alphabetic()) => {
            format!("Key{}", name.to_ascii_uppercase())
        }
        1 if name.starts_with(|c: char| c.is_ascii_digit()) => format!("Digit{name}"),
        2 | 3 if name.starts_with('F') => name.to_string(),
        _ => return None,
    };
    let function = key.starts_with('F');
    if !(m.ctrl || m.alt || m.mac_cmd || function) {
        return None;
    }
    let mut s = String::new();
    for (on, name) in [
        (m.ctrl, "ctrl+"),
        (m.alt, "alt+"),
        (m.shift, "shift+"),
        (m.mac_cmd, "cmd+"),
    ] {
        if on {
            s += name;
        }
    }
    s += &key;
    parse(&s).map(|_| s)
}

/// Must live on the main thread, after the event loop has started.
pub struct Hotkeys {
    manager: Option<GlobalHotKeyManager>,
    active: Vec<(HotKey, Action)>,
    escape: Option<HotKey>,
}
impl Hotkeys {
    pub fn new(ctx: &egui::Context, on: impl Fn(u32) + Send + Sync + 'static) -> Self {
        let ctx = ctx.clone();
        GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
            if e.state == HotKeyState::Pressed {
                on(e.id);
                ctx.request_repaint_of(egui::ViewportId::ROOT);
            }
        }));
        Self {
            manager: GlobalHotKeyManager::new()
                .inspect_err(|e| tracing::warn!("shortcuts: {e}"))
                .ok(),
            active: vec![],
            escape: None,
        }
    }
    /// Replaces the shortcuts. Returns the ones that another program already uses.
    pub fn set(&mut self, s: &Shortcuts) -> Vec<Action> {
        let Some(m) = &self.manager else {
            return ACTIONS.to_vec();
        };
        for (h, _) in self.active.drain(..) {
            let _ = m.unregister(h);
        }
        let mut taken = vec![];
        for a in ACTIONS {
            if s.get(a).is_empty() {
                continue;
            }
            match parse(s.get(a)).map(|h| (h, m.register(h))) {
                Some((h, Ok(()))) => self.active.push((h, a)),
                r => {
                    tracing::info!("shortcut {a:?}: {r:?}");
                    taken.push(a)
                }
            }
        }
        taken
    }
    /// Escape belongs to the other programs except in the moments when it leaves something of ours.
    pub fn escape(&mut self, on: bool) {
        let Some(m) = &self.manager else { return };
        match (on, self.escape.take()) {
            (true, None) => {
                let h = HotKey::new(None, global_hotkey::hotkey::Code::Escape);
                self.escape = m.register(h).is_ok().then_some(h);
            }
            (false, Some(h)) => {
                let _ = m.unregister(h);
            }
            (_, same) => self.escape = same,
        }
    }
    pub fn action(&self, id: u32) -> Option<Action> {
        if self.escape.is_some_and(|h| h.id() == id) {
            return Some(Action::Leave);
        }
        self.active.iter().find(|(h, _)| h.id() == id).map(|(_, a)| *a)
    }
}
impl Drop for Hotkeys {
    fn drop(&mut self) {
        self.escape(false);
        self.set(&Shortcuts {
            record: String::new(),
            pause: String::new(),
            restart: String::new(),
            mark: String::new(),
            pen: String::new(),
            board: String::new(),
            clear: String::new(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Key, Modifiers as M};

    #[test]
    fn the_defaults_are_readable_and_different() {
        let s = Shortcuts::default();
        let all: std::collections::HashSet<u32> =
            ACTIONS.iter().map(|a| parse(s.get(*a)).unwrap().id()).collect();
        assert_eq!(all.len(), ACTIONS.len());
        assert_eq!(s.keys(Action::Record).last().unwrap(), "R");
        assert_eq!(s.keys(Action::Record).len(), 3);
        assert_eq!(s.recorded().len(), ACTIONS.len());
    }
    #[test]
    fn a_pressed_combination_becomes_a_shortcut() {
        let ctrl_shift = M {
            ctrl: true,
            shift: true,
            ..M::NONE
        };
        let s = from_press(ctrl_shift, Key::K).unwrap();
        assert_eq!(s, "ctrl+shift+KeyK");
        assert!(parse(&s).is_some());
        assert_eq!(from_press(M::NONE, Key::F9).as_deref(), Some("F9"));
        assert!(from_press(M::CTRL, Key::Num5).is_some_and(|s| parse(&s).is_some()));
        // Would stop people from typing.
        assert_eq!(from_press(M::NONE, Key::K), None);
        assert_eq!(from_press(M::SHIFT, Key::K), None);
        assert_eq!(from_press(M::CTRL, Key::Escape), None);
    }
    #[test]
    fn nonsense_in_the_settings_is_an_unset_shortcut() {
        let mut s = Shortcuts::default();
        s.set(Action::Pen, "ctrl+banana".into());
        assert!(s.keys(Action::Pen).is_empty());
        assert_eq!(s.recorded().len(), ACTIONS.len() - 1);
    }
}
