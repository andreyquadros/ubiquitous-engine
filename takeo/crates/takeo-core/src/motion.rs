//! Easing curves and declarative motion graphics (layers with keyframes), the form in which an AI model or a
//! template describes an animation. Everything is data: a scene can come from a model answer, be validated
//! and drawn without running any code.

use crate::geom::{Color, Vec2};
use crate::model::{Align, FontFamily};
use crate::time::Us;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ease {
    Linear,
    In,
    Out,
    #[default]
    InOut,
    /// Overshoots and settles.
    Back,
    /// Damped spring.
    Spring,
    /// Holds the previous value until the next key.
    Hold,
}
impl Ease {
    /// `k` in 0..1; `Back` and `Spring` may leave 0..1 on the way.
    pub fn apply(self, k: f32) -> f32 {
        let k = k.clamp(0.0, 1.0);
        match self {
            Ease::Linear => k,
            Ease::In => k * k * k,
            Ease::Out => 1.0 - (1.0 - k).powi(3),
            // Smootherstep: zero velocity and acceleration at both ends, so a zoom never starts with a jerk.
            Ease::InOut => k * k * k * (k * (k * 6.0 - 15.0) + 10.0),
            Ease::Back => {
                let (c1, c3) = (1.70158, 2.70158);
                1.0 + c3 * (k - 1.0f32).powi(3) + c1 * (k - 1.0f32).powi(2)
            }
            Ease::Spring => {
                if k >= 1.0 {
                    1.0
                } else {
                    1.0 - (-6.5 * k).exp() * (12.0 * k).cos()
                }
            }
            Ease::Hold => {
                if k >= 1.0 {
                    1.0
                } else {
                    0.0
                }
            }
        }
    }
}

/// 0 before `start`, 1 after `start + dur`.
pub fn progress(t: Us, start: Us, dur: Us) -> f32 {
    if dur <= 0 {
        return if t >= start { 1.0 } else { 0.0 };
    }
    ((t - start) as f64 / dur as f64).clamp(0.0, 1.0) as f32
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MotionScene {
    /// Drawn in order.
    pub layers: Vec<MotionLayer>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MotionLayer {
    pub shape: MotionShape,
    /// `None` uses the brand colour.
    pub color: Option<Color>,
    /// Centre of the layer over time, 0..1 of the overlay's rectangle.
    pub position: Vec<Key<Vec2>>,
    /// Multiplier, 1 = natural size.
    pub scale: Vec<Key<f32>>,
    /// Degrees.
    pub rotation: Vec<Key<f32>>,
    pub opacity: Vec<Key<f32>>,
    /// How much of a line or text is drawn, 0..1.
    pub draw: Vec<Key<f32>>,
}
impl Default for MotionLayer {
    fn default() -> Self {
        Self {
            shape: MotionShape::Rect {
                size: Vec2::new(0.2, 0.2),
                radius: 0.0,
                stroke: 0.0,
            },
            color: None,
            position: vec![Key::at(0.0, Vec2::new(0.5, 0.5))],
            scale: vec![],
            rotation: vec![],
            opacity: vec![],
            draw: vec![],
        }
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MotionShape {
    /// Sizes are fractions of the overlay's rectangle; `stroke` 0 fills the shape.
    Rect {
        size: Vec2,
        #[serde(default)]
        radius: f32,
        #[serde(default)]
        stroke: f32,
    },
    Ellipse {
        size: Vec2,
        #[serde(default)]
        stroke: f32,
    },
    /// Points are relative to the layer's centre.
    Line {
        points: Vec<Vec2>,
        #[serde(default = "line_width")]
        width: f32,
        #[serde(default)]
        arrow: bool,
    },
    Text {
        text: String,
        #[serde(default = "text_size")]
        size: f32,
        #[serde(default)]
        font: FontFamily,
        #[serde(default = "text_weight")]
        weight: u16,
        #[serde(default)]
        align: Align,
    },
    /// Counts from one number to the other along `draw`.
    Counter {
        from: f64,
        to: f64,
        #[serde(default)]
        prefix: String,
        #[serde(default)]
        suffix: String,
        #[serde(default)]
        decimals: u8,
        #[serde(default = "text_size")]
        size: f32,
    },
}
fn line_width() -> f32 {
    0.01
}
fn text_size() -> f32 {
    0.2
}
fn text_weight() -> u16 {
    700
}

/// `t` runs 0..1 over the overlay's span.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Key<T> {
    pub t: f32,
    pub v: T,
    /// Curve from the previous key to this one.
    #[serde(default)]
    pub ease: Ease,
}
impl<T> Key<T> {
    pub const fn at(t: f32, v: T) -> Self {
        Self {
            t,
            v,
            ease: Ease::InOut,
        }
    }
}
pub trait Lerp: Copy {
    fn mix(self, o: Self, k: f32) -> Self;
}
impl Lerp for f32 {
    fn mix(self, o: Self, k: f32) -> Self {
        self + (o - self) * k
    }
}
impl Lerp for Vec2 {
    fn mix(self, o: Self, k: f32) -> Self {
        self.lerp(o, k)
    }
}
/// Value at `t`; `default` when there are no keys. Keys must be sorted by `t`.
pub fn sample<T: Lerp>(keys: &[Key<T>], t: f32, default: T) -> T {
    let Some(first) = keys.first() else { return default };
    if t <= first.t {
        return first.v;
    }
    for w in keys.windows(2) {
        if t < w[1].t {
            let k = (t - w[0].t) / (w[1].t - w[0].t).max(1e-6);
            return w[0].v.mix(w[1].v, w[1].ease.apply(k));
        }
    }
    keys[keys.len() - 1].v
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn curves_start_at_zero_and_end_at_one() {
        for e in [
            Ease::Linear,
            Ease::In,
            Ease::Out,
            Ease::InOut,
            Ease::Back,
            Ease::Spring,
            Ease::Hold,
        ] {
            assert!(e.apply(0.0).abs() < 1e-3, "{e:?}");
            assert!((e.apply(1.0) - 1.0).abs() < 1e-3, "{e:?}");
        }
        assert!((Ease::Spring.apply(0.999) - 1.0).abs() < 5e-3);
    }
    #[test]
    fn sampling_keys() {
        let k = [
            Key {
                t: 0.2,
                v: 1.0,
                ease: Ease::Linear,
            },
            Key {
                t: 0.4,
                v: 3.0,
                ease: Ease::Linear,
            },
        ];
        assert_eq!(sample(&k, 0.0, 9.0), 1.0);
        assert!((sample(&k, 0.3, 9.0) - 2.0).abs() < 1e-4);
        assert_eq!(sample(&k, 1.0, 9.0), 3.0);
        assert_eq!(sample::<f32>(&[], 1.0, 9.0), 9.0);
    }
}
