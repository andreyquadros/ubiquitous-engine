//! The parts of the Windows backend that call no system function, tested on every system: the backend itself only
//! compiles on Windows.
#![allow(dead_code)]
#[path = "../src/windows/rules.rs"]
mod rules;
