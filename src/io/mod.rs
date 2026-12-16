//! Reading and writing scan files.

// Not wired to the UI yet: the add-scans slice calls `decode::open`. Remove with that change.
#![allow(dead_code)]

pub mod decode;
mod orient;
