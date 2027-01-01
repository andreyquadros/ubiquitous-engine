//! The parts of the Windows backend that call no system function, tested on every system: the backend itself only
//! compiles on Windows.
#![allow(dead_code)]
use takeo_media::{ColorSpace, Matrix};
#[path = "../src/windows/mp4.rs"]
mod mp4;
#[path = "../src/windows/pcm.rs"]
mod pcm;
#[path = "../src/windows/pixels.rs"]
mod pixels;
#[path = "../src/windows/watch.rs"]
mod watch;
