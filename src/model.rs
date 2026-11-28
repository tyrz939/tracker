//! Instruments and songs.
//!
//! A song is a key, a mode, and tracks whose patterns are degrees of that key. The sequencer
//! turns those degrees into notes; the instruments say how each note is synthesised.

use std::collections::BTreeMap;

use serde::Deserialize;

/// A state-variable filter's response.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FilterKind {
    #[default]
    Lp,
    Bp,
    Hp,
}

/// Which synthesis an instrument uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VoiceKind {
    /// Two modulators into one carrier, each index with its own decay.
    #[default]
    Fm,
    /// Additive: harmonics summed into band-limited tables at boot, played with unison.
    Table,
    /// Karplus-Strong.
    Pluck,
    /// Inharmonic modes: a bell, a bar, a glass.
    Bell,
    /// A pitched membrane: a sine that falls, with a noise click.
    Drum,
    /// Filtered noise.
    Noise,
    /// Up to six sine operators, each with its own envelope, one into another (`ops`).
    Dx,
    /// A virtual analog oscillator: a band-limited saw, pulse, triangle or hard-synced saw (`va`).
    Va,
}

/// An envelope in milliseconds; `s` is a level (0 to 1).
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Env {
    pub a: f32,
    pub d: f32,
    pub s: f32,
    pub r: f32,
}

impl Default for Env {
    fn default() -> Env {
        Env {
            a: 5.0,
            d: 300.0,
            s: 0.7,
            r: 300.0,
        }
    }
}

/// The filter an instrument's voice runs through.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct InstFilter {
    pub kind: FilterKind,
    /// Hz at middle C with no envelope.
    pub cutoff: f32,
    pub q: f32,
    /// Octaves the cutoff opens at the attack, falling back over `env_ms`.
    pub env: f32,
    pub env_ms: f32,
    /// 0: the cutoff stays put; 1: it follows the note.
    pub key: f32,
    /// Octaves a louder note opens it.
    pub vel: f32,
    /// A slow wobble: rate Hz, depth octaves.
    pub lfo: [f32; 2],
}

impl Default for InstFilter {
    fn default() -> InstFilter {
        InstFilter {
            kind: FilterKind::Lp,
            cutoff: 2000.0,
            q: 0.707,
            env: 0.0,
            env_ms: 300.0,
            key: 0.5,
            vel: 0.5,
            lfo: [0.0, 0.0],
        }
    }
}

/// An instrument the sequencer plays.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Instrument {
    pub name: String,
    pub voice: VoiceKind,
    pub env: Env,
    pub gain: f32,
    /// Reverb send, 0 to 1.
    pub send: f32,
    /// Send to the music's ping-pong echo, 0 to 1.
    pub echo: f32,
    /// Send to the stereo chorus, 0 to 1.
    pub chorus: f32,
    pub filter: Option<InstFilter>,
    /// Rate Hz, depth semitones, delay ms.
    pub vibrato: [f32; 3],
    pub ratio: f32,
    pub index: f32,
    /// The index falls to `index * index_sustain` over this.
    pub index_ms: f32,
    pub index_sustain: f32,
    /// A second modulator (a tine, a chiff): ratio, index, decay ms.
    pub mod2: [f32; 3],
    pub feedback: f32,
    /// Harmonic amplitudes from the first (at most 32); empty: `1 / n^rolloff` for `partials`.
    pub harmonics: Vec<f32>,
    pub rolloff: f32,
    pub partials: u8,
    pub odd: bool,
    /// Voices per note (at most 7: a supersaw), spread `detune` cents.
    pub unison: u8,
    pub detune: f32,
    /// How far across the stereo field the unison voices spread, 0 to 1.
    pub spread: f32,
    /// A table voice as a pulse: the table less itself `pw` of a cycle later.
    /// 0 is off, 0.5 a square.
    pub pw: f32,
    /// The pulse width's slow sweep: rate Hz, depth (a fraction of a cycle).
    pub pwm: [f32; 2],
    /// A slow swell in level: rate Hz, depth 0 to 1.
    pub trem: [f32; 2],
    /// The filter, pulse and swell follow the song's clock, so a sequence shares one sweep.
    pub sync: bool,
    /// Breath noise under the tone, 0 to 1.
    pub breath: f32,
    /// Formant bands laid over the tone: [Hz, q, gain].
    pub formants: Vec<[f32; 3]>,
    pub bright: f32,
    /// Seconds to fall 60 dB at middle C.
    pub sustain_s: f32,
    /// Where the string is plucked, 0 to 0.5.
    pub pick: f32,
    /// [ratio, amplitude, decay seconds] per mode (at most 16).
    pub modes: Vec<[f32; 3]>,
    /// Hz between the two halves of each mode: the bell's slow beating.
    pub beat: f32,
    /// The strike's noise, 0 to 1.
    pub strike: f32,
    /// Semitones the pitch falls from, over `drop_ms`.
    pub drop: f32,
    pub drop_ms: f32,
    pub click: f32,
    /// A drum's own pitch in Hz, when the pattern names no note.
    pub hz: f32,
    /// A `dx` voice's operators (at most 6). A higher one feeds a lower one or the output.
    pub ops: Vec<crate::dx::Op>,
    /// A `va` voice's oscillator. `pw`, `pwm`, `unison`, `detune` and `spread` apply to it too.
    pub va: crate::va::Va,
}

impl Default for Instrument {
    fn default() -> Instrument {
        Instrument {
            name: String::new(),
            voice: VoiceKind::Fm,
            env: Env::default(),
            gain: 1.0,
            send: 0.25,
            echo: 0.0,
            chorus: 0.0,
            filter: None,
            vibrato: [0.0, 0.0, 0.0],
            ratio: 1.0,
            index: 1.0,
            index_ms: 400.0,
            index_sustain: 0.3,
            mod2: [0.0, 0.0, 0.0],
            feedback: 0.0,
            harmonics: Vec::new(),
            rolloff: 1.0,
            partials: 12,
            odd: false,
            unison: 1,
            detune: 0.0,
            spread: 0.6,
            pw: 0.0,
            pwm: [0.0, 0.0],
            trem: [0.0, 0.0],
            sync: false,
            breath: 0.0,
            formants: Vec::new(),
            bright: 0.5,
            sustain_s: 3.0,
            pick: 0.2,
            modes: Vec::new(),
            beat: 0.0,
            strike: 0.0,
            drop: 0.0,
            drop_ms: 60.0,
            click: 0.0,
            hz: 60.0,
            ops: Vec::new(),
            va: crate::va::Va::default(),
        }
    }
}

/// A song's scale.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Major,
    Minor,
    Dorian,
    Phrygian,
    Lydian,
    Mixolydian,
    /// Harmonic minor.
    Harmonic,
    Locrian,
}

impl Mode {
    /// Semitones above the root of each degree.
    pub const fn steps(self) -> [i32; 7] {
        match self {
            Mode::Major => [0, 2, 4, 5, 7, 9, 11],
            Mode::Minor => [0, 2, 3, 5, 7, 8, 10],
            Mode::Dorian => [0, 2, 3, 5, 7, 9, 10],
            Mode::Phrygian => [0, 1, 3, 5, 7, 8, 10],
            Mode::Lydian => [0, 2, 4, 6, 7, 9, 11],
            Mode::Mixolydian => [0, 2, 4, 5, 7, 9, 10],
            Mode::Harmonic => [0, 2, 3, 5, 7, 8, 11],
            Mode::Locrian => [0, 1, 3, 5, 6, 8, 10],
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Mode::Major => "major",
            Mode::Minor => "minor",
            Mode::Dorian => "dorian",
            Mode::Phrygian => "phrygian",
            Mode::Lydian => "lydian",
            Mode::Mixolydian => "mixolydian",
            Mode::Harmonic => "harmonic minor",
            Mode::Locrian => "locrian",
        }
    }
}

/// How a track reads its pattern.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrackKind {
    /// Digits are degrees of the key.
    #[default]
    Melody,
    /// `x` sounds the bar's chord, voiced near the track's octave.
    Chord,
    /// Digits are degrees above the chord's root (1 root, 3 third, 5 fifth, 8 octave).
    Bass,
    /// As `bass`, higher: an arpeggio over the chord.
    Arp,
    /// `x` a hit, `X` an accent, `o` a ghost; digits pitch it by degrees of the key.
    Drum,
    /// Generative: notes from `pool` at seeded intervals; the pattern says where it may play.
    Drift,
}

/// A drift track's rules.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Drift {
    /// Chord degrees it picks from ("1 3 5 8 9").
    pub pool: String,
    /// Steps between notes, least and most.
    pub gap: [u32; 2],
    /// Steps a note lasts, least and most.
    pub len: [u32; 2],
}

/// One part of a song.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Track {
    pub name: String,
    pub inst: String,
    /// Instruments the seed may play the part on instead (one is picked per seed).
    #[serde(default)]
    pub alt: Vec<String>,
    pub kind: TrackKind,
    /// The octave degree 1 sits in (4 is middle C's).
    #[serde(default = "octave_default")]
    pub octave: i32,
    #[serde(default = "vel_default")]
    pub vel: f32,
    #[serde(default)]
    pub pan: f32,
    /// A chord track's notes (3 or 4).
    #[serde(default = "voices_default")]
    pub voices: u8,
    /// How much of each step a note sounds before its release when the next token is not `-`.
    #[serde(default = "gate_default")]
    pub gate: f32,
    #[serde(default)]
    pub drift: Option<Drift>,
}

fn octave_default() -> i32 {
    4
}

fn vel_default() -> f32 {
    0.8
}

fn voices_default() -> u8 {
    4
}

fn gate_default() -> f32 {
    0.9
}

/// A pattern, or several the seed picks between.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum Pattern {
    One(String),
    Alts(Vec<String>),
}

impl Pattern {
    pub fn alts(&self) -> Vec<&str> {
        match self {
            Pattern::One(s) => vec![s.as_str()],
            Pattern::Alts(v) => v.iter().map(String::as_str).collect(),
        }
    }
}

/// A run of bars with its chords and what each track plays over them.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Section {
    pub bars: u32,
    /// One token a bar, or `a/b` for two chords in a bar.
    pub chords: String,
    pub play: BTreeMap<String, Pattern>,
}

/// A piece of music.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Song {
    pub name: String,
    /// What it is for, in a line.
    pub mood: String,
    /// Where it was written to play, when it came from a game. The tracker plays it either way.
    #[serde(default)]
    pub scenes: Vec<String>,
    /// Seconds of silence a director may leave after it. Playback ignores this.
    #[serde(default = "gap_default")]
    pub gap_s: [f32; 2],
    /// The tonic's name: C, C#, Db, ... B.
    pub key: String,
    pub mode: Mode,
    /// Ticks (1/60 s) a step lasts.
    pub step_ticks: u32,
    /// Steps in a bar.
    pub bar: u32,
    #[serde(default = "one")]
    pub gain: f32,
    /// Loops until stopped; otherwise plays its form once and rings out.
    #[serde(default = "looped_default")]
    pub looped: bool,
    #[serde(default)]
    pub humanize_ms: f32,
    /// Decibels under a reference loudness. The song files carry it; playback uses `gain`.
    #[serde(default)]
    #[allow(dead_code)]
    pub under: f32,
    pub tracks: Vec<Track>,
    pub sections: BTreeMap<String, Section>,
    /// Orders of sections ("A A B A"); the seed picks one, and each loop may pick again.
    pub forms: Vec<String>,
    /// The space it plays in. `space` is set when the song named one; otherwise the room is used.
    #[serde(default)]
    pub fx: SongFx,
    /// The song asked for its own reverb and echo. Not written in the file.
    #[serde(default, skip)]
    pub space: bool,
}

/// A song's space: the music reverb's tail and the echo's time, tempo-synced.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SongFx {
    /// Seconds the reverb's tail takes to fall 60 dB.
    pub reverb_s: f32,
    /// Steps between echoes (1.5: a dotted step).
    pub echo_steps: f32,
    /// How much of each echo comes round again, 0 to 0.9.
    pub echo_feedback: f32,
    /// The echoes' top end, Hz.
    pub echo_tone: f32,
}

impl Default for SongFx {
    fn default() -> SongFx {
        SongFx {
            reverb_s: 6.0,
            echo_steps: 3.0,
            echo_feedback: 0.45,
            echo_tone: 3200.0,
        }
    }
}

fn one() -> f32 {
    1.0
}

fn looped_default() -> bool {
    true
}

fn gap_default() -> [f32; 2] {
    [40.0, 120.0]
}

/// The instruments and songs the tracker plays.
#[derive(Clone, Debug, Default)]
pub struct Library {
    pub instruments: Vec<Instrument>,
    pub songs: Vec<Song>,
}

/// A tonic's pitch class, 0 for C.
pub fn pitch_class(name: &str) -> Option<i32> {
    let mut ch = name.chars();
    let base: i32 = match ch.next()? {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let acc = match ch.as_str() {
        "" => 0,
        "#" => 1,
        "b" => -1,
        _ => return None,
    };
    Some((base + acc).rem_euclid(12))
}

/// FNV-1a of a name. The sequencer mixes it into the seed so each song draws its own choices.
pub fn hash_name(s: &str) -> u32 {
    s.bytes().fold(0x811c_9dc5u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    })
}

/// Everything wrong with a library. Empty when it is sound.
pub fn check(lib: &Library) -> Vec<String> {
    let mut errs = Vec::new();
    let mut inst_names: Vec<&str> = Vec::new();
    for i in &lib.instruments {
        if inst_names.contains(&i.name.as_str()) {
            errs.push(format!("instrument {}: named twice", i.name));
        }
        inst_names.push(&i.name);
        if i.harmonics.len() > 32 || i.modes.len() > 16 || i.formants.len() > 4 {
            errs.push(format!(
                "instrument {}: too many harmonics, modes or formants",
                i.name
            ));
        }
        if i.unison > 7 || !(0.0..=0.95).contains(&i.pw) {
            errs.push(format!(
                "instrument {}: unison is at most 7 and pw 0 to 0.95",
                i.name
            ));
        }
        if [i.send, i.echo, i.chorus]
            .iter()
            .any(|x| !(0.0..=1.0).contains(x))
        {
            errs.push(format!(
                "instrument {}: send, echo and chorus are 0 to 1",
                i.name
            ));
        }
        if i.voice == VoiceKind::Dx {
            if let Err(e) = crate::dx::check(&i.ops) {
                errs.push(format!("instrument {}: {e}", i.name));
            }
        }
        if i.voice == VoiceKind::Bell && i.modes.is_empty() {
            errs.push(format!("instrument {}: a bell needs modes", i.name));
        }
        if i.env.a < 0.0 || i.env.r < 0.0 || !(0.0..=1.0).contains(&i.env.s) {
            errs.push(format!("instrument {}: envelope out of range", i.name));
        }
    }
    let mut song_names: Vec<&str> = Vec::new();
    for s in &lib.songs {
        let who = format!("song {}", s.name);
        if song_names.contains(&s.name.as_str()) {
            errs.push(format!("{who}: named twice"));
        }
        song_names.push(&s.name);
        if pitch_class(&s.key).is_none() {
            errs.push(format!("{who}: key {} is not a note", s.key));
        }
        if s.step_ticks == 0 || s.bar == 0 {
            errs.push(format!("{who}: step_ticks and bar must be over 0"));
        }
        if s.gap_s[0] < 0.0 || s.gap_s[0] > s.gap_s[1] {
            errs.push(format!("{who}: gap_s is [least, most] seconds"));
        }
        if s.space {
            let fx = s.fx;
            let echo_s = fx.echo_steps * s.step_ticks as f32 / 60.0;
            if !(0.2..=30.0).contains(&fx.reverb_s)
                || !(0.0..=0.9).contains(&fx.echo_feedback)
                || fx.echo_steps <= 0.0
                || echo_s > crate::dsp::ECHO_MAX_S
            {
                errs.push(format!(
                    "{who}: fx: reverb_s 0.2 to 30, echo_feedback 0 to 0.9, the echo at most {} s",
                    crate::dsp::ECHO_MAX_S
                ));
            }
        }
        if s.forms.is_empty() {
            errs.push(format!("{who}: no forms"));
        }
        for t in &s.tracks {
            for n in std::iter::once(&t.inst).chain(&t.alt) {
                if !inst_names.contains(&n.as_str()) {
                    errs.push(format!("{who} track {}: no instrument {n}", t.name));
                }
            }
            if t.kind == TrackKind::Drift && t.drift.is_none() {
                errs.push(format!(
                    "{who} track {}: a drift track needs its drift",
                    t.name
                ));
            }
            if let Some(d) = &t.drift {
                if d.gap[0] == 0 || d.gap[0] > d.gap[1] || d.len[0] == 0 || d.len[0] > d.len[1] {
                    errs.push(format!(
                        "{who} track {}: drift gap and len are [least, most], over 0",
                        t.name
                    ));
                }
                if let Err(e) = crate::pattern::degrees(&d.pool) {
                    errs.push(format!("{who} track {}: drift pool: {e}", t.name));
                }
            }
        }
        for form in &s.forms {
            for sec in form.split_whitespace() {
                if !s.sections.contains_key(sec) {
                    errs.push(format!("{who}: form {form:?} names no section {sec}"));
                }
            }
        }
        for (name, sec) in &s.sections {
            let steps = sec.bars * s.bar;
            match crate::pattern::chords(&sec.chords, s.mode) {
                Ok(c) if c.len() as u32 != sec.bars * 2 => {
                    errs.push(format!(
                        "{who} section {name}: {} bars but chords for {}",
                        sec.bars,
                        c.len() / 2
                    ));
                }
                Ok(_) => {}
                Err(e) => errs.push(format!("{who} section {name} chords: {e}")),
            }
            for (track, pat) in &sec.play {
                let Some(t) = s.tracks.iter().find(|t| &t.name == track) else {
                    errs.push(format!("{who} section {name}: no track {track}"));
                    continue;
                };
                for (k, alt) in pat.alts().into_iter().enumerate() {
                    if let Err(e) = crate::pattern::parse_fx(alt) {
                        errs.push(format!("{who} section {name} {track} ({k}): {e}"));
                    }
                    match crate::pattern::parse(alt, t.kind) {
                        Ok(v) if v.len() as u32 != steps => errs.push(format!(
                            "{who} section {name} {track} ({k}): {} steps, the section has {steps}",
                            v.len()
                        )),
                        Ok(_) => {}
                        Err(e) => errs.push(format!("{who} section {name} {track} ({k}): {e}")),
                    }
                }
            }
        }
    }
    errs
}
