//! The sequencer. A step is a whole number of ticks, and a tick is 1/60 s. It is deterministic:
//! the seed picks the form, the patterns and the instruments, and each loop draws its small
//! changes (a note that may or may not sound, a drift's wanderings) from the seed and the loop
//! number, so the same seed always plays the same way.

use crate::dsp::Rng;
use crate::model::{Mode, Song, SongFx, TrackKind};
use crate::pattern::{self, Chord, Fx, Step};
use crate::voice::{Prepared, Voice, VoiceFx};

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
    pub name: String,
    pub kind: TrackKind,
    /// The instrument and its alternatives, by index into the engine's instruments.
    pub insts: Vec<usize>,
    pub octave: i32,
    pub vel: f32,
    pub pan: f32,
    pub voices: u8,
    pub gate: f32,
    pub drift: Option<(Vec<i32>, [u32; 2], [u32; 2])>,
}

/// A section ready to play.
#[derive(Clone, Debug)]
pub struct SecData {
    pub name: String,
    pub bars: u32,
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
            .map(|t| TrackData {
                name: t.name.clone(),
                kind: t.kind,
                insts: std::iter::once(&t.inst)
                    .chain(&t.alt)
                    .map(|n| inst_index(n))
                    .collect(),
                octave: t.octave,
                vel: t.vel,
                pan: t.pan,
                voices: t.voices,
                gate: t.gate,
                drift: t
                    .drift
                    .as_ref()
                    .map(|d| (pattern::degrees(&d.pool).unwrap_or_default(), d.gap, d.len)),
            })
            .collect();
        let names: Vec<&String> = s.sections.keys().collect();
        let sections = s
            .sections
            .iter()
            .map(|(name, sec)| SecData {
                name: name.clone(),
                bars: sec.bars,
                chords: pattern::chords(&sec.chords, s.mode).unwrap_or_default(),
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
            tracks,
            sections,
            forms,
        }
    }

    /// Estimated musical BPM (assuming 4 steps per beat for 12/16-step bars, 2 for 8-step bars,
    /// 3 for 6/9/12-step waltz bars, etc.).
    pub fn bpm(&self) -> f32 {
        let spb = match self.bar {
            16 | 32 => 4.0,
            12 => 3.0,
            8 => 2.0,
            6 => 2.0,
            _ => 4.0,
        };
        3600.0 / (self.step_ticks.max(1) as f32 * spb)
    }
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
    drift_wait: Vec<u32>,
    /// Live mixer controls per track.
    pub muted: Vec<bool>,
    pub solo: Vec<bool>,
    pub track_peaks: Vec<f32>,
    pub track_flash: Vec<f32>,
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
            voices: Vec::with_capacity(64),
            last_midi: vec![None; ntr],
            drift_wait: vec![0; ntr],
            muted: vec![false; ntr],
            solo: vec![false; ntr],
            track_peaks: vec![0.0; ntr],
            track_flash: vec![0.0; ntr],
            ended: false,
            rng: pick,
            born: 0,
            log: None,
            buf: std::array::from_fn(|_| Vec::new()),
        };
        p.pick(data);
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
            .map(|s| (s.bars * data.bar.max(1)).max(1))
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
        self.last_midi.fill(None);
    }

    /// Re-synchronizes state after live editing of `SongData` (bars, tracks, tempo, instruments).
    pub fn sync_song(&mut self, data: &SongData, sr: f32) {
        let tick = (sr / 60.0).round() as u64;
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
        if let Some(&sec_ix) = data
            .forms
            .get(self.form)
            .and_then(|f| f.get(self.form_pos))
            && let Some(sec) = data.sections.get(sec_ix)
        {
            let max_s = (sec.bars * data.bar.max(1)).max(1);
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
        (self.gain <= 0.0 && self.target <= 0.0) || (self.ended && self.voices.is_empty())
    }

    pub fn target(&self) -> f32 {
        self.target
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
        for b in &mut self.buf {
            b.clear();
            b.resize(n, 0.0);
        }
        let [bl, br, bsl, bsr, bel, ber, bcl, bcr] = &mut self.buf;
        let g0 = data.gain;
        for v in &mut self.voices {
            if v.inst >= insts.len() {
                continue;
            }
            let pk = v.render(&insts[v.inst], sr, [bl, br, bsl, bsr, bel, ber, bcl, bcr]);
            let ti = v.track as usize;
            if let Some(tp) = self.track_peaks.get_mut(ti) {
                *tp = tp.max(pk * g0 * self.gain);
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
        let bar = data.bar.max(1);
        let chord_ix = ((s / bar) * 2 + (s % bar) * 2 / bar) as usize;
        let Some(&chord) = sec.chords.get(chord_ix).or_else(|| sec.chords.first()) else {
            self.advance(data, sec.bars, bar);
            return;
        };
        let hum = (data.humanize_ms * 0.001 * sr) as u32;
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
            let fx = sec
                .fx
                .get(ti)
                .and_then(|a| a.get(alt))
                .and_then(|f| f.get(s as usize))
                .copied()
                .filter(Fx::any);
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
            let base = 12 * (track.octave + 1) + data.tonic + xpose;
            let (notes, vel, chromatic): (Vec<i32>, f32, bool) = match (tok, track.kind) {
                (Step::Rest | Step::Hold, _) => continue,
                (Step::Note { maybe: true, .. } | Step::Hit { maybe: true, .. }, _)
                    if self.rng.f() < 0.5 =>
                {
                    continue;
                }
                (
                    Step::Note {
                        deg, acc, oct, vel, ..
                    },
                    TrackKind::Melody | TrackKind::Drum,
                ) => (
                    vec![base + pattern::degree(data.mode, deg) + acc + 12 * oct],
                    vel,
                    acc != 0,
                ),
                (
                    Step::Note {
                        deg, acc, oct, vel, ..
                    },
                    _,
                ) => {
                    let borrowed = chord.acc != 0 || chord.third.is_some();
                    (
                        vec![base + chord.tone(data.mode, deg) + acc + 12 * oct],
                        vel,
                        acc != 0 || borrowed,
                    )
                }
                (Step::Hit { vel, .. }, TrackKind::Chord) => {
                    let tones = chord.tones(data.mode);
                    (
                        voice_chord(&tones, base, track.voices),
                        vel,
                        chord.acc != 0 || chord.third.is_some(),
                    )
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
                    let midi = base + chord.tone(data.mode, k);
                    let gate = ((l as f32 - 1.0 + track.gate) * self.step_len as f32) as u32;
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
                    let midi = crate::view::drum_midi(hz, data.tonic);
                    (vec![midi], vel, false)
                }
            };
            let gate = ((holds as f32 + track.gate) * self.step_len as f32) as u32;
            let inst_idx = self.inst[ti].min(insts.len().saturating_sub(1));
            let strum = if insts[inst_idx].inst.voice == crate::model::VoiceKind::Pluck
                && notes.len() > 1
            {
                (0.016 * sr) as u32
            } else {
                0
            };
            let vfx = fx.map(|f| {
                let step = self.step_len as f32;
                let mut v = VoiceFx::default();
                if f.arp_ticks > 0 {
                    let up = |k: i32| -> f32 {
                        if !f.arp_degrees {
                            return k as f32;
                        }
                        match (tok, track.kind) {
                            (Step::Note { deg, .. }, TrackKind::Bass | TrackKind::Arp) => {
                                (chord.tone(data.mode, deg + k) - chord.tone(data.mode, deg)) as f32
                            }
                            (Step::Note { deg, .. }, _) => {
                                (pattern::degree(data.mode, deg + k)
                                    - pattern::degree(data.mode, deg))
                                    as f32
                            }
                            _ => k as f32,
                        }
                    };
                    v.arp = [0.0, up(f.arp[0]), up(f.arp[1])];
                    v.arp_len =
                        (self.step_len / u64::from(data.step_ticks.max(1))) as u32 * f.arp_ticks;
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
            if let Some(&m) = notes.first() {
                self.last_midi[ti] = Some(m);
            }
            if let Some(fl) = self.track_flash.get_mut(ti) {
                *fl = 1.0;
            }
            for (j, &midi) in notes.iter().enumerate() {
                let h = if hum > 0 { self.rng.range(0, hum) } else { 0 };
                let v = track.vel * vel * (1.0 + 0.12 * (self.rng.f() - 0.5));
                if strikes > 1 {
                    let every = (self.step_len as u32 / strikes).max(1);
                    let each = (every as f32 * track.gate) as u32;
                    for k in 0..strikes * (holds + 1) {
                        self.play(
                            insts,
                            ti as u16,
                            inst_idx,
                            midi,
                            v,
                            track.pan,
                            off + h + every * k,
                            each,
                            sr,
                            chromatic,
                            vfx,
                        );
                    }
                    continue;
                }
                self.play(
                    insts,
                    ti as u16,
                    inst_idx,
                    midi,
                    v,
                    track.pan,
                    off + h + strum * j as u32,
                    gate,
                    sr,
                    chromatic,
                    vfx,
                );
            }
        }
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
        self.born += 1;
        let hz = crate::dsp::midi_hz(midi as f32);
        let seed = self.rng.next_u32();
        let song_s = (self.next_at - self.started + u64::from(delay)) as f32 / sr;
        let voice = Voice::new(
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
        )
        .with_track(track)
        .with_midi(midi);
        self.voices.push(match fx {
            Some(fx) => voice.with_fx(fx),
            None => voice,
        });
    }

    /// Where the playhead is, for the pattern grid and mixer.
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
