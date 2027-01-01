//! The start of a clip over the last frame of the one before.

use super::draw::*;
use super::ease;
use super::xform::{fill, Canvas};
use crate::geom::{Color, Rect, Vec2};
use crate::model::TransitionKind;

/// `k` runs 0..1; `step` is how much of it passes in one exposure.
pub fn apply(
    kind: TransitionKind,
    k: f32,
    step: f32,
    accent: Color,
    old: Vec<Draw>,
    new: Vec<Draw>,
    cv: &Canvas,
) -> Vec<Draw> {
    let group = |layers: Vec<Draw>| Group {
        layers,
        ..Group::default()
    };
    // Movement during one exposure, from the curve itself.
    let speed = |f: &dyn Fn(f32) -> f32| f(k) - f((k - step).max(0.0));
    match kind {
        TransitionKind::Crossfade => {
            let mut v = old;
            v.push(Draw::Group(Group {
                opacity: ease::smooth(k),
                ..group(new)
            }));
            v
        }
        TransitionKind::DipToBlack => {
            let (mut v, a) = if k < 0.5 {
                (old, k * 2.0)
            } else {
                (new, 2.0 - k * 2.0)
            };
            v.push(Draw::Shape(fill(
                cv.rect(),
                0.0,
                Color::BLACK.alpha(ease::ramp(0.0, 1.0, a)),
            )));
            v
        }
        TransitionKind::SlideLeft | TransitionKind::SlideUp => {
            let len = if kind == TransitionKind::SlideLeft {
                Vec2::new(-cv.w, 0.0)
            } else {
                Vec2::new(0.0, -cv.h)
            };
            let e = ease::spring(k);
            let blur = MotionBlur {
                pan: len * speed(&ease::spring),
                zoom: 0.0,
                center: cv.center(),
            };
            vec![
                Draw::Group(Group {
                    offset: len * e,
                    blur,
                    ..group(old)
                }),
                Draw::Group(Group {
                    offset: len * (e - 1.0),
                    blur,
                    ..group(new)
                }),
            ]
        }
        TransitionKind::ZoomThrough => {
            // Speeds up into the old picture and settles in the new one; they swap at full speed, where the blur
            // hides it. Neither is ever smaller than the canvas.
            let into = |k: f32| 1.0 + 1.1 * (k * k * k);
            let from = |k: f32| 1.32 - 0.32 * ease::out(((k - 0.35) / 0.65).max(0.0));
            let swap = ease::ramp(0.38, 0.62, k);
            let blur = |f: &dyn Fn(f32) -> f32| MotionBlur {
                pan: Vec2::ZERO,
                zoom: speed(f) / f(k),
                center: cv.center(),
            };
            let mut v = vec![];
            if swap < 1.0 {
                v.push(Draw::Group(Group {
                    scale: into(k),
                    blur: blur(&into),
                    ..group(old)
                }));
            }
            if swap > 0.0 {
                v.push(Draw::Group(Group {
                    scale: from(k),
                    opacity: swap,
                    blur: blur(&from),
                    ..group(new)
                }));
            }
            v
        }
        TransitionKind::Wipe => {
            let e = ease::spring(k);
            let x = cv.w * e;
            let mut v = old;
            v.push(Draw::Group(Group {
                clip: Some((Rect::new(0.0, 0.0, x, cv.h), 0.0)),
                ..group(new)
            }));
            // The edge is a blade of the brand's colour, thin again when it leaves.
            let w = cv.s * 0.035 * (std::f32::consts::PI * e).sin().max(0.0);
            if w > 0.0 {
                v.push(Draw::Shape(fill(
                    Rect::new(x - w / 2.0, 0.0, w, cv.h),
                    0.0,
                    accent,
                )));
            }
            v
        }
    }
}
