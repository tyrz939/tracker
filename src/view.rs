//! What a pattern cell shows. The sequencer still decides the sound; this names the note
//! and effect the way a classic 90s tracker column does: `D-5 a47`, `--- ···`, `Dm  ···`.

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
    let is_dim = chord.third == Some(3) && chord.fifth == Some(6);
    let is_aug = chord.third == Some(4) && chord.fifth == Some(8);
    let qual = if chord.sus == 2 {
        "sus2"
    } else if chord.sus == 4 {
        "sus4"
    } else if is_dim {
        "°"
    } else if is_aug {
        "+"
    } else if third <= 3 {
        "m"
    } else {
        ""
    };
    let sev = if chord.seventh {
        if chord.sev == Some(11) { "M7" } else { "7" }
    } else {
        ""
    };
    let ninth = if chord.ninth { "9" } else { "" };
    let mut name = format!("{}{qual}{sev}{ninth}", ROOTS[root]);
    if chord.bass != 0 {
        let bass_pc = (tonic + chord.tone(mode, chord.bass)).rem_euclid(12) as usize;
        let inv = format!("/{}", ROOTS[bass_pc]);
        if name.chars().count() + inv.chars().count() <= 6 {
            name.push_str(&inv);
        }
    }
    name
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

#[derive(Clone, Debug)]
pub struct Cell {
    pub text: String,
    pub fx: String,
    pub raw: String,
    pub kind: CellKind,
}

impl Cell {
    fn rest() -> Cell {
        Cell {
            text: "...".into(),
            fx: String::new(),
            raw: ".".into(),
            kind: CellKind::Rest,
        }
    }
    fn hold(fx: String, raw: String) -> Cell {
        Cell {
            text: "---".into(),
            fx,
            raw,
            kind: CellKind::Hold,
        }
    }
}

/// Extracts a compact display string for the effect suffix of a raw token (e.g. `5:p:v46` -> `p:v46`).
pub fn fx_suffix(raw: &str) -> String {
    match raw.split_once(':') {
        Some((_, rest)) => rest.to_string(),
        None => String::new(),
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
    let alt_ix = alt.min(alts.len() - 1);
    let pat = &alts[alt_ix];
    let Some(&tok) = pat.get(step as usize) else {
        return Cell::rest();
    };
    let raw = sec
        .tokens
        .get(track)
        .and_then(|a| a.get(alt_ix))
        .and_then(|t| t.get(step as usize))
        .cloned()
        .unwrap_or_else(|| ".".into());
    let fx = fx_suffix(&raw);
    let chord = chord_at(song, sec, step);
    let base = 12 * (tr.octave + 1) + sec.tonic;
    match tok {
        Step::Rest => Cell {
            text: "...".into(),
            fx,
            raw,
            kind: CellKind::Rest,
        },
        Step::Hold => Cell::hold(fx, raw),
        Step::Note {
            deg,
            acc,
            oct,
            vel,
            maybe,
        } => {
            let midi = match tr.kind {
                TrackKind::Melody | TrackKind::Drum => {
                    base + pattern::degree(sec.mode, deg) + acc + 12 * oct
                }
                TrackKind::Bass => {
                    let Some(c) = chord else {
                        return Cell::rest();
                    };
                    let tone = if c.bass != 0 && deg % 7 == 0 {
                        let oct_off = 12 * (deg / 7) - if c.bass >= 4 { 12 } else { 0 };
                        c.tone(sec.mode, c.bass) + oct_off
                    } else {
                        c.tone(sec.mode, deg)
                    };
                    base + tone + acc + 12 * oct
                }
                _ => {
                    let Some(c) = chord else {
                        return Cell::rest();
                    };
                    base + c.tone(sec.mode, deg) + acc + 12 * oct
                }
            };
            let body = raw.split(':').next().unwrap_or_default();
            let label = if body.contains(['+', '_']) {
                body.into()
            } else {
                note_name(midi)
            };
            named(label, fx, raw, vel, maybe, false)
        }
        Step::Hit { vel, maybe } => match tr.kind {
            TrackKind::Chord => {
                let Some(c) = chord else {
                    return Cell::rest();
                };
                let mut text = chord_name(sec.tonic, c, sec.mode);
                if maybe {
                    text.push('~');
                }
                Cell {
                    text,
                    fx,
                    raw,
                    kind: kind_of(vel, maybe, true),
                }
            }
            TrackKind::Drift => Cell {
                text: if maybe { "~~".into() } else { "~".into() },
                fx,
                raw,
                kind: CellKind::Drift,
            },
            _ => {
                let midi = drum_midi(hz, sec.tonic);
                let body = raw.split(':').next().unwrap_or_default();
                let label = if body.contains(['+', '_']) {
                    body.into()
                } else {
                    note_name(midi)
                };
                named(label, fx, raw, vel, maybe, false)
            }
        },
    }
}

fn named(mut text: String, fx: String, raw: String, vel: f32, maybe: bool, chord: bool) -> Cell {
    if maybe {
        text.push('~');
    }
    Cell {
        text,
        fx,
        raw,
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

pub fn chord_at(_song: &SongData, sec: &SecData, step: u32) -> Option<Chord> {
    let bar = sec.bar.max(1);
    let i = ((step / bar) * 2 + (step % bar) * 2 / bar) as usize;
    sec.chords.get(i).copied()
}

/// Returns the chord name for `step` when it is the start of a bar or changes mid-bar.
pub fn chord_label_at(song: &SongData, sec: &SecData, step: u32) -> Option<String> {
    let cur = chord_at(song, sec, step)?;
    let bar = sec.bar.max(1);
    if step.is_multiple_of(bar) {
        return Some(chord_name(sec.tonic, cur, sec.mode));
    }
    if step > 0 {
        let prev = chord_at(song, sec, step - 1);
        if prev != Some(cur) {
            return Some(chord_name(sec.tonic, cur, sec.mode));
        }
    }
    None
}

/// A drum with no written pitch, tuned to the tonic nearest the instrument's own hz.
pub fn drum_midi(hz: f32, tonic: i32) -> i32 {
    let own = (69.0 + 12.0 * (hz.max(1.0) / 440.0).log2()).round() as i32;
    let up = (tonic - own).rem_euclid(12);
    if up <= 6 { own + up } else { own + up - 12 }
}

/// Converts a MIDI note number into the cleanest RT pattern token for `track` at `step`
/// (so QWERTY keyboard entry writes idiomatic scale/chord degrees like `5`, `#4'`, `b7,`).
pub fn midi_to_token(midi: i32, song: &SongData, sec: &SecData, track: usize, step: u32) -> String {
    let Some(tr) = song.tracks.get(track) else {
        return "1".into();
    };
    if matches!(tr.kind, TrackKind::Chord | TrackKind::Drift) {
        return "x".into();
    }
    let base = 12 * (tr.octave + 1) + sec.tonic;
    let rel = midi - base;
    let chord = chord_at(song, sec, step);
    let target_semis = |deg: i32| -> i32 {
        match tr.kind {
            TrackKind::Melody | TrackKind::Drum => pattern::degree(sec.mode, deg),
            _ => chord
                .map(|c| c.tone(sec.mode, deg))
                .unwrap_or_else(|| pattern::degree(sec.mode, deg)),
        }
    };
    // Prefer an exact diatonic match (acc = 0) with minimal octave marks, then # / b.
    let mut best: Option<(i32, i32, i32, i32)> = None; // (score, deg, acc, oct)
    for oct in -3..=3 {
        for deg in 0..15 {
            let base_semi = target_semis(deg) + 12 * oct;
            let diff = rel - base_semi;
            if diff.abs() <= 1 {
                // Score: prefer acc==0 heavily, then minimal |oct|, then deg in 0..7.
                let score =
                    diff.abs() * 100 + oct.abs() * 10 + if deg >= 7 { 5 } else { 0 } + deg / 7;
                if best.is_none_or(|b| score < b.0) {
                    best = Some((score, deg, diff, oct));
                }
            }
        }
    }
    let (_, deg, acc, oct) = best.unwrap_or((0, 0, 0, 0));
    let mut out = String::new();
    match acc {
        1 => out.push('#'),
        -1 => out.push('b'),
        _ => {}
    }
    out.push_str(&(deg + 1).to_string());
    if oct > 0 {
        for _ in 0..oct {
            out.push('\'');
        }
    } else if oct < 0 {
        for _ in 0..(-oct) {
            out.push(',');
        }
    }
    out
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

    #[test]
    fn midi_to_token_round_trips_in_key() {
        let lib = crate::engine::library();
        let song_m = lib
            .songs
            .iter()
            .find(|s| s.name == "demo-01-cracktro")
            .unwrap();
        let song = SongData::new(song_m, &|_| 0);
        let sec = &song.sections[0];
        // Track 0 is melody in A minor, octave 4 -> base is A4 = MIDI 69.
        for midi in [57, 60, 64, 69, 70, 71, 72, 76, 81] {
            let tok = midi_to_token(midi, &song, sec, 0, 0);
            let parsed = pattern::parse(&tok, TrackKind::Melody).unwrap();
            let Step::Note { deg, acc, oct, .. } = parsed[0] else {
                panic!("expected note for {tok}");
            };
            let base = 12 * (song.tracks[0].octave + 1) + song.tonic;
            let back = base + pattern::degree(song.mode, deg) + acc + 12 * oct;
            assert_eq!(back, midi, "midi {midi} -> tok {tok} -> {back}");
        }
    }
}
