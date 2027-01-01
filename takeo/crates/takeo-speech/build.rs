//! whisper.cpp asks which macOS it runs on through `__isPlatformVersionAtLeast`, a function of clang's own runtime.
//! Rust links without that runtime. Its standard library has the function too, but link-time optimisation removes it
//! before the C objects are looked at, and only the release build fails.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let dir = std::process::Command::new("clang")
        .arg("--print-resource-dir")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|d| std::path::Path::new(d.trim()).join("lib/darwin"))
        .filter(|d| d.join("libclang_rt.osx.a").exists());
    // Checking the code from another system has no Apple compiler, and links nothing.
    if let Some(dir) = dir {
        println!("cargo:rustc-link-search=native={}", dir.display());
        println!("cargo:rustc-link-lib=clang_rt.osx");
    }
}
