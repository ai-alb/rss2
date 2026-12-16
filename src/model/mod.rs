//! Scans and where they sit: no drawing, no file access.

// Not all wired yet (scores and layout positions wait for the aligner). Remove with it.
#![allow(dead_code)]

pub mod crop;
pub mod grid;
pub mod natsort;
pub mod piece;
pub mod sheet;
pub mod undo;
