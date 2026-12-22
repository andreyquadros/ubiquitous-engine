use crate::audio::RATE;
use std::sync::{Arc, OnceLock};
/// A soft mouse click, mono at 48 kHz: the button going down, or coming back up.
pub fn click_sound(down: bool) -> Arc<Vec<f32>> {
    static S: OnceLock<[Arc<Vec<f32>>; 2]> = OnceLock::new();
    let s = S.get_or_init(|| [true, false].map(|d| Arc::new(make_click(d))));
    s[if down { 0 } else { 1 }].clone()
}
fn make_click(down: bool) -> Vec<f32> {
    use crate::dsp::Biquad;
    let sr = RATE as f32;
    let (body, tick, decay) = if down {
        (1150.0, 3100.0, 0.0045)
    } else {
        (1650.0, 4200.0, 0.003)
    };
    let soft = Biquad::low_pass(6500.0, 0.7);
    let mut st = [0f32; 2];
    let mut seed = 0x51AB_u32;
    (0..(0.03 * sr) as usize)
        .map(|i| {
            let t = i as f32 / sr;
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = seed as i32 as f32 / i32::MAX as f32;
            let tau = std::f32::consts::TAU;
            let x = (tau * body * t).sin() * (-t / decay).exp() * 0.55
                + (tau * tick * t).sin() * (-t / (decay * 0.4)).exp() * 0.25
                + noise * (-t / 0.0012).exp() * 0.35;
            // In and out without an edge of its own.
            let edge = (t / 0.0004).min(1.0) * ((0.03 - t) / 0.006).clamp(0.0, 1.0);
            soft.run(x, &mut st) * edge * 0.5
        })
        .collect()
}
