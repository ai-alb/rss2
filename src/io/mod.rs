//! Reading and writing scan files.

// Scan fields not read yet (pixels wait for the canvas). Remove with that change.
#![allow(dead_code)]

pub mod decode;
mod dpi;
mod orient;
pub mod thumb;
