//! The sequencer. A step is a whole number of ticks, and a tick is 1/60 s. It is deterministic:
//! the seed picks the form, the patterns and the instruments, and each loop draws its small
//! changes (a note that may or may not sound, a drift's wanderings) from the seed and the loop
//! number, so the same seed always plays the same way.

use crate::dsp::Rng;
use crate::model::{Mode, Song, SongFx, Stage, TrackKind};
use crate::pattern::{self, Chord, Fx, Step};
use crate::phrase;
use crate::voice::{Curve, Prepared, Voice, VoiceFx};

/// How playback handles the end of a section or song.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoopMode {
    /// Follow the song file's `looped` flag.
    #[default]
    SongDefault,
    /// Always loop the full song.
    LoopSong,
    /// Loop the current section indefinitely (ideal for composing/mixing).
    LoopSection,
    /// Play through once and ring out.
    PlayOnce,
}

impl LoopMode {
    pub fn label(self) -> &'static str {
        match self {
            LoopMode::SongDefault => "AUTO",
            LoopMode::LoopSong => "SONG",
            LoopMode::LoopSection => "SECT",
            LoopMode::PlayOnce => "ONCE",
        }
    }

    pub fn next(self) -> LoopMode {
        match self {
            LoopMode::SongDefault => LoopMode::LoopSong,
            LoopMode::LoopSong => LoopMode::LoopSection,
            LoopMode::LoopSection => LoopMode::PlayOnce,
            LoopMode::PlayOnce => LoopMode::SongDefault,
        }
    }
}

/// A track ready to play.
#[derive(Clone, Debug)]
pub struct TrackData {
    pub bus: usize,
    pub art: Option<&'static str>,
    pub name: String,
    pub kind: TrackKind,
    /// The instrument and its alternatives, by index into the engine's instruments.
    pub insts: Vec<usize>,
    pub octave: i32,
    pub vel: f32,
    pub pan: f32,
    pub depth: f32,
    pub mono: bool,
    pub voices: u8,
    pub gate: f32,
    pub drift: Option<(Vec<i32>, [u32; 2], [u32; 2])>,
}

/// A section ready to play.
#[derive(Clone, Debug)]
pub struct SecData {
    pub bpm: Option<f32>,
    pub beat: u32,
    pub pauses: Vec<u16>,
    pub cells: Vec<Vec<Vec<Vec<Step>>>>,
    pub name: String,
    pub bars: u32,
    pub tonic: i32,
    pub mode: Mode,
    pub bar: u32,
    pub step_ticks: u32,
    /// Per-step tempo multiplier (empty when no `tempo` lane was written).
    pub tempo: Vec<f32>,
    pub tempo_text: Option<String>,
    /// Two a bar.
    pub chords: Vec<Chord>,
    /// The progression as written (`1 47 6 5`).
    pub chords_text: String,
    /// Per track: its patterns (empty: the track rests here).
    pub pats: Vec<Vec<Vec<Step>>>,
    /// The same patterns as written, bar lines dropped, for the grid.
    pub tokens: Vec<Vec<Vec<String>>>,
    /// Per track, per pattern: each step's effect (empty when the pattern has none).
    pub fx: Vec<Vec<Vec<Fx>>>,
}

/// A song ready to play.
#[derive(Clone, Debug)]
pub struct SongData {
    pub early: bool,
    pub bpm_value: Option<f32>,
    pub hall: Option<crate::model::HallSpec>,
    pub perform: Option<crate::model::Perform>,
    pub name: String,
    pub mood: String,
    pub key: String,
    pub tonic: i32,
    pub mode: Mode,
    pub step_ticks: u32,
    pub bar: u32,
    pub gain: f32,
    pub looped: bool,
    pub humanize_ms: f32,
    /// Its own reverb and echo, when it asked for them.
    pub space: bool,
    pub fx: SongFx,
    pub polyphony: Option<u32>,
    pub stage: Option<Stage>,
    pub tracks: Vec<TrackData>,
    pub sections: Vec<SecData>,
    pub forms: Vec<Vec<usize>>,
}

impl SongData {
    /// Compiles a checked song against the engine's instrument list.
    pub fn new(s: &Song, inst_index: &dyn Fn(&str) -> usize) -> SongData {
        let tracks: Vec<TrackData> = s
            .tracks
            .iter()
            .map(|t| {
                let (seat_pan, seat_depth) = t
                    .seat
                    .as_deref()
                    .and_then(crate::model::seat)
                    .unwrap_or((0.0, 0.0));
                let pan = if t.pan != 0.0 { t.pan } else { seat_pan };
                let depth = if t.depth != 0.0 { t.depth } else { seat_depth };
                TrackData {
                    bus: crate::mixbus::index(t.bus.as_deref(), t.seat.as_deref()),
                    art: t.art.as_deref().and_then(pattern::art),
                    name: t.name.clone(),
                    kind: t.kind,
                    insts: std::iter::once(&t.inst)
                        .chain(&t.alt)
                        .map(|n| inst_index(n))
                        .collect(),
                    octave: t.octave,
                    vel: t.vel,
                    pan,
                    depth,
                    mono: t.mono,
                    voices: t.voices,
                    gate: t.gate,
                    drift: t
                        .drift
                        .as_ref()
                        .map(|d| (pattern::degrees(&d.pool).unwrap_or_default(), d.gap, d.len)),
                }
            })
            .collect();
        let names: Vec<&String> = s.sections.keys().collect();
        let sections = s
            .sections
            .iter()
            .map(|(name, sec)| {
                let sec_bar = s.sec_bar(sec);
                let sec_ticks = s.sec_ticks(sec);
                let sec_mode = s.sec_mode(sec);
                let sec_tonic = s.sec_tonic(sec);
                let tempo = sec
                    .tempo
                    .as_deref()
                    .and_then(|t| pattern::tempo(t, sec.bars, sec_bar).ok())
                    .unwrap_or_default();
                let mut pauses = vec![0; (sec_bar * sec.bars) as usize];
                if let Some(t) = &sec.tempo
                    && let Ok(tokens) = pattern::expand(t)
                {
                    for (b, tok) in tokens.iter().enumerate() {
                        for (i, a) in tok.split('/').enumerate() {
                            let idx = b * sec_bar as usize
                                + i * sec_bar as usize / tok.split('/').count();
                            if let Some((_, ms)) = a.split_once('+')
                                && let Some(p) = pauses.get_mut(idx)
                            {
                                *p = ms.parse().unwrap_or(0)
                            }
                        }
                    }
                }
                SecData {
                    bpm: sec.bpm.or(s.bpm),
                    beat: sec.beat.or(s.beat).unwrap_or(4).max(1),
                    pauses,
                    cells: tracks
                        .iter()
                        .map(|t| {
                            sec.play.get(&t.name).map_or_else(Vec::new, |p| {
                                p.alts()
                                    .iter()
                                    .map(|a| {
                                        pattern::expand(a)
                                            .unwrap_or_default()
                                            .iter()
                                            .map(|tok| {
                                                if tok
                                                    .split(':')
                                                    .next()
                                                    .unwrap()
                                                    .contains(['+', '_'])
                                                {
                                                    pattern::cell(tok, t.kind).unwrap_or_default()
                                                } else {
                                                    vec![]
                                                }
                                            })
                                            .collect()
                                    })
                                    .collect()
                            })
                        })
                        .collect(),
                    name: name.clone(),
                    bars: sec.bars,
                    tonic: sec_tonic,
                    mode: sec_mode,
                    bar: sec_bar,
                    step_ticks: sec_ticks,
                    tempo,
                    tempo_text: sec.tempo.clone(),
                    chords: pattern::chords(&sec.chords, sec_mode).unwrap_or_default(),
                    chords_text: sec.chords.clone(),
                    pats: tracks
                        .iter()
                        .map(|t| {
                            sec.play.get(&t.name).map_or_else(Vec::new, |p| {
                                p.alts()
                                    .into_iter()
                                    .map(|a| pattern::parse(a, t.kind).unwrap_or_default())
                                    .collect()
                            })
                        })
                        .collect(),
                    tokens: tracks
                        .iter()
                        .map(|t| {
                            sec.play.get(&t.name).map_or_else(Vec::new, |p| {
                                p.alts()
                                    .into_iter()
                                    .map(|a| {
                                        pattern::expand(a)
                                            .unwrap_or_default()
                                            .into_iter()
                                            .map(str::to_string)
                                            .collect()
                                    })
                                    .collect()
                            })
                        })
                        .collect(),
                    fx: tracks
                        .iter()
                        .map(|t| {
                            sec.play.get(&t.name).map_or_else(Vec::new, |p| {
                                p.alts()
                                    .into_iter()
                                    .map(|a| {
                                        if a.contains(':') {
                                            pattern::parse_fx(a).unwrap_or_default()
                                        } else {
                                            Vec::new()
                                        }
                                    })
                                    .collect()
                            })
                        })
                        .collect(),
                }
            })
            .collect();
        let forms = s
            .forms
            .iter()
            .map(|f| {
                f.split_whitespace()
                    .filter_map(|n| names.iter().position(|x| x.as_str() == n))
                    .collect()
            })
            .collect();
        SongData {
            early: s.sections.values().any(|sec| {
                sec.play.values().any(|p| {
                    p.alts()
                        .iter()
                        .any(|a| a.contains(":<") || a.contains(":t-"))
                })
            }),
            bpm_value: s.bpm,
            hall: s.hall.clone(),
            perform: s.perform,
            name: s.name.clone(),
            mood: s.mood.clone(),
            key: s.key.clone(),
            tonic: crate::model::pitch_class(&s.key).unwrap_or(0),
            mode: s.mode,
            step_ticks: s.step_ticks,
            bar: s.bar,
            gain: s.gain,
            looped: s.looped,
            humanize_ms: s.humanize_ms,
            space: s.space,
            fx: s.fx,
            polyphony: s.polyphony,
            stage: s.stage,
            tracks,
            sections,
            forms,
        }
    }

    /// Estimated musical BPM (assuming 4 steps per beat for 12/16-step bars, 2 for 8-step bars,
    /// 3 for 6/9/12-step waltz bars, etc.).
    pub fn bpm(&self) -> f32 {
        self.bpm_value
            .unwrap_or_else(|| bpm_for(self.bar, self.step_ticks, 1.0))
    }

    /// Effective musical BPM at `(sec_ix, step)`, accounting for section overrides and rubato.
    pub fn sec_bpm(&self, sec_ix: usize, step: u32) -> f32 {
        let Some(sec) = self.sections.get(sec_ix) else {
            return self.bpm();
        };
        let m = sec.tempo.get(step as usize).copied().unwrap_or(1.0);
        sec.bpm
            .map_or_else(|| bpm_for(sec.bar, sec.step_ticks, m), |b| b * m)
    }
}

fn bpm_for(bar: u32, step_ticks: u32, mult: f32) -> f32 {
    let spb = match bar {
        16 | 32 => 4.0,
        12 => 3.0,
        8 => 2.0,
        6 => 2.0,
        _ => 4.0,
    };
    3600.0 * mult / (step_ticks.max(1) as f32 * spb)
}

/// A note the sequencer played: what the tests check the key against.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoteOn {
    pub track: u16,
    pub midi: i32,
    /// The pattern asked for it outside the scale (`#`, `b`, a forced third, a borrowed root).
    pub chromatic: bool,
    /// Samples from the song's start.
    pub at: u64,
}

/// One song playing.
#[derive(Clone, Debug)]
pub struct Player {
    pub missing: Option<(usize, i32, &'static str)>,
    mix: Option<crate::mixbus::Mix>,
    sr: f32,
    perf_rng: Rng,
    wander: [f32; 7],
    attack: crate::smp::Attack,
    rr: std::collections::BTreeMap<(u16, usize, &'static str, i32), u32>,
    pub song: usize,
    seed: u32,
    pub loop_n: u32,
    form: usize,
    form_pos: usize,
    step_in_sec: u32,
    /// The step that is sounding now (the counters above already sit on the next one).
    show_form: usize,
    show_pos: usize,
    show_step: u32,
    /// Per section, per track: which pattern.
    choice: Vec<Vec<usize>>,
    /// Per track: which instrument.
    inst: Vec<usize>,
    tick: u64,
    base_step_len: u64,
    step_len: u64,
    tempo_scale: f32,
    transpose: i32,
    loop_mode: LoopMode,
    pub paused: bool,
    next_at: u64,
    started: u64,
    elapsed_samples: u64,
    pub gain: f32,
    target: f32,
    fade_step: f32,
    voices: Vec<Voice>,
    /// Per track: the last note it played, for a portamento to glide from.
    last_midi: Vec<Option<i32>>,
    /// Per track: `born` of the track's last single-note voice, for slurs.
    cur: Vec<Option<u64>>,
    /// Optional song voice cap; `None` uses the legacy 48 oldest-first rule.
    cap: Option<u32>,
    drift_wait: Vec<u32>,
    /// Where a step's notes are listed: kept, so that not every step asks for memory.
    notes: Vec<i32>,
    /// Live mixer controls per track.
    pub muted: Vec<bool>,
    pub solo: Vec<bool>,
    pub track_peaks: Vec<f32>,
    pub track_flash: Vec<f32>,
    /// Optional per-track squared-sample energy accumulator (enabled only during CLI analysis).
    pub track_energy: Option<Vec<f64>>,
    pub ended: bool,
    rng: Rng,
    born: u64,
    /// Filled when asked: every note played.
    pub log: Option<Vec<NoteOn>>,
    buf: [Vec<f32>; 8],
}

impl Player {
    pub fn new(song: usize, data: &SongData, seed: u32, now: u64, sr: f32) -> Player {
        let mut pick = Rng::new(seed ^ crate::model::hash_name(&data.name));
        let inst = data
            .tracks
            .iter()
            .map(|t| {
                if t.insts.is_empty() {
                    0
                } else {
                    t.insts[pick.range(0, t.insts.len() as u32 - 1) as usize]
                }
            })
            .collect();
        let tick = (sr / 60.0).round() as u64;
        let base_step_len = (tick * u64::from(data.step_ticks.max(1))).max(64);
        let ntr = data.tracks.len();
        let mut p = Player {
            missing: None,
            mix: data
                .hall
                .as_ref()
                .map(|h| crate::mixbus::Mix::new(&data.tracks, h.stage, sr)),
            sr,
            perf_rng: Rng::new(seed ^ 0x328abc),
            wander: [0.; 7],
            attack: Default::default(),
            rr: Default::default(),
            song,
            seed,
            loop_n: 0,
            form: 0,
            form_pos: 0,
            step_in_sec: 0,
            show_form: 0,
            show_pos: 0,
            show_step: 0,
            choice: Vec::new(),
            inst,
            tick,
            base_step_len,
            step_len: base_step_len,
            tempo_scale: 1.0,
            transpose: 0,
            loop_mode: LoopMode::SongDefault,
            paused: false,
            next_at: now,
            started: now,
            elapsed_samples: 0,
            gain: 1.0,
            target: 1.0,
            fade_step: 0.0,
            voices: Vec::with_capacity(data.polyphony.unwrap_or(64) as usize),
            last_midi: vec![None; ntr],
            cur: vec![None; ntr],
            cap: data.polyphony,
            drift_wait: vec![0; ntr],
            notes: Vec::with_capacity(16),
            muted: vec![false; ntr],
            solo: vec![false; ntr],
            track_peaks: vec![0.0; ntr],
            track_flash: vec![0.0; ntr],
            track_energy: None,
            ended: false,
            rng: pick,
            born: 0,
            log: None,
            buf: std::array::from_fn(|_| Vec::new()),
        };
        p.pick(data);
        if let Some(ms) = data
            .forms
            .get(p.form)
            .and_then(|f| f.first())
            .and_then(|i| data.sections[*i].pauses.first())
        {
            p.next_at += (*ms as f32 * sr * 0.001).round() as u64;
        }
        p
    }

    /// The loop's draws: its form and patterns, from the seed and the loop's number.
    fn pick(&mut self, data: &SongData) {
        let mut r = Rng::new(
            self.seed ^ crate::model::hash_name(&data.name) ^ self.loop_n.wrapping_mul(0x2545_f491),
        );
        self.form = if data.forms.is_empty() {
            0
        } else {
            r.range(0, data.forms.len() as u32 - 1) as usize
        };
        self.choice = data
            .sections
            .iter()
            .map(|s| {
                s.pats
                    .iter()
                    .map(|alts| {
                        if alts.len() > 1 {
                            r.range(0, alts.len() as u32 - 1) as usize
                        } else {
                            0
                        }
                    })
                    .collect()
            })
            .collect();
        self.rng = r;
    }

    pub fn set_tempo_scale(&mut self, scale: f32) {
        self.tempo_scale = scale.clamp(0.5, 2.0);
        self.step_len = ((self.base_step_len as f32 / self.tempo_scale).round() as u64).max(64);
    }

    pub fn set_transpose(&mut self, semis: i32) {
        self.transpose = semis.clamp(-12, 12);
    }

    pub fn set_loop_mode(&mut self, mode: LoopMode) {
        self.loop_mode = mode;
    }

    pub fn set_paused(&mut self, paused: bool, now: u64, sr: f32) {
        if self.paused == paused {
            return;
        }
        self.paused = paused;
        if paused {
            for v in &mut self.voices {
                v.steal(sr);
            }
        } else {
            self.next_at = now;
        }
    }

    pub fn seek(&mut self, data: &SongData, form_pos: usize, step: u32, now: u64, sr: f32) {
        let Some(form) = data.forms.get(self.form) else {
            return;
        };
        if form.is_empty() {
            return;
        }
        let fpos = form_pos.min(form.len() - 1);
        let sec_ix = form[fpos];
        let max_steps = data
            .sections
            .get(sec_ix)
            .map(|s| (s.bars * s.bar.max(1)).max(1))
            .unwrap_or(1);
        let st = step.min(max_steps - 1);
        for v in &mut self.voices {
            v.steal(sr);
        }
        self.form_pos = fpos;
        self.step_in_sec = st;
        self.show_form = self.form;
        self.show_pos = fpos;
        self.show_step = st;
        self.next_at = now;
        self.ended = false;
        self.paused = false;
        self.rr.clear();
        self.perf_rng = Rng::new(self.seed ^ 0x328abc);
        self.wander.fill(0.);
        self.last_midi.fill(None);
        self.cur.fill(None);
    }

    /// Re-synchronizes state after live editing of `SongData` (bars, tracks, tempo, instruments).
    pub fn sync_song(&mut self, data: &SongData, sr: f32) {
        let tick = (sr / 60.0).round() as u64;
        self.tick = tick;
        self.mix = data
            .hall
            .as_ref()
            .map(|h| crate::mixbus::Mix::new(&data.tracks, h.stage, sr));
        self.cap = data.polyphony;
        self.base_step_len = (tick * u64::from(data.step_ticks.max(1))).max(64);
        self.step_len = ((self.base_step_len as f32 / self.tempo_scale).round() as u64).max(64);
        let ntr = data.tracks.len();
        self.inst.resize(ntr, 0);
        for (ti, t) in data.tracks.iter().enumerate() {
            if !t.insts.is_empty() && !t.insts.contains(&self.inst[ti]) {
                self.inst[ti] = t.insts[0];
            }
        }
        self.last_midi.resize(ntr, None);
        self.cur.resize(ntr, None);
        self.drift_wait.resize(ntr, 0);
        self.muted.resize(ntr, false);
        self.solo.resize(ntr, false);
        self.track_peaks.resize(ntr, 0.0);
        self.track_flash.resize(ntr, 0.0);
        if data.forms.is_empty() {
            self.form = 0;
            self.form_pos = 0;
        } else {
            self.form = self.form.min(data.forms.len() - 1);
            let flen = data.forms[self.form].len();
            if flen > 0 {
                self.form_pos = self.form_pos.min(flen - 1);
            } else {
                self.form_pos = 0;
            }
        }
        self.choice.resize(data.sections.len(), Vec::new());
        for (si, s) in data.sections.iter().enumerate() {
            self.choice[si].resize(ntr, 0);
            for (ti, alts) in s.pats.iter().enumerate() {
                if !alts.is_empty() {
                    self.choice[si][ti] = self.choice[si][ti].min(alts.len() - 1);
                } else {
                    self.choice[si][ti] = 0;
                }
            }
        }
        if let Some(&sec_ix) = data.forms.get(self.form).and_then(|f| f.get(self.form_pos))
            && let Some(sec) = data.sections.get(sec_ix)
        {
            let max_s = (sec.bars * sec.bar.max(1)).max(1);
            if self.step_in_sec >= max_s {
                self.step_in_sec = 0;
            }
            if self.show_step >= max_s {
                self.show_step = 0;
            }
        }
    }

    pub fn set_track_mute(&mut self, track: usize, muted: bool, sr: f32) {
        if let Some(m) = self.muted.get_mut(track) {
            *m = muted;
            if muted {
                for v in &mut self.voices {
                    if v.track as usize == track {
                        v.steal(sr);
                    }
                }
            }
        }
    }

    pub fn set_track_solo(&mut self, track: usize, solo: bool) {
        if let Some(s) = self.solo.get_mut(track) {
            *s = solo;
        }
    }

    pub fn clear_mute_solo(&mut self) {
        self.muted.fill(false);
        self.solo.fill(false);
    }

    pub fn track_audible(&self, track: usize) -> bool {
        if self.muted.get(track).copied().unwrap_or(false) {
            return false;
        }
        let any_solo = self.solo.iter().any(|&s| s);
        !any_solo || self.solo.get(track).copied().unwrap_or(false)
    }

    /// Fades toward `target` over `ms`.
    pub fn fade(&mut self, target: f32, ms: f32, sr: f32) {
        self.target = target;
        self.fade_step = (target - self.gain).abs() / (ms.max(1.0) * 0.001 * sr);
        if ms <= 0.0 {
            self.gain = target;
        }
    }

    /// Nothing more to hear: faded out, or played through and rung out.
    pub fn finished(&self) -> bool {
        (self.gain <= 0.0 && self.target <= 0.0)
            || (self.ended
                && self.voices.is_empty()
                && !self.mix.as_ref().is_some_and(|m| m.pending()))
    }

    pub fn target(&self) -> f32 {
        self.target
    }

    /// Lets the meters fall by `n` samples and starts every note that begins in them.
    fn sequence(&mut self, data: &SongData, insts: &[Prepared], now: u64, sr: f32, n: usize) {
        let dt_s = n as f32 / sr.max(1.0);
        // Smooth time-constant decay for per-track meters (~140ms fall) & trigger flashes (~180ms).
        let peak_decay = (-dt_s / 0.14).exp();
        let flash_decay = (-dt_s / 0.18).exp();
        for p in &mut self.track_peaks {
            *p *= peak_decay;
        }
        for f in &mut self.track_flash {
            *f *= flash_decay;
        }

        if !self.paused {
            while !self.ended && self.next_at < now + n as u64 {
                let off = self.next_at.saturating_sub(now) as u32;
                self.step(data, insts, off, sr);
                self.next_at += self.step_len;
            }
            if !self.ended {
                self.elapsed_samples += n as u64;
            }
        }
    }

    #[cfg(feature = "p3")]
    pub(crate) fn sounding(&self) -> usize {
        self.voices.len()
    }

    /// Ends every voice at once, as if none had been struck. The song goes on.
    #[cfg(feature = "p3")]
    pub(crate) fn cut(&mut self) {
        self.voices.clear();
        self.cur.fill(None);
    }

    /// Whether [`Player::render_fast`] plays this song: one without the orchestra's mixer.
    #[cfg(feature = "p3")]
    pub(crate) fn fast(&self) -> bool {
        self.mix.is_none()
    }

    /// [`Player::render`] for the Pentium III: the voices of a track gather in one bus, which is
    /// panned, metered and sent on once, and the sends are mono, which is all the effects hear.
    #[cfg(feature = "p3")]
    pub(crate) fn render_fast(
        &mut self,
        data: &SongData,
        insts: &[Prepared],
        now: u64,
        n: usize,
        out: &mut crate::engine::Sends,
        (kit, buses): (&mut crate::voice::fast::Kit, &mut crate::voice::fast::Buses),
    ) {
        let sr = self.sr;
        self.sequence(data, insts, now, sr, n);
        buses.clear();
        for v in &mut self.voices {
            if let Some(prep) = insts.get(v.inst) {
                v.render_fast(prep, sr, n, kit, buses);
            }
        }
        self.voices.retain(|v| !v.done());
        // The fade is a straight line across the block.
        let from = self.gain;
        let by = self.fade_step * n as f32;
        self.gain = if from < self.target {
            (from + by).min(self.target)
        } else {
            (from - by).max(self.target)
        };
        let g0 = data.gain;
        let ramp = (from * from * g0, self.gain * self.gain * g0);
        let metered = g0 * self.gain;
        for b in buses.used() {
            let pk = out.add(b, &insts[b.inst].inst, ramp, n);
            if let Some(tp) = self.track_peaks.get_mut(b.key.0 as usize) {
                *tp = tp.max(pk * metered);
            }
        }
        kit.take_slow(n, |b| out.add_slow(b, ramp, n));
    }

    /// Renders `n` samples from sample `now` into the dry bus and the reverb, echo and chorus
    /// sends (each a stereo pair).
    pub fn render(
        &mut self,
        data: &SongData,
        insts: &[Prepared],
        now: u64,
        sr: f32,
        out: [&mut [f32]; 8],
    ) {
        let n = out[0].len();
        self.sequence(data, insts, now, sr, n);
        for b in &mut self.buf {
            b.clear();
            b.resize(n, 0.0);
        }
        let [bl, br, bsl, bsr, bel, ber, bcl, bcr] = &mut self.buf;
        let g0 = data.gain;
        if let Some(m) = &mut self.mix {
            for tr in &mut m.tracks {
                for b in tr {
                    b.clear();
                    b.resize(n, 0.)
                }
            }
        }
        let meter_non_mix = self.track_energy.is_some() && self.mix.is_none();
        let mut prev_l = if meter_non_mix {
            vec![0.0f32; n]
        } else {
            Vec::new()
        };
        let mut prev_r = if meter_non_mix {
            vec![0.0f32; n]
        } else {
            Vec::new()
        };
        for v in &mut self.voices {
            if v.inst >= insts.len() {
                continue;
            }
            let pk = if let Some([l, r]) = self
                .mix
                .as_mut()
                .and_then(|m| m.tracks.get_mut(v.track as usize))
            {
                v.render(&insts[v.inst], sr, [l, r, bsl, bsr, bel, ber, bcl, bcr])
            } else {
                if meter_non_mix {
                    prev_l.copy_from_slice(&bl[..n]);
                    prev_r.copy_from_slice(&br[..n]);
                }
                let pk = v.render(&insts[v.inst], sr, [bl, br, bsl, bsr, bel, ber, bcl, bcr]);
                if meter_non_mix
                    && let Some(e) = self
                        .track_energy
                        .as_mut()
                        .and_then(|m| m.get_mut(v.track as usize))
                {
                    let scale = f64::from(g0 * self.gain * self.gain);
                    let s2 = scale * scale;
                    for k in 0..n {
                        let dl = f64::from(bl[k] - prev_l[k]);
                        let dr = f64::from(br[k] - prev_r[k]);
                        *e += (dl * dl + dr * dr) * 0.5 * s2;
                    }
                }
                pk
            };
            let ti = v.track as usize;
            if let Some(tp) = self.track_peaks.get_mut(ti) {
                *tp = tp.max(pk * g0 * self.gain);
            }
        }
        if let (Some(energies), Some(m)) = (&mut self.track_energy, &self.mix) {
            let scale = f64::from(g0 * self.gain * self.gain);
            let s2 = scale * scale;
            for (e, [l, r]) in energies.iter_mut().zip(&m.tracks) {
                for k in 0..n {
                    let a = f64::from(l[k]);
                    let b = f64::from(r[k]);
                    *e += (a * a + b * b) * 0.5 * s2;
                }
            }
        }
        self.voices.retain(|v| !v.done());
        let [ol, or, sl, sr_, el, er, cl, cr] = out;
        for k in 0..n {
            if self.gain < self.target {
                self.gain = (self.gain + self.fade_step).min(self.target);
            } else if self.gain > self.target {
                self.gain = (self.gain - self.fade_step).max(self.target);
            }
            let g = self.gain * self.gain * g0;
            if let Some(m) = &mut self.mix {
                let [l, r, send] = m.run(&data.tracks, k, sr);
                ol[k] += l * g;
                or[k] += r * g;
                sl[k] += send * g;
                sr_[k] += send * g;
                continue;
            }
            ol[k] += bl[k] * g;
            or[k] += br[k] * g;
            sl[k] += bsl[k] * g;
            sr_[k] += bsr[k] * g;
            el[k] += bel[k] * g;
            er[k] += ber[k] * g;
            cl[k] += bcl[k] * g;
            cr[k] += bcr[k] * g;
        }
    }

    fn step_len_at(&self, sec: &SecData, idx: u32) -> u64 {
        let base = (self.tick * u64::from(sec.step_ticks.max(1))).max(64);
        let m = sec.tempo.get(idx as usize).copied().unwrap_or(1.0);
        let base = sec
            .bpm
            .map_or(base as f32, |b| self.sr * 60. / (b * sec.beat as f32));
        ((base / (self.tempo_scale * m)).round() as u64).max(64)
            + (sec.pauses.get(idx as usize + 1).copied().unwrap_or(0) as f32 * self.sr * 0.001)
                .round() as u64
    }

    fn span(&self, sec: &SecData, s: u32, holds: u32, gate: f32) -> u32 {
        if sec.tempo.is_empty() {
            ((holds as f32 + gate) * self.step_len as f32) as u32
        } else {
            let mut total = 0u64;
            for k in 0..holds {
                total += self.step_len_at(sec, s + k);
            }
            total += (self.step_len_at(sec, s + holds) as f32 * gate) as u64;
            total as u32
        }
    }

    fn step(&mut self, data: &SongData, insts: &[Prepared], off: u32, sr: f32) {
        let Some(form) = data.forms.get(self.form) else {
            self.ended = true;
            return;
        };
        if form.is_empty() {
            self.ended = true;
            return;
        }
        self.form_pos = self.form_pos.min(form.len() - 1);
        self.show_form = self.form;
        self.show_pos = self.form_pos;
        self.show_step = self.step_in_sec;
        let sec_ix = form[self.form_pos];
        let Some(sec) = data.sections.get(sec_ix) else {
            self.ended = true;
            return;
        };
        let s = self.step_in_sec;
        self.step_len = self.step_len_at(sec, s);

        if s + 1 == sec.bars * sec.bar {
            let next = if self.loop_mode == LoopMode::LoopSection {
                Some(&sec_ix)
            } else {
                form.get(self.form_pos + 1)
            };
            if let Some(ms) = next.and_then(|i| data.sections[*i].pauses.first()) {
                self.step_len += (*ms as f32 * sr * 0.001).round() as u64;
            }
        }
        let perform = data.perform.unwrap_or_default();
        if perform.human > 0. {
            for w in &mut self.wander {
                *w = 0.92 * *w + (self.perf_rng.f() - 0.5) * 0.95
            }
        }
        let lead = if perform.lookahead || data.early {
            0.12 * sr
        } else {
            0.
        };
        let sampled = data.hall.is_some()
            || data.perform.is_some()
            || self
                .inst
                .iter()
                .any(|&i| insts.get(i).is_some_and(|p| p.inst.sample.is_some()));
        if sampled && s == 0 {
            self.cur.fill(None)
        }
        let bar = sec.bar.max(1);
        let chord_ix = ((s / bar) * 2 + (s % bar) * 2 / bar) as usize;
        let Some(&chord) = sec.chords.get(chord_ix).or_else(|| sec.chords.first()) else {
            self.advance(data, sec.bars, bar);
            return;
        };
        let hum = (data.humanize_ms * 0.001 * sr) as u32;
        let mut notes = std::mem::take(&mut self.notes);
        for (ti, track) in data.tracks.iter().enumerate() {
            if ti >= self.drift_wait.len() {
                continue;
            }
            self.drift_wait[ti] = self.drift_wait[ti].saturating_sub(1);
            if !self.track_audible(ti) {
                continue;
            }
            let Some(alts) = sec.pats.get(ti) else {
                continue;
            };
            if alts.is_empty() {
                continue;
            }
            let alt = self
                .choice
                .get(sec_ix)
                .and_then(|c| c.get(ti))
                .copied()
                .unwrap_or(0)
                .min(alts.len() - 1);
            let pat = &alts[alt];
            let Some(&tok) = pat.get(s as usize) else {
                continue;
            };
            let fx_pat = sec
                .fx
                .get(ti)
                .and_then(|a| a.get(alt))
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let mut fx = fx_pat.get(s as usize).copied().unwrap_or_default();
            let history = &fx_pat[..fx_pat.len().min(s as usize + 1)];
            let art = history
                .iter()
                .rev()
                .find_map(|f| f.art)
                .or(track.art)
                .or_else(|| {
                    insts
                        .get(self.inst[ti])?
                        .inst
                        .sample
                        .as_ref()
                        .and_then(|s| pattern::art(&s.default_art))
                });
            if sampled && matches!(tok, Step::Note { .. } | Step::Hit { .. }) {
                fx.expr = history.iter().rev().find_map(|f| f.expr);
            }
            if art == Some("leg") {
                fx.slur = Some(0.)
            }
            let fx = fx.any().then_some(fx);
            let cell = &sec.cells[ti][alt][s as usize];
            let run = !cell.is_empty() && sec.tokens[ti][alt][s as usize].contains('_');
            let timing = fx.map_or(0., |f| f.shift * self.step_len as f32 + f.ms * sr * 0.001);
            let human = perform.human;
            let wander = human
                * (4. * self.wander[6]
                    + [8., 6., 12., 10., 3., 5.][track.bus] * self.wander[track.bus]);
            let delay = (off as f32 + lead + timing + wander * sr * 0.001).max(0.) as u32;
            self.attack = crate::smp::Attack {
                art,
                compensate: perform.lookahead,
                ..Default::default()
            };
            // How long a note begun here lasts: its step and the holds after it.
            let holds = pat[s as usize + 1..]
                .iter()
                .take_while(|t| matches!(t, Step::Hold))
                .count() as u32;
            let xpose = if track.kind == TrackKind::Drum {
                0
            } else {
                self.transpose
            };
            let base = 12 * (track.octave + 1) + sec.tonic + xpose;
            notes.clear();
            let (vel, chromatic) = match (tok, track.kind) {
                (Step::Rest, _) => {
                    for v in &mut self.voices {
                        if v.track as usize == ti {
                            v.transition(delay, false)
                        }
                    }
                    self.cur[ti] = None;
                    continue;
                }
                (Step::Hold, _) => continue,
                (Step::Note { maybe: true, .. } | Step::Hit { maybe: true, .. }, _)
                    if self.rng.f() < 0.5 =>
                {
                    self.cur[ti] = None;
                    continue;
                }
                (
                    Step::Note {
                        deg, acc, oct, vel, ..
                    },
                    TrackKind::Melody | TrackKind::Drum,
                ) => {
                    notes.push(base + pattern::degree(sec.mode, deg) + acc + 12 * oct);
                    (vel, acc != 0)
                }
                (
                    Step::Note {
                        deg, acc, oct, vel, ..
                    },
                    TrackKind::Bass,
                ) => {
                    let borrowed = chord.altered();
                    let tone = if chord.bass != 0 && deg % 7 == 0 {
                        let oct_off = 12 * (deg / 7) - if chord.bass >= 4 { 12 } else { 0 };
                        chord.tone(sec.mode, chord.bass) + oct_off
                    } else {
                        chord.tone(sec.mode, deg)
                    };
                    notes.push(base + tone + acc + 12 * oct);
                    (vel, acc != 0 || borrowed)
                }
                (
                    Step::Note {
                        deg, acc, oct, vel, ..
                    },
                    _,
                ) => {
                    let borrowed = chord.altered();
                    notes.push(base + chord.tone(sec.mode, deg) + acc + 12 * oct);
                    (vel, acc != 0 || borrowed)
                }
                (Step::Hit { vel, .. }, TrackKind::Chord) => {
                    let tones = chord.tones(sec.mode);
                    let voiced = if chord.bass == 0 {
                        voice_chord(&tones, base, track.voices)
                    } else {
                        voice_chord_over(
                            &tones,
                            base,
                            track.voices,
                            chord.tone(sec.mode, chord.bass),
                        )
                    };
                    notes.extend_from_slice(&voiced);
                    (vel, chord.altered())
                }
                (Step::Hit { vel, .. }, TrackKind::Drift) => {
                    let Some((pool, gap, len)) = &track.drift else {
                        continue;
                    };
                    if self.drift_wait[ti] > 0 || pool.is_empty() {
                        continue;
                    }
                    let k = pool[self.rng.range(0, pool.len() as u32 - 1) as usize];
                    let l = self.rng.range(len[0], len[1]);
                    self.drift_wait[ti] = self.rng.range(gap[0], gap[1]);
                    let midi = base + chord.tone(sec.mode, k);
                    let gate = self.span(sec, s, l.saturating_sub(1), track.gate);
                    let v = track.vel * vel * (0.75 + 0.25 * self.rng.f());
                    let h = self.rng.range(0, hum * 3);
                    if let Some(fl) = self.track_flash.get_mut(ti) {
                        *fl = 1.0;
                    }
                    self.play(
                        insts,
                        ti as u16,
                        self.inst[ti],
                        midi,
                        v,
                        track.pan,
                        track.depth,
                        off + h,
                        gate,
                        sr,
                        chord.acc != 0,
                        None,
                    );
                    continue;
                }
                (Step::Hit { vel, .. }, _) => {
                    let inst_idx = self.inst[ti].min(insts.len().saturating_sub(1));
                    let hz = insts[inst_idx].inst.hz;
                    let midi = crate::view::drum_midi(hz, sec.tonic);
                    notes.push(midi);
                    (vel, false)
                }
            };
            for note in cell.iter().skip(1) {
                if let Step::Note { deg, acc, oct, .. } = *note {
                    let pitch = if matches!(track.kind, TrackKind::Melody | TrackKind::Drum) {
                        pattern::degree(sec.mode, deg)
                    } else {
                        chord.tone(sec.mode, deg)
                    };
                    notes.push(base + pitch + acc + 12 * oct)
                }
            }
            self.attack.parts = if run { 1 } else { notes.len() };
            let mut curve = Curve::default();
            let mut carry_expr = false;
            if !fx_pat.is_empty() {
                let start_expr = fx.and_then(|f| f.expr);
                let has_hold_expr = (1..=holds)
                    .any(|k| fx_pat.get((s + k) as usize).and_then(|f| f.expr).is_some());
                if start_expr.is_some() || has_hold_expr {
                    carry_expr = start_expr.is_none();
                    curve.at[0] = 0;
                    curve.to[0] = start_expr.map_or(1.0, |e| pattern::DYNAMICS[e as usize]);
                    curve.n = 1;
                    for k in 1..=holds {
                        if let Some(e) = fx_pat.get((s + k) as usize).and_then(|f| f.expr)
                            && (curve.n as usize) < 8
                        {
                            let idx = curve.n as usize;
                            curve.at[idx] = self.span(sec, s, k - 1, 1.0);
                            curve.to[idx] = pattern::DYNAMICS[e as usize];
                            curve.n += 1;
                        }
                    }
                }
            }
            let next_ix = (s + holds + 1) as usize;
            let next_is_slur = (art == Some("leg")
                && matches!(pat.get(next_ix), Some(Step::Note { .. }))
                && fx_pat.get(next_ix).is_none_or(|f| f.art.is_none()))
                || fx_pat
                    .get((s + holds + 1) as usize)
                    .is_some_and(|f| f.art == Some("leg"))
                || !fx_pat.is_empty()
                    && matches!(
                        track.kind,
                        TrackKind::Melody | TrackKind::Bass | TrackKind::Arp
                    )
                    && fx_pat
                        .get((s + holds + 1) as usize)
                        .and_then(|f| f.slur)
                        .is_some();
            let note_gate = if next_is_slur {
                1.25
            } else {
                fx.and_then(|f| f.gate).unwrap_or(track.gate)
            };
            let mut gate = self.span(sec, s, holds, note_gate);
            if next_is_slur && insts[self.inst[ti]].zones.is_some() {
                gate = self.span(sec, s, holds, 1.) + (sr * 0.15) as u32;
            }
            let run_step = if run {
                self.span(sec, s, holds, 1.) / notes.len() as u32
            } else {
                0
            };
            if run {
                gate = (run_step as f32 * note_gate) as u32;
            }
            // Slur: move the track's currently sounding single-note voice with no new attack.
            if let Some(slur_steps) = fx.and_then(|f| f.slur)
                && matches!(
                    track.kind,
                    TrackKind::Melody | TrackKind::Bass | TrackKind::Arp
                )
                && notes.len() == 1
                && let Some(born) = self.cur[ti]
            {
                if insts[self.inst[ti]].zones.is_some() {
                    if let Some(v) = self.voices.iter_mut().find(|v| v.born == born) {
                        v.transition(delay, true);
                        self.attack.leg = true;
                    }
                } else {
                    let midi = notes[0];
                    let hz = crate::dsp::midi_hz(midi as f32);
                    let glide = (slur_steps * self.step_len as f32).round() as u32;
                    let vib = fx.map_or([0.0, 0.0], |f| f.vib);
                    if let Some(voice) = self.voices.iter_mut().find(|v| v.born == born)
                        && voice.slur(hz, glide, gate, curve, carry_expr, vib, sr)
                    {
                        if let Some(log) = &mut self.log {
                            log.push(NoteOn {
                                track: ti as u16,
                                midi,
                                chromatic,
                                at: self.next_at - self.started + u64::from(off),
                            });
                        }
                        self.last_midi[ti] = Some(midi);
                        if let Some(fl) = self.track_flash.get_mut(ti) {
                            *fl = 1.0;
                        }
                        continue;
                    }
                }
            }
            let inst_idx = self.inst[ti].min(insts.len().saturating_sub(1));
            if insts[inst_idx].zones.is_some() && (perform.phrase > 0. || perform.vibrato) {
                let len = self.span(sec, s, holds, 1.);
                let seconds = len as f32 / sr;
                self.attack.vibrato = perform.vibrato && !run && seconds >= 0.45;
                if perform.phrase > 0. {
                    let percussion = track.bus == 4;
                    let note = phrase::Note {
                        pat,
                        step: s as usize,
                        holds: holds as usize,
                        bar: bar as usize,
                        beat: sec.beat as usize,
                        melodic: track.kind == TrackKind::Melody && !percussion,
                    };
                    let chance = self.perf_rng.f() * 2. - 1.;
                    self.attack.shape = if percussion {
                        // A drummer varies the stroke, and the score says the rest.
                        phrase::Shape {
                            db: [chance * 0.8 * perform.phrase; 3],
                            ..Default::default()
                        }
                    } else {
                        phrase::shape(
                            &note,
                            perform.phrase,
                            phrase::Sound {
                                len,
                                seconds,
                                held: !run
                                    && matches!(
                                        art,
                                        Some("sus" | "leg" | "vib" | "nv" | "trem" | "mute")
                                    )
                                    && !insts[inst_idx].rings(),
                                marked: curve.n > 1,
                                joined: next_is_slur,
                            },
                            chance,
                        )
                    };
                }
            }
            let strum = if insts[inst_idx].inst.voice == crate::model::VoiceKind::Pluck
                && notes.len() > 1
            {
                (0.016 * sr) as u32
            } else {
                0
            };
            let mut vfx = fx.map(|f| {
                let step = self.step_len as f32;
                let mut v = VoiceFx::default();
                if f.arp_ticks > 0 {
                    let up = |k: i32| -> f32 {
                        if !f.arp_degrees {
                            return k as f32;
                        }
                        match (tok, track.kind) {
                            (Step::Note { deg, .. }, TrackKind::Bass | TrackKind::Arp) => {
                                (chord.tone(sec.mode, deg + k) - chord.tone(sec.mode, deg)) as f32
                            }
                            (Step::Note { deg, .. }, _) => {
                                (pattern::degree(sec.mode, deg + k)
                                    - pattern::degree(sec.mode, deg))
                                    as f32
                            }
                            _ => k as f32,
                        }
                    };
                    v.arp = [0.0, up(f.arp[0]), up(f.arp[1])];
                    v.arp_len =
                        (self.step_len / u64::from(sec.step_ticks.max(1))) as u32 * f.arp_ticks;
                }
                if f.porta > 0.0
                    && let (Some(last), Some(&now_m)) = (self.last_midi[ti], notes.first())
                {
                    v.glide = (last - now_m) as f32;
                    v.glide_len = (f.porta * step) as u32;
                }
                if f.scoop != 0.0 {
                    v.glide = f.scoop;
                    v.glide_len = (0.45 * step) as u32;
                }
                v.vib_rate = f.vib[0];
                v.vib_depth = f.vib[1];
                if f.vol != 0.0 {
                    v.vol_len = (f.vol.abs() * step) as u32;
                    v.vol_up = f.vol > 0.0;
                }
                v
            });
            let strikes = fx.map_or(1, |f| f.retrig.max(1));
            if curve.n > 0 && strikes == 1 {
                let v = vfx.get_or_insert_with(VoiceFx::default);
                v.curve = curve;
            } else if vfx == Some(VoiceFx::default()) {
                vfx = None;
            }
            if track.mono && !self.attack.leg {
                for v in &mut self.voices {
                    if v.track as usize == ti && !v.is_stolen() {
                        v.choke(35.0, sr);
                    }
                }
            }
            if let Some(&m) = notes.first() {
                self.last_midi[ti] = Some(m);
            }
            if let Some(fl) = self.track_flash.get_mut(ti) {
                *fl = 1.0;
            }
            for (j, &midi) in notes.iter().enumerate() {
                let h = if hum > 0 { self.rng.range(0, hum) } else { 0 };
                let mut v = if sampled {
                    track.vel * vel
                } else {
                    track.vel * vel * (1.0 + 0.12 * (self.rng.f() - 0.5))
                };
                let mut off = delay;
                if human > 0. {
                    off = (off as f32 + human * (self.perf_rng.f() - 0.5) * sr * 0.005).max(0.)
                        as u32;
                    v *= 1.
                        + human
                            * ((self.perf_rng.f() - 0.5) * 0.05
                                + if s.is_multiple_of(sec.beat) {
                                    0.035
                                } else {
                                    -0.012
                                });
                }
                if !cell.is_empty() && !run {
                    v /= (notes.len() as f32).sqrt()
                }
                off += run_step * j as u32;
                if strikes > 1 {
                    if sec.tempo.is_empty() && curve.n == 0 {
                        let every = (self.step_len as u32 / strikes).max(1);
                        let each = (every as f32 * note_gate) as u32;
                        for k in 0..strikes * (holds + 1) {
                            self.play(
                                insts,
                                ti as u16,
                                inst_idx,
                                midi,
                                v,
                                track.pan,
                                track.depth,
                                off + h + every * k,
                                each,
                                sr,
                                chromatic,
                                vfx,
                            );
                        }
                    } else {
                        let mut step_off = 0u32;
                        for step_k in 0..=holds {
                            let sl = if sec.tempo.is_empty() {
                                self.step_len as u32
                            } else {
                                self.step_len_at(sec, s + step_k) as u32
                            };
                            let every = (sl / strikes).max(1);
                            let each = (every as f32 * note_gate) as u32;
                            for j_k in 0..strikes {
                                let strike_off = step_off + every * j_k;
                                let strike_v = if curve.n > 0 {
                                    v * curve.eval(strike_off)
                                } else {
                                    v
                                };
                                self.play(
                                    insts,
                                    ti as u16,
                                    inst_idx,
                                    midi,
                                    strike_v,
                                    track.pan,
                                    track.depth,
                                    off + h + strike_off,
                                    each,
                                    sr,
                                    chromatic,
                                    vfx,
                                );
                            }
                            step_off += sl;
                        }
                    }
                    self.cur[ti] = None;
                    continue;
                }
                self.play(
                    insts,
                    ti as u16,
                    inst_idx,
                    midi,
                    v,
                    track.pan,
                    track.depth,
                    off + h + strum * j as u32,
                    gate,
                    sr,
                    chromatic,
                    vfx,
                );
                if notes.len() == 1 {
                    self.cur[ti] = Some(self.born);
                } else {
                    self.cur[ti] = None;
                }
            }
        }
        self.notes = notes;
        self.advance(data, sec.bars, bar);
    }

    fn advance(&mut self, data: &SongData, bars: u32, bar: u32) {
        self.step_in_sec += 1;
        if self.step_in_sec >= bars.max(1) * bar {
            self.step_in_sec = 0;
            if self.loop_mode == LoopMode::LoopSection {
                self.loop_n += 1;
                return;
            }
            self.form_pos += 1;
            if self.form_pos >= data.forms[self.form].len() {
                self.form_pos = 0;
                let should_loop = match self.loop_mode {
                    LoopMode::SongDefault => data.looped,
                    LoopMode::LoopSong => true,
                    LoopMode::PlayOnce => false,
                    LoopMode::LoopSection => true,
                };
                if should_loop {
                    self.loop_n += 1;
                    self.pick(data);
                } else {
                    self.ended = true;
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn play(
        &mut self,
        insts: &[Prepared],
        track: u16,
        inst: usize,
        midi: i32,
        vel: f32,
        pan: f32,
        depth: f32,
        delay: u32,
        gate: u32,
        sr: f32,
        chromatic: bool,
        fx: Option<VoiceFx>,
    ) {
        if let Some(log) = &mut self.log {
            log.push(NoteOn {
                track,
                midi,
                chromatic,
                at: self.next_at - self.started + u64::from(delay),
            });
        }
        if let Some(cap) = self.cap {
            // Only steal for notes starting within the near horizon (don't steal active voices
            // for future delayed roll strikes hundreds of milliseconds away).
            let near_horizon = (0.05 * sr) as u32;
            if delay <= near_horizon
                && self
                    .voices
                    .iter()
                    .filter(|v| !v.is_stolen() && v.level() > 0.0)
                    .count()
                    >= cap as usize
            {
                let min_age = (0.03 * sr) as u32;
                let score = |v: &Voice| {
                    let mut sc = v.level();
                    if v.released() {
                        sc *= 0.25;
                    }
                    if v.track == track {
                        sc *= 0.5;
                    }
                    sc
                };
                let pick = |require_old: bool| {
                    self.voices
                        .iter()
                        .enumerate()
                        .filter(|(_, v)| !v.is_stolen() && (!require_old || v.age() >= min_age))
                        .min_by(|(_, a), (_, b)| {
                            score(a)
                                .total_cmp(&score(b))
                                .then_with(|| a.born.cmp(&b.born))
                        })
                        .map(|(i, _)| i)
                };
                if let Some(idx) = pick(true).or_else(|| pick(false)) {
                    self.voices[idx].steal(sr);
                }
            }
        } else {
            // Past 48 active voices, steal the oldest non-stolen voice (a fast fade, never a cut).
            if self
                .voices
                .iter()
                .filter(|v| !v.is_stolen() && v.level() > 0.0)
                .count()
                >= 48
                && let Some(old) = self
                    .voices
                    .iter_mut()
                    .filter(|v| !v.is_stolen())
                    .min_by_key(|v| v.born)
            {
                old.steal(sr);
            }
        }
        self.born += 1;
        let hz = crate::dsp::midi_hz(midi as f32);
        let seed = if insts[inst].zones.is_some() {
            self.seed ^ self.born as u32
        } else {
            self.rng.next_u32()
        };
        let song_s = (self.next_at - self.started + u64::from(delay)) as f32 / sr;
        let mut a = self.attack;
        if let Some(zones) = &insts[inst].zones {
            let art = a.art.unwrap_or("sus");
            let key = crate::smp::recorded(art);
            let Some(root) = zones
                .iter()
                .find(|z| z.art == key && (z.lo..=z.hi).contains(&midi))
                .map(|z| z.root)
            else {
                self.missing = Some((inst, midi, art));
                return;
            };
            let rr = self
                .rr
                .entry((track, inst, art, root))
                .or_insert(self.seed.wrapping_add(root as u32));
            a.rr = *rr;
            *rr = rr.wrapping_add(1);
        }
        let mut voice = Voice::attack(
            &insts[inst],
            inst,
            self.born,
            hz,
            vel,
            pan,
            delay,
            Some(gate),
            sr,
            seed,
            song_s,
            a,
        )
        .with_track(track)
        .with_midi(midi);
        if depth > 0.0 && (self.mix.is_none() || voice.sample.is_none()) {
            voice = voice.with_depth(depth, sr);
        }
        if let Some(sample) = &voice.sample {
            while self.voices.len() >= self.cap.unwrap_or(160) as usize
                || self
                    .voices
                    .iter()
                    .filter_map(|v| v.sample.as_ref())
                    .map(crate::smp::Sample::streams)
                    .sum::<usize>()
                    + sample.streams()
                    > 384
            {
                let Some((ix, _)) = self.voices.iter().enumerate().min_by(|(_, a), (_, b)| {
                    b.released()
                        .cmp(&a.released())
                        .then_with(|| a.level().total_cmp(&b.level()))
                }) else {
                    break;
                };
                self.voices.remove(ix);
            }
        }
        self.voices.push(match fx {
            Some(fx) => voice.with_fx(fx),
            None => voice,
        });
    }

    /// Where the playhead is, for the pattern grid and mixer.
    /// The playhead and the mixer for the Pentium III's front end, with nothing allocated.
    #[cfg(feature = "p3")]
    pub(crate) fn fill(&self, data: &SongData, sr: f32, s: &mut crate::player::PlayerSnapshot) {
        use crate::player::TRACKS;
        let form = data.forms.get(self.show_form).map_or(&[][..], |f| f);
        let section = form.get(self.show_pos).copied().unwrap_or(0);
        s.song = self.song as i32;
        s.playing = u32::from(self.target > 0.0);
        s.paused = u32::from(self.paused);
        s.form_pos = self.show_pos as u32;
        s.form_len = form.len() as u32;
        s.section = section as u32;
        s.step = self.show_step;
        s.steps = data.sections.get(section).map_or(0, |x| x.bars * x.bar);
        s.loops = self.loop_n;
        s.voices = self.voices.len() as u32;
        s.tracks = data.tracks.len().min(TRACKS) as u32;
        s.elapsed_s = self.elapsed_samples as f32 / sr.max(1.0);
        let bits = |x: &[bool]| {
            let on = x.iter().take(TRACKS).enumerate().filter(|(_, b)| **b);
            on.fold(0, |m, (i, _)| m | 1 << i)
        };
        s.muted = bits(&self.muted);
        s.soloed = bits(&self.solo);
        for (to, from) in [
            (&mut s.vu, &self.track_peaks),
            (&mut s.flash, &self.track_flash),
        ] {
            to.fill(0.0);
            for (to, from) in to.iter_mut().zip(from) {
                *to = *from;
            }
        }
    }

    pub fn snapshot(&self, data: &SongData, sr: f32) -> Snap {
        let section = data
            .forms
            .get(self.show_form)
            .and_then(|f| f.get(self.show_pos))
            .copied()
            .unwrap_or(0);
        Snap {
            song: self.song,
            form: self.show_form,
            form_pos: self.show_pos,
            section,
            step: self.show_step,
            loop_n: self.loop_n,
            choice: self.choice.clone(),
            inst: self.inst.clone(),
            voices: self.voices.len(),
            paused: self.paused,
            loop_mode: self.loop_mode,
            tempo_scale: self.tempo_scale,
            transpose: self.transpose,
            elapsed_s: self.elapsed_samples as f32 / sr.max(1.0),
            muted: self.muted.clone(),
            solo: self.solo.clone(),
            track_peaks: self.track_peaks.clone(),
            track_flash: self.track_flash.clone(),
        }
    }
}

/// The playhead and mixer telemetry, copied out of the audio thread.
#[derive(Clone, Debug)]
pub struct Snap {
    pub song: usize,
    pub form: usize,
    pub form_pos: usize,
    pub section: usize,
    pub step: u32,
    pub loop_n: u32,
    /// Per section, per track: which pattern the seed picked.
    pub choice: Vec<Vec<usize>>,
    pub inst: Vec<usize>,
    pub voices: usize,
    pub paused: bool,
    pub loop_mode: LoopMode,
    pub tempo_scale: f32,
    pub transpose: i32,
    pub elapsed_s: f32,
    pub muted: Vec<bool>,
    pub solo: Vec<bool>,
    pub track_peaks: Vec<f32>,
    pub track_flash: Vec<f32>,
}

/// A chord's notes near `base` (the track's octave): each tone in the octave window from a
/// fourth under the octave's third, so a progression moves by the nearest step; a fourth voice
/// doubles the root below.
pub fn voice_chord(tones: &[i32], base: i32, voices: u8) -> Vec<i32> {
    let centre = base + 4;
    let mut out: Vec<i32> = tones
        .iter()
        .map(|&t| {
            let mut p = base + t;
            while p < centre - 6 {
                p += 12;
            }
            while p >= centre + 6 {
                p -= 12;
            }
            p
        })
        .collect();
    out.sort_unstable();
    out.dedup();
    if usize::from(voices) > out.len() && !tones.is_empty() {
        let lo = out[0];
        let mut root = base + tones[0];
        while root >= lo {
            root -= 12;
        }
        while root + 12 < lo {
            root += 12;
        }
        out.insert(0, root);
    }
    out.truncate(usize::from(voices.max(1)));
    out
}

/// Voices a chord like [`voice_chord`], then places `bass_tone`'s pitch class lowest (replacing
/// the doubled root when `voices` exceeds the chord's tones).
pub fn voice_chord_over(tones: &[i32], base: i32, voices: u8, bass_tone: i32) -> Vec<i32> {
    let centre = base + 4;
    let mut upper: Vec<i32> = tones
        .iter()
        .map(|&t| {
            let mut p = base + t;
            while p < centre - 6 {
                p += 12;
            }
            while p >= centre + 6 {
                p -= 12;
            }
            p
        })
        .collect();
    upper.sort_unstable();
    upper.dedup();
    if upper.is_empty() {
        return upper;
    }
    let lo = upper[0];
    let mut bass_midi = base + bass_tone;
    while bass_midi >= lo {
        bass_midi -= 12;
    }
    while bass_midi + 12 < lo {
        bass_midi += 12;
    }
    let cap = usize::from(voices.max(1));
    if cap <= upper.len() {
        // Keep the bass tone lowest; drop its upper octave duplicate if present so voices stay distinct.
        let bass_pc = bass_midi.rem_euclid(12);
        if let Some(pos) = upper.iter().position(|p| p.rem_euclid(12) == bass_pc) {
            upper.remove(pos);
        }
    }
    upper.insert(0, bass_midi);
    upper.truncate(cap);
    upper
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{BLOCK, library};
    use crate::model::{Instrument, Section, Song, Track, VoiceKind};
    use crate::voice::Prepared;
    use std::collections::BTreeMap;

    const LEGACY_LOGS: &[(&str, u64)] = &[
        ("jane-1", 0x377be272d0ba6fdc),
        ("jane-2", 0x6ebae7289315c277),
        ("jane-3", 0x393efb523e846943),
        ("jane-4", 0x86355d43b63712c3),
        ("jane-5", 0x48c71b0c50f832e0),
        ("jane-6", 0x918111bbad48c3fa),
        ("jane-7", 0xd3aed2335e7b2bfd),
        ("demo-1", 0x39c8652c933b553f),
        ("demo-2", 0x3b55f25b1e999ca4),
        ("demo-3", 0x7f784f04b7b89f5f),
        ("demo-4", 0x289f39cc98e8f024),
        ("hearthlight", 0x42dd9427761952d4),
        ("assembly-hall", 0x1e03bac80e63f6b6),
        ("max-q", 0xae44ad80807d3dd8),
        ("terminator", 0x6b511e42cfa8b404),
        ("lantern", 0x1470585aeb1e5a6c),
        ("outpost", 0xff13764ebec6cdfd),
        ("transfer-window", 0xccd19eedaf738302),
        ("long-coast", 0x289cf1f0c34d4e10),
        ("night-side", 0xd289a57a017c6f0e),
        ("iron-and-apogee", 0xf4729e889fd5341a),
        ("foundry-shift", 0x88bb899617f67bb1),
        ("space-01-orbit-sunrise", 0x0acbd352de936cc1),
        ("space-02-lonely-relay", 0x3282f037604d832d),
        ("space-03-reentry", 0x095ffe4b8c907204),
        ("dwarf-01-forge-work-song", 0xc0e7d13f034ce96a),
        ("dwarf-02-mountain-hearth", 0x6d14a6f489baac25),
        ("demo-01-cracktro", 0xf848e4ff058d3d14),
        ("demo-02-chip-arpeggio", 0xe50fa83f464a6bd7),
        ("demo-03-part-two", 0x7c8a5eea1dda8eae),
        ("synth-01-night-shift-ballad", 0x0d69b7bf36ca1fd4),
        ("synth-02-launch-anthem", 0x26f5099202e9be6f),
    ];

    fn hash_log(log: &[NoteOn]) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mix = |h: &mut u64, bytes: &[u8]| {
            for &b in bytes {
                *h ^= u64::from(b);
                *h = h.wrapping_mul(0x0100_0000_01b3);
            }
        };
        for n in log {
            mix(&mut h, &n.track.to_le_bytes());
            mix(&mut h, &n.midi.to_le_bytes());
            mix(&mut h, &n.at.to_le_bytes());
        }
        h
    }

    #[test]
    fn legacy_note_logs_are_unchanged() {
        let lib = library();
        let insts: Vec<Prepared> = lib.instruments.iter().cloned().map(Prepared::new).collect();
        let by_name: BTreeMap<&str, usize> = lib
            .instruments
            .iter()
            .enumerate()
            .map(|(i, x)| (x.name.as_str(), i))
            .collect();
        let sr = 48_000.0f32;
        let max_samples: u64 = 600 * 48_000;
        for &(name, want) in LEGACY_LOGS {
            let idx = lib
                .songs
                .iter()
                .position(|s| s.name == name)
                .unwrap_or_else(|| panic!("missing legacy song {name}"));
            let mut s = lib.songs[idx].clone();
            s.looped = false;
            let data = SongData::new(&s, &|n| by_name.get(n).copied().unwrap_or(0));
            let mut p = Player::new(idx, &data, 1, 0, sr);
            p.log = Some(Vec::new());
            let mut now = 0u64;
            while !p.ended && now < max_samples {
                while !p.ended && p.next_at < now + BLOCK as u64 {
                    let off = p.next_at.saturating_sub(now) as u32;
                    p.step(&data, &insts, off, sr);
                    p.next_at += p.step_len;
                    p.voices.clear();
                }
                now += BLOCK as u64;
            }
            let got = hash_log(p.log.as_deref().unwrap_or(&[]));
            assert_eq!(got, want, "note log changed for {name}");
        }
    }

    fn simple_inst() -> Prepared {
        let i = Instrument {
            name: "sine".into(),
            voice: VoiceKind::Table,
            harmonics: vec![1.0],
            env: crate::model::Env {
                a: 5.0,
                d: 200.0,
                s: 1.0,
                r: 80.0,
            },
            ..Instrument::default()
        };
        Prepared::new(i)
    }

    fn run_player(song: &Song, insts: &[Prepared], secs: f32) -> (Player, Vec<f32>) {
        let sr = 48_000.0f32;
        let data = SongData::new(song, &|_| 0);
        let mut p = Player::new(0, &data, 1, 0, sr);
        p.log = Some(Vec::new());
        let total = (secs * sr) as usize;
        let mut mono = Vec::with_capacity(total);
        let mut bufs: [Vec<f32>; 8] = std::array::from_fn(|_| vec![0.0; BLOCK]);
        let mut now = 0u64;
        while mono.len() < total {
            for b in &mut bufs {
                b.fill(0.0);
            }
            let [a, b, c, d, e, f, g, h] = &mut bufs;
            p.render(&data, insts, now, sr, [a, b, c, d, e, f, g, h]);
            for (&l, &r) in bufs[0].iter().zip(&bufs[1]) {
                mono.push(0.5 * (l + r));
            }
            now += BLOCK as u64;
        }
        (p, mono)
    }

    #[test]
    fn a_hold_row_mark_shapes_the_voice() {
        let insts = [simple_inst()];
        let mut play = BTreeMap::new();
        play.insert(
            "lead".into(),
            crate::model::Pattern::One("5:e2 - - -:e7".into()),
        );
        let mut sections = BTreeMap::new();
        sections.insert(
            "A".into(),
            Section {
                bars: 1,
                chords: "1".into(),
                play,
                ..Default::default()
            },
        );
        let song = Song {
            name: "test-dyn".into(),
            key: "C".into(),
            mode: Mode::Major,
            step_ticks: 15,
            bar: 4,
            looped: false,
            tracks: vec![Track {
                name: "lead".into(),
                inst: "sine".into(),
                kind: TrackKind::Melody,
                octave: 4,
                vel: 0.8,
                gate: 1.0,
                ..Default::default()
            }],
            sections,
            forms: vec!["A".into()],
            ..Default::default()
        };
        let (_, audio) = run_player(&song, &insts, 1.0);
        let q = audio.len() / 4;
        let p_first = audio[..q].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let p_last = audio[3 * q..].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let db_diff = 20.0 * (p_last / p_first.max(1e-6)).log10();
        assert!(db_diff > 10.0, "expected >10 dB rise, got {db_diff:.2} dB");
    }

    #[test]
    fn a_slur_starts_no_new_voice() {
        let insts = [simple_inst()];
        let mut play = BTreeMap::new();
        play.insert(
            "lead".into(),
            crate::model::Pattern::One("5 - 6:l -".into()),
        );
        let mut sections = BTreeMap::new();
        sections.insert(
            "A".into(),
            Section {
                bars: 1,
                chords: "1".into(),
                play,
                ..Default::default()
            },
        );
        let song = Song {
            name: "test-slur".into(),
            key: "C".into(),
            mode: Mode::Major,
            step_ticks: 15,
            bar: 4,
            looped: false,
            tracks: vec![Track {
                name: "lead".into(),
                inst: "sine".into(),
                kind: TrackKind::Melody,
                octave: 4,
                vel: 0.8,
                gate: 0.9,
                ..Default::default()
            }],
            sections,
            forms: vec!["A".into()],
            ..Default::default()
        };
        let (p, audio) = run_player(&song, &insts, 0.9);
        assert_eq!(p.log.as_ref().unwrap().len(), 2);
        assert_eq!(p.voices.len(), 1);
        // Dominant frequency in the last 4096 samples should sit near A4 (440 Hz, degree 6 in C).
        let n = 4096usize;
        let slice = &audio[audio.len() - n..];
        let mut re: Vec<f64> = slice.iter().map(|&x| f64::from(x)).collect();
        let mut im = vec![0.0f64; n];
        crate::measure::fft(&mut re, &mut im);
        let top = (1..n / 2)
            .max_by(|&a, &b| {
                let pa = re[a] * re[a] + im[a] * im[a];
                let pb = re[b] * re[b] + im[b] * im[b];
                pa.total_cmp(&pb)
            })
            .unwrap();
        let hz = top as f64 * 48_000.0 / n as f64;
        assert!(
            (hz - 440.0).abs() < 20.0,
            "expected ~440 Hz, got {hz:.1} Hz"
        );
    }

    #[test]
    fn a_mono_track_never_overlaps() {
        let i = Instrument {
            name: "long".into(),
            voice: VoiceKind::Table,
            harmonics: vec![1.0],
            env: crate::model::Env {
                a: 5.0,
                d: 200.0,
                s: 1.0,
                r: 2000.0,
            },
            ..Instrument::default()
        };
        let insts = [Prepared::new(i)];
        let mut play = BTreeMap::new();
        play.insert("lead".into(), crate::model::Pattern::One("1 2 3 4".into()));
        let mut sections = BTreeMap::new();
        sections.insert(
            "A".into(),
            Section {
                bars: 1,
                chords: "1".into(),
                play,
                ..Default::default()
            },
        );
        let song = Song {
            name: "test-mono".into(),
            key: "C".into(),
            mode: Mode::Major,
            step_ticks: 15,
            bar: 4,
            looped: false,
            tracks: vec![Track {
                name: "lead".into(),
                inst: "long".into(),
                kind: TrackKind::Melody,
                octave: 4,
                vel: 0.8,
                gate: 1.0,
                mono: true,
                ..Default::default()
            }],
            sections,
            forms: vec!["A".into()],
            ..Default::default()
        };
        let (p, _) = run_player(&song, &insts, 0.9);
        let held = p
            .voices
            .iter()
            .filter(|v| !v.released() && !v.is_stolen())
            .count();
        assert!(held <= 1, "expected at most 1 held voice, got {held}");
    }

    #[test]
    fn the_cap_is_held_and_the_quietest_goes_first() {
        let i = Instrument {
            name: "pad".into(),
            voice: VoiceKind::Table,
            harmonics: vec![1.0],
            env: crate::model::Env {
                a: 2.0,
                d: 100.0,
                s: 1.0,
                r: 3000.0,
            },
            ..Instrument::default()
        };
        let insts = [Prepared::new(i)];
        let mut play = BTreeMap::new();
        play.insert(
            "quiet".into(),
            crate::model::Pattern::One("1? . . . . . . . . . . . . . . .".into()),
        );
        play.insert(
            "loud".into(),
            crate::model::Pattern::One("5! 6! 7! 8! 1! 2! 3! 4! 5! 6! 7! 8! 1! 2! 3! 4!".into()),
        );
        let mut sections = BTreeMap::new();
        sections.insert(
            "A".into(),
            Section {
                bars: 1,
                chords: "1".into(),
                play,
                ..Default::default()
            },
        );
        let song = Song {
            name: "test-cap".into(),
            key: "C".into(),
            mode: Mode::Major,
            step_ticks: 4,
            bar: 16,
            looped: false,
            polyphony: Some(16),
            tracks: vec![
                Track {
                    name: "quiet".into(),
                    inst: "pad".into(),
                    kind: TrackKind::Melody,
                    octave: 4,
                    vel: 0.2,
                    gate: 0.5,
                    ..Default::default()
                },
                Track {
                    name: "loud".into(),
                    inst: "pad".into(),
                    kind: TrackKind::Melody,
                    octave: 4,
                    vel: 1.0,
                    gate: 1.0,
                    ..Default::default()
                },
            ],
            sections,
            forms: vec!["A".into()],
            ..Default::default()
        };
        let (p, _) = run_player(&song, &insts, 1.1);
        let active = p.voices.iter().filter(|v| !v.is_stolen()).count();
        assert!(active <= 16, "polyphony exceeded cap: {active}");
        // The quiet released voice on track 0 should have been stolen first.
        assert!(
            p.voices.iter().all(|v| v.track != 0 || v.is_stolen()),
            "expected quiet released voice on track 0 to be stolen"
        );
    }

    #[test]
    fn a_section_can_change_key_meter_and_tempo() {
        let insts = [simple_inst()];
        let mut play_a = BTreeMap::new();
        play_a.insert("lead".into(), crate::model::Pattern::One("1 . . .".into()));
        let mut play_b = BTreeMap::new();
        play_b.insert("lead".into(), crate::model::Pattern::One("1 1 1".into()));
        let mut sections = BTreeMap::new();
        sections.insert(
            "A".into(),
            Section {
                bars: 1,
                chords: "1".into(),
                play: play_a,
                ..Default::default()
            },
        );
        sections.insert(
            "B".into(),
            Section {
                bars: 1,
                chords: "1".into(),
                play: play_b,
                key: Some("A".into()), // nearest from C is -3 semitones (A3 = 57)
                mode: Some(Mode::Minor),
                bar: Some(3),
                step_ticks: Some(20),
                tempo: Some("50".into()),
                bpm: None,
                beat: None, // half speed -> 40 ticks per step
            },
        );
        let song = Song {
            name: "test-sec".into(),
            key: "C".into(),
            mode: Mode::Major,
            step_ticks: 10,
            bar: 4,
            looped: false,
            tracks: vec![Track {
                name: "lead".into(),
                inst: "sine".into(),
                kind: TrackKind::Melody,
                octave: 4,
                vel: 0.8,
                gate: 0.9,
                ..Default::default()
            }],
            sections,
            forms: vec!["A B".into()],
            ..Default::default()
        };
        let (p, _) = run_player(&song, &insts, 3.0);
        let log = p.log.as_ref().unwrap();
        assert_eq!(log.len(), 4);
        assert_eq!(log[0].midi, 60); // C4
        assert_eq!(log[1].midi, 57); // A3 (nearest from C4 is -3)
        // Section B steps are 20 ticks at 50% tempo = 40 ticks = 32000 samples apart.
        let dt = log[2].at - log[1].at;
        assert!(
            (dt as i64 - 32_000).abs() <= 128,
            "expected ~32000 sample spacing in B, got {dt}"
        );
    }

    #[test]
    fn an_inversion_puts_its_bass_lowest() {
        let c = pattern::chords("1^3", Mode::Major).unwrap()[0];
        let tones = c.tones(Mode::Major);
        let bass_tone = c.tone(Mode::Major, c.bass); // E (+4)
        let voiced = voice_chord_over(&tones, 60, 4, bass_tone);
        assert_eq!(voiced[0].rem_euclid(12), (60 + 4) % 12);
        assert!(voiced.windows(2).all(|w| w[0] < w[1]));
    }

    #[cfg(feature = "orch")]
    #[test]
    fn the_same_seed_plays_the_showcase_the_same() {
        let lib = library();
        let idx = lib
            .songs
            .iter()
            .position(|s| s.name == "orch2-01-the-long-road-home")
            .expect("showcase song present");
        let insts: Vec<Prepared> = lib.instruments.iter().cloned().map(Prepared::new).collect();
        let by_name: BTreeMap<&str, usize> = lib
            .instruments
            .iter()
            .enumerate()
            .map(|(i, x)| (x.name.as_str(), i))
            .collect();
        let data = SongData::new(&lib.songs[idx], &|n| by_name.get(n).copied().unwrap_or(0));
        let run = || {
            let mut p = Player::new(idx, &data, 7, 0, 48_000.0);
            p.log = Some(Vec::new());
            let mut bufs: [Vec<f32>; 8] = std::array::from_fn(|_| vec![0.0; BLOCK]);
            let mut samples = Vec::new();
            for b in 0..400u64 {
                for buf in &mut bufs {
                    buf.fill(0.0);
                }
                let [a, bb, c, d, e, f, g, h] = &mut bufs;
                p.render(
                    &data,
                    &insts,
                    b * BLOCK as u64,
                    48_000.0,
                    [a, bb, c, d, e, f, g, h],
                );
                samples.extend_from_slice(&bufs[0]);
                samples.extend_from_slice(&bufs[1]);
            }
            (p.log.unwrap(), samples)
        };
        let (log1, s1) = run();
        let (log2, s2) = run();
        assert!(!log1.is_empty());
        assert_eq!(log1, log2);
        assert_eq!(s1, s2);
    }

    #[test]
    fn a_slur_after_a_rest_starts_a_new_voice() {
        let insts = [simple_inst()];
        let mut play = BTreeMap::new();
        play.insert(
            "lead".into(),
            crate::model::Pattern::One("5 . 6:l -".into()),
        );
        let mut sections = BTreeMap::new();
        sections.insert(
            "A".into(),
            Section {
                bars: 1,
                chords: "1".into(),
                play,
                ..Default::default()
            },
        );
        let song = Song {
            name: "test-slur-rest".into(),
            key: "C".into(),
            mode: Mode::Major,
            step_ticks: 10,
            bar: 4,
            looped: false,
            tracks: vec![Track {
                name: "lead".into(),
                inst: "sine".into(),
                kind: TrackKind::Melody,
                octave: 4,
                vel: 0.8,
                gate: 0.9,
                ..Default::default()
            }],
            sections,
            forms: vec!["A".into()],
            ..Default::default()
        };
        let (p, _) = run_player(&song, &insts, 0.55);
        // Second note had a rest before it, so it must spawn a fresh voice rather than reviving the old one.
        assert_eq!(p.log.as_ref().unwrap().len(), 2);
        assert_eq!(p.born, 2);
    }

    #[test]
    fn performance_grid_and_section_state() {
        let mut song = crate::engine::read_song(
            r#"name="test"
mood="performance"
key="C"
mode="major"
bar=4
beat=4
bpm=120
forms=["A B"]
[perform]
lookahead=true
[[tracks]]
name="lead"
kind="melody"
inst="sine"
octave=4
[sections.A]
bars=1
chords="1"
tempo="100/100+60"
[sections.A.play]
lead="1+3+5:@spic:e3 1_2_3 - 5"
[sections.B]
bars=1
chords="1"
[sections.B.play]
lead="1 - - -"
"#,
        )
        .unwrap();
        let (p, _) = run_player(&song, &[simple_inst()], 0.49);
        let log = p.log.unwrap();
        assert_eq!(log.len(), 7);
        assert_eq!(log[0].at, 5760);
        assert_eq!(log[0].at, log[2].at);
        assert_eq!(log[2].midi, 67);
        assert_eq!(log[4].at - log[3].at, 4960);
        assert_eq!(p.attack.art, Some("spic"));
        let (p, _) = run_player(&song, &[simple_inst()], 0.69);
        assert_eq!(p.attack.art, None);
        song.perform.as_mut().unwrap().human = 1.;
        let (a, x) = run_player(&song, &[simple_inst()], 1.);
        let (b, y) = run_player(&song, &[simple_inst()], 1.);
        assert_eq!(a.log, b.log);
        assert_eq!(x, y);
    }

    #[test]
    fn dynamics_persist_only_on_opted_in_tracks() {
        let mut song = crate::engine::read_song(
            r#"name="carry"
mood="test"
key="C"
mode="major"
bar=4
step_ticks=10
forms=["A"]
[[tracks]]
name="lead"
kind="melody"
inst="sine"
[sections.A]
bars=1
chords="1"
[sections.A.play]
lead="1:e3 -:e1 1 -"
"#,
        )
        .unwrap();
        let (_, old) = run_player(&song, &[simple_inst()], 0.65);
        song.perform = Some(Default::default());
        let (_, new) = run_player(&song, &[simple_inst()], 0.65);
        let rms = |x: &[f32]| x[23000..29000].iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!(rms(&new) < rms(&old) * 0.3);
    }
}
