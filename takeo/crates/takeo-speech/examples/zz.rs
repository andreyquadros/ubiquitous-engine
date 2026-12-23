use std::sync::atomic::AtomicBool;
fn main() {
    if let Some(c) = takeo_speech::worker_main(std::env::args_os()) {
        std::process::exit(c)
    }
    let a: Vec<String> = std::env::args().collect();
    let s: Vec<f32> = hound::WavReader::open(&a[2])
        .unwrap()
        .samples::<i16>()
        .map(|v| v.unwrap() as f32 / 32768.0)
        .collect();
    let t0 = std::time::Instant::now();
    let t = takeo_speech::transcribe(
        a[1].as_ref(),
        &s,
        a.get(3).filter(|l| *l != "auto").map(|s| s.as_str()),
        &mut |_| {},
        &AtomicBool::new(false),
    )
    .unwrap();
    let el = t0.elapsed().as_secs_f32();
    eprintln!(
        "{} {} words {:.1}s = {:.1}x",
        t.lang,
        t.words.len(),
        el,
        s.len() as f32 / 16000.0 / el
    );
    if let Some(o) = a.get(4) {
        let w: Vec<_> = t
            .words
            .iter()
            .map(
                |w| serde_json::json!({"text": w.text, "start": w.start as f64/1e6, "end": w.end as f64/1e6}),
            )
            .collect();
        std::fs::write(o, serde_json::json!({"words": w}).to_string()).unwrap();
    }
    println!(
        "{}",
        t.words
            .iter()
            .map(|w| format!("{}{}", w.text, if w.ends_segment { " |" } else { "" }))
            .collect::<Vec<_>>()
            .join(" ")
    );
}
