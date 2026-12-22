//! `cargo run -p takeo-media --example demo -- FOLDER`: writes the demonstration take and the generated music, to
//! look at and listen to.

use std::path::PathBuf;
use takeo_media::{audio, beds, synth};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = PathBuf::from(std::env::args_os().nth(1).ok_or("uso: demo PASTA")?);
    std::fs::create_dir_all(&dir)?;
    let t = std::time::Instant::now();
    let take = synth::demo_take(&dir)?;
    println!("{} em {:.1?}", take.name, t.elapsed());
    for (path, name) in beds::BEDS {
        let t = std::time::Instant::now();
        let bed = beds::bed(path).ok_or("música inexistente")?;
        let file = dir.join(format!("{}.wav", path.replace(':', "-")));
        audio::write_wav(&file, &bed)?;
        println!("{name} em {:.1?}: {}", t.elapsed(), file.display());
    }
    Ok(())
}
