//! Line icons for the animated highlights: polylines in a square, one line of text for each icon, so that they
//! can be drawn stroke by stroke. From Lucide (ISC), flattened; see `assets/icons/LICENSE`.

use crate::geom::Vec2;
use std::sync::OnceLock;

/// `name x,y x,y ...;x,y ...`, sorted by name, in hundredths of a square of 24.
const DATA: &str = include_str!("../assets/icons/icons.txt");

/// Lines of an icon in the order in which they are drawn, 0..1 of its square.
pub type Strokes = Vec<Vec<Vec2>>;

/// Thickness of the lines for an icon one unit wide.
pub const WEIGHT: f32 = 2.0 / 24.0;

fn all() -> &'static [(&'static str, Strokes)] {
    static ALL: OnceLock<Vec<(&'static str, Strokes)>> = OnceLock::new();
    ALL.get_or_init(|| DATA.lines().filter_map(read).collect())
}
fn read(line: &'static str) -> Option<(&'static str, Strokes)> {
    let (name, lines) = line.split_once(' ')?;
    let point = |p: &str| -> Option<Vec2> {
        let (x, y) = p.split_once(',')?;
        Some(Vec2::new(x.parse().ok()?, y.parse().ok()?) * (1.0 / 2400.0))
    };
    let stroke = |s: &str| s.split_whitespace().map(point).collect::<Option<Vec<_>>>();
    Some((name, lines.split(';').map(stroke).collect::<Option<_>>()?))
}

/// Names of the icons, sorted.
pub fn names() -> impl Iterator<Item = &'static str> {
    all().iter().map(|i| i.0)
}
/// `None` for a name that is not one of them.
pub fn strokes(name: &str) -> Option<&'static Strokes> {
    let v = all();
    let i = v.binary_search_by(|i| i.0.cmp(name)).ok()?;
    Some(&v[i].1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_can_be_drawn() {
        let v = all();
        assert_eq!(v.len(), DATA.lines().count(), "a line could not be read");
        assert!(v.windows(2).all(|w| w[0].0 < w[1].0), "not sorted, or repeated");
        for (name, strokes) in v {
            assert!(
                strokes.iter().all(|s| s.len() > 1),
                "{name}: a stroke without length"
            );
            let points: Vec<Vec2> = strokes.iter().flatten().copied().collect();
            assert!(points
                .iter()
                .all(|p| (0.02..=0.98).contains(&p.x) && (0.02..=0.98).contains(&p.y)));
            // Large enough to be seen, and few enough points to be cheap.
            let size = |f: fn(&Vec2) -> f32| {
                let v = || points.iter().map(f);
                v().fold(f32::MIN, f32::max) - v().fold(f32::MAX, f32::min)
            };
            assert!(size(|p| p.x).max(size(|p| p.y)) > 0.45, "{name} is too small");
            assert!(points.len() < 260, "{name}: {} points", points.len());
        }
        assert!(strokes("check").is_some() && strokes("no-such-icon").is_none() && strokes("").is_none());
    }
}
