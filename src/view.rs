//! What a pattern cell shows. The sequencer still decides the sound; this only names the note
//! the way a tracker column would: `D-5`, `---`, `Dm`.

use crate::model::{Mode, TrackKind};
use crate::pattern::{self, Chord, Step};
use crate::seq::{SecData, SongData};

const NAMES: [&str; 12] = [
    "C-", "C#", "D-", "D#", "E-", "F-", "F#", "G-", "G#", "A-", "A#", "B-",
];
const ROOTS: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

/// A tracker's note name. MIDI 60 is `C-4`.
pub fn note_name(midi: i32) -> String {
    let pc = midi.rem_euclid(12) as usize;
    let oct = midi.div_euclid(12) - 1;
    format!("{}{oct}", NAMES[pc])
}

pub fn chord_name(tonic: i32, chord: Chord, mode: Mode) -> String {
    let root = (tonic + chord.root(mode)).rem_euclid(12) as usize;
    let third = chord.tone(mode, 2) - chord.tone(mode, 0);
    let qual = match chord.sus {
        2 => "sus2",
        4 => "sus4",
        _ if third <= 3 => "m",
        _ => "",
    };
    let sev = if chord.seventh { "7" } else { "" };
    format!("{}{qual}{sev}", ROOTS[root])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellKind {
    Rest,
    Hold,
    Note,
    Accent,
    Soft,
    Chord,
    Drift,
}

pub struct Cell {
    pub text: String,
    pub kind: CellKind,
}

impl Cell {
    fn rest() -> Cell {
        Cell {
            text: "···".into(),
            kind: CellKind::Rest,
        }
    }
    fn hold() -> Cell {
        Cell {
            text: "---".into(),
            kind: CellKind::Hold,
        }
    }
}

/// The cell at `step` of `track`. `alt` is which pattern the seed picked. `hz` is the
/// instrument's own pitch, used when a drum hit names no note.
pub fn cell(song: &SongData, sec: &SecData, track: usize, step: u32, alt: usize, hz: f32) -> Cell {
    let Some(tr) = song.tracks.get(track) else {
        return Cell::rest();
    };
    let Some(alts) = sec.pats.get(track) else {
        return Cell::rest();
    };
    if alts.is_empty() {
        return Cell::rest();
    }
    let pat = &alts[alt.min(alts.len() - 1)];
    let Some(&tok) = pat.get(step as usize) else {
        return Cell::rest();
    };
    let chord = chord_at(song, sec, step);
    let base = 12 * (tr.octave + 1) + song.tonic;
    match tok {
        Step::Rest => Cell::rest(),
        Step::Hold => Cell::hold(),
        Step::Note {
            deg,
            acc,
            oct,
            vel,
            maybe,
        } => {
            let midi = match tr.kind {
                TrackKind::Melody | TrackKind::Drum => {
                    base + pattern::degree(song.mode, deg) + acc + 12 * oct
                }
                _ => {
                    let Some(c) = chord else {
                        return Cell::rest();
                    };
                    base + c.tone(song.mode, deg) + acc + 12 * oct
                }
            };
            named(note_name(midi), vel, maybe, false)
        }
        Step::Hit { vel, maybe } => match tr.kind {
            TrackKind::Chord => {
                let Some(c) = chord else {
                    return Cell::rest();
                };
                let mut text = chord_name(song.tonic, c, song.mode);
                if maybe {
                    text.push('~');
                }
                Cell {
                    text,
                    kind: kind_of(vel, maybe, true),
                }
            }
            TrackKind::Drift => Cell {
                text: if maybe { "~~".into() } else { "~".into() },
                kind: CellKind::Drift,
            },
            _ => {
                let midi = drum_midi(hz, song.tonic);
                named(note_name(midi), vel, maybe, false)
            }
        },
    }
}

fn named(mut text: String, vel: f32, maybe: bool, chord: bool) -> Cell {
    if maybe {
        text.push('~');
    }
    Cell {
        text,
        kind: kind_of(vel, maybe, chord),
    }
}

fn kind_of(vel: f32, maybe: bool, chord: bool) -> CellKind {
    if chord {
        CellKind::Chord
    } else if maybe {
        CellKind::Soft
    } else if vel >= 1.2 {
        CellKind::Accent
    } else if vel <= 0.6 {
        CellKind::Soft
    } else {
        CellKind::Note
    }
}

fn chord_at(song: &SongData, sec: &SecData, step: u32) -> Option<Chord> {
    let bar = song.bar.max(1);
    let i = ((step / bar) * 2 + (step % bar) * 2 / bar) as usize;
    sec.chords.get(i).copied()
}

/// A drum with no written pitch, tuned to the tonic nearest the instrument's own hz.
fn drum_midi(hz: f32, tonic: i32) -> i32 {
    let own = (69.0 + 12.0 * (hz.max(1.0) / 440.0).log2()).round() as i32;
    let up = (tonic - own).rem_euclid(12);
    if up <= 6 { own + up } else { own + up - 12 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_names_are_tracker_names() {
        assert_eq!(note_name(60), "C-4");
        assert_eq!(note_name(61), "C#4");
        assert_eq!(note_name(74), "D-5");
        assert_eq!(note_name(59), "B-3");
    }

    #[test]
    fn a_minor_one_chord_is_minor() {
        let c = pattern::chords("1", Mode::Minor).unwrap()[0];
        assert_eq!(chord_name(2, c, Mode::Minor), "Dm");
        let major = pattern::chords("5M", Mode::Minor).unwrap()[0];
        assert_eq!(chord_name(2, major, Mode::Minor), "A");
    }
}
