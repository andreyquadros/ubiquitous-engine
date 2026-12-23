//! Takes our own traces out of a recording. The bar and the pen are not in the picture, so a click on them would be
//! a ripple, or worse, a zoom, on nothing; and our shortcuts would appear in the video as keys to press.

use takeo_core::telemetry::Telemetry;
use takeo_core::time::{Us, MS};

/// `presses`: when a button or a key went down on one of our windows, in take time. `shortcuts`: as the recording writes
/// them.
pub fn clean(t: &mut Telemetry, presses: &[Us], shortcuts: &[Vec<String>]) {
    // The interface learns of the press a little after the system does.
    let near = |c: Us| presses.iter().any(|p| (-40 * MS..=250 * MS).contains(&(p - c)));
    let ink: Vec<(Us, Us)> = t.ink.iter().map(|s| (s.start(), s.end())).collect();
    let drawing = |c: Us| ink.iter().any(|(a, b)| (a - 120 * MS..=b + 40 * MS).contains(&c));
    t.clicks.retain(|c| !near(c.t) && !drawing(c.t));
    let same = |a: &[String], b: &[String]| a.len() == b.len() && a.iter().all(|k| b.contains(k));
    t.keys.retain(|k| {
        let leaving = k.keys == ["Esc"] && drawing_ended(&t.ink, &t.boards, k.t);
        !leaving && !near(k.t) && !shortcuts.iter().any(|s| same(s, &k.keys))
    });
}
/// Escape that closed a drawing or a board of ours.
fn drawing_ended(ink: &[takeo_core::ink::InkStroke], boards: &[takeo_core::ink::BoardSpan], t: Us) -> bool {
    let at = |e: Us| (e - t).abs() < 250 * MS;
    ink.iter().any(|s| s.erased.is_some_and(at)) || boards.iter().any(|b| at(b.end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use takeo_core::ink::{InkPoint, InkStroke};
    use takeo_core::telemetry::{Button, Click, KeyPress};

    fn click(t: Us) -> Click {
        Click {
            t: t * MS,
            x: 0.5,
            y: 0.5,
            button: Button::Left,
            up: t * MS + 1,
        }
    }
    fn key(t: Us, k: &[&str]) -> KeyPress {
        KeyPress {
            t: t * MS,
            keys: k.iter().map(|k| k.to_string()).collect(),
        }
    }
    #[test]
    fn only_what_was_done_to_us_disappears() {
        let p = |t: Us| InkPoint {
            t: t * MS,
            x: 0.1,
            y: 0.1,
        };
        let mut t = Telemetry {
            clicks: vec![click(1000), click(2000), click(4980), click(5500), click(9000)],
            keys: vec![
                key(100, &["Ctrl", "Alt", "R"]),
                key(200, &["Alt", "Ctrl", "R"]),
                key(300, &["Ctrl", "R"]),
                key(6000, &["Esc"]),
                key(8000, &["Esc"]),
                key(8900, &["Ctrl", "Z"]),
                key(9500, &["Ctrl", "Z"]),
            ],
            ink: vec![InkStroke {
                points: vec![p(5000), p(5600)],
                erased: Some(6050 * MS),
                ..Default::default()
            }],
            ..Default::default()
        };
        let ours = vec![vec!["Ctrl".to_string(), "Alt".into(), "R".into()]];
        clean(&mut t, &[2060 * MS, 9510 * MS], &ours);
        assert_eq!(
            t.clicks.iter().map(|c| c.t / MS).collect::<Vec<_>>(),
            [1000, 9000]
        );
        assert_eq!(
            t.keys.iter().map(|k| k.t / MS).collect::<Vec<_>>(),
            [300, 8000, 8900]
        );
    }
}
