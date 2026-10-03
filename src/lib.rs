//! The Junqi music engine and the tracker window.
//!
//! Songs are degree patterns in a key. A seeded sequencer turns them into notes, and the same
//! synth Junqi uses (FM, harmonic tables, plucked strings, bells, drums) plays them in one room.

pub mod dsp;
pub mod engine;
pub mod model;
pub mod pattern;
pub mod seq;
pub mod ui;
pub mod view;
pub mod voice;
