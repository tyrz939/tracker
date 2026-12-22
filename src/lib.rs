//! RT, a small tracker.
//!
//! Songs are degree patterns in a key. A seeded sequencer turns them into notes, and a
//! synth (FM, harmonic tables, plucked strings, bells, drums) plays them in one room,
//! or, for the Bootstrap songs, in their own longer space with an echo and a chorus.

pub mod demo_bg;
pub mod dsp;
pub mod dx;
pub mod editor;
pub mod engine;
pub mod ens;
pub mod hall;
pub mod model;
pub mod pattern;
pub mod phrase;
pub mod render;
pub mod score;
pub mod seq;
pub mod theme;
pub mod ui;
pub mod va;
pub mod view;
pub mod voice;

pub mod pack;
mod smp;
mod stage;
mod conv;
mod mixbus;
