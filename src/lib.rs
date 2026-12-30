//! RT, a small tracker.
//!
//! Songs are degree patterns in a key. A seeded sequencer turns them into notes, and a
//! synth (FM, harmonic tables, plucked strings, bells, drums) plays them in one room,
//! or, for the Bootstrap songs, in their own longer space with an echo and a chorus.
//!
//! Features: `gui` (default) is the desktop tracker, `orch` the orchestral banks and their
//! halls, `p3` the lean player for a Pentium III (`docs/p3.md`).

#[cfg(feature = "p3")]
pub mod alsa_raw;
#[cfg(feature = "p3")]
pub mod audigy;
#[cfg(feature = "p3")]
pub mod capi;
#[cfg(feature = "gui")]
pub mod demo_bg;
pub mod dsp;
pub mod dx;
#[cfg(feature = "gui")]
pub mod editor;
pub mod engine;
pub mod ens;
#[cfg(feature = "p3")]
pub mod fastfx;
#[cfg(feature = "p3")]
pub mod fx8010;
#[cfg(feature = "orch")]
pub mod hall;
pub mod measure;
pub mod model;
pub mod pattern;
pub mod phrase;
#[cfg(feature = "p3")]
pub mod player;
#[cfg(feature = "orch")]
pub mod render;
#[cfg(feature = "orch")]
pub mod score;
pub mod seq;
#[cfg(feature = "p3")]
pub mod simd;
#[cfg(feature = "gui")]
pub mod theme;
#[cfg(feature = "gui")]
pub mod ui;
pub mod va;
pub mod view;
pub mod voice;

#[cfg(feature = "orch")]
mod conv;
mod mixbus;
pub mod pack;
mod smp;
mod stage;
