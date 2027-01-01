//! Prints what a moment of the demonstration project is made of:
//! `cargo run -p takeo-core --example dump -- 6.5 1920 1080`

use std::sync::Arc;
use takeo_core::{demo, scene::SceneContext, time::secs};

fn main() {
    let mut args = std::env::args().skip(1);
    let t: f64 = args.next().and_then(|a| a.parse().ok()).unwrap_or(6.5);
    let mut size = args.filter_map(|a| a.parse::<u32>().ok());
    let (w, h) = (size.next().unwrap_or(1920), size.next().unwrap_or(1080));
    let ctx = SceneContext::new(Arc::new(demo::project()), &demo::telemetry());
    eprintln!("duration: {:.3} s", ctx.duration() as f64 / 1e6);
    println!("{:#?}", ctx.frame(secs(t), w, h, true));
}
