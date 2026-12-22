//! Curves used by more than one part of the scene.

use crate::time::{to_secs, Us};

/// Critically damped spring normalised to reach 1 at 1 (omega*T = 7): starts at rest and never overshoots, so a
/// camera move has weight without wobbling. Constant from OpenScreen (MIT, Copyright (c) 2025 Siddharth Vaddem).
pub fn spring(k: f32) -> f32 {
    const W: f32 = 7.0;
    let f = |x: f32| 1.0 - (1.0 + x) * (-x).exp();
    f(W * k.clamp(0.0, 1.0)) / f(W)
}
pub fn smooth(k: f32) -> f32 {
    let k = k.clamp(0.0, 1.0);
    k * k * k * (k * (k * 6.0 - 15.0) + 10.0)
}
pub fn out(k: f32) -> f32 {
    1.0 - (1.0 - k.clamp(0.0, 1.0)).powi(3)
}
/// Goes about 10 % past the end and settles.
pub fn back(k: f32) -> f32 {
    let k = k.clamp(0.0, 1.0) - 1.0;
    1.0 + 2.70158 * k * k * k + 1.70158 * k * k
}
/// Progress of something that starts at `start` and lasts `dur`, in seconds.
pub fn part(t: f32, start: f32, dur: f32) -> f32 {
    ((t - start) / dur.max(1e-4)).clamp(0.0, 1.0)
}
/// Smoothstep between `a` and `b`.
pub fn ramp(a: f32, b: f32, x: f32) -> f32 {
    let k = ((x - a) / (b - a).max(1e-6)).clamp(0.0, 1.0);
    k * k * (3.0 - 2.0 * k)
}
/// Seconds from `from` to `t`.
pub fn since(t: Us, from: Us) -> f32 {
    to_secs(t.saturating_sub(from)) as f32
}
pub fn lerp(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}
