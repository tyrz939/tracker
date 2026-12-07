//! The instruments' voices: FM, additive tables with unison and pulse width, Karplus-Strong
//! strings, struck modes, a pitched drum, filtered noise, a six-operator FM stack and a virtual
//! analog oscillator, each through its own filter and envelope. A voice is one note; the sequencer starts it with a delay in samples, so a note
//! lands on its sample, not on the block it falls in.

use crate::dsp::{Adsr, Modal, Pink, Pluck, Rng, Svf, Tables, pan_gains, read_table, sin_cycles};
use crate::dx::DxVoice;
use crate::model::{FilterKind, Instrument, VoiceKind};
use crate::va::{VaVoice, Wave};

/// What a tracker's effect column does to one note: the sequencer works it out from the
/// pattern's `Fx`, in samples and semitones.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VoiceFx {
    /// An arpeggio's three notes in semitones over the note (the first is 0), and how long
    /// each lasts in samples (0: none).
    pub arp: [f32; 3],
    pub arp_len: u32,
    /// Semitones away the note starts, gliding in over `glide_len` samples.
    pub glide: f32,
    pub glide_len: u32,
    /// Vibrato: Hz and semitones.
    pub vib_rate: f32,
    pub vib_depth: f32,
    /// Samples a swell from nothing (`vol_up`) or a fade to nothing takes (0: neither).
    pub vol_len: u32,
    pub vol_up: bool,
}

/// An instrument ready to play: its tables built.
#[derive(Clone, Debug)]
pub struct Prepared {
    pub inst: Instrument,
    tables: Option<Tables>,
}

impl Prepared {
    pub fn new(inst: Instrument) -> Prepared {
        let tables = (inst.voice == VoiceKind::Table).then(|| {
            let amps: Vec<f32> = if inst.harmonics.is_empty() {
                (1..=inst.partials.clamp(1, 32))
                    .map(|h| {
                        if inst.odd && h % 2 == 0 {
                            0.0
                        } else {
                            1.0 / f32::from(h).powf(inst.rolloff)
                        }
                    })
                    .collect()
            } else {
                inst.harmonics.clone()
            };
            Tables::new(&amps)
        });
        Prepared { inst, tables }
    }
}

/// The most unison voices a note has (a supersaw's seven).
const UNISON: usize = 7;

#[derive(Clone, Debug)]
enum Osc {
    Fm {
        pc: f32,
        pm: f32,
        pm2: f32,
        fb: f32,
        i1: f32,
        i1_floor: f32,
        i1_coef: f32,
        i2: f32,
        i2_coef: f32,
    },
    Table {
        phases: [f32; UNISON],
        ratios: [f32; UNISON],
        pans: [(f32, f32); UNISON],
        n: usize,
        breath: Svf,
        pink: Pink,
        formants: Vec<Svf>,
    },
    Pluck(Box<Pluck>),
    Bell {
        modes: Box<Modal>,
        strike: f32,
        strike_coef: f32,
        strike_f: Svf,
    },
    Drum {
        phase: f32,
        bend: f32,
        bend_coef: f32,
        click: f32,
        click_coef: f32,
        click_f: Svf,
    },
    Noise {
        pink: Pink,
    },
    Dx(Box<DxVoice>),
    Va {
        osc: Box<VaVoice>,
        /// The sync sweep: semitones the slave sits over the master at rest, how far the
        /// attack throws it and how much of that is left, and its slow sweep's phase.
        rest: f32,
        sweep: f32,
        sweep_coef: f32,
        lfo: f32,
        /// The slave's pitch over the master's, worked out every few samples.
        slave: f32,
        formants: Vec<Svf>,
    },
}

/// One sounding note.
#[derive(Clone, Debug)]
pub struct Voice {
    /// Which instrument (its index in the engine's list).
    pub inst: usize,
    /// Which track spawned this voice (for per-channel VU metering).
    pub track: u16,
    /// Optional MIDI note tag (used by live keyboard audition for note-off).
    pub midi: i32,
    /// Whether this voice has already been stolen and is fading out.
    stolen: bool,
    /// When it started, so a newer note can steal the oldest.
    pub born: u64,
    /// Samples to wait before it starts.
    delay: u32,
    /// Samples it sounds before its release; `None` until let go.
    gate: Option<u32>,
    env: Adsr,
    osc: Osc,
    filter: Option<(Svf, FilterKind)>,
    cutoff: f32,
    fenv: f32,
    fenv_coef: f32,
    hz: f32,
    amp: f32,
    gl: f32,
    gr: f32,
    pub send: f32,
    t: u32,
    vib_phase: f32,
    lfo_phase: f32,
    pwm_phase: f32,
    trem_phase: f32,
    rng: Rng,
    /// The effect column's doing, the pitch it has bent the note to, and its vibrato's phase.
    fx: Option<VoiceFx>,
    bend: f32,
    fx_vib: f32,
}

impl Voice {
    /// A note of `prep` at `hz`, `vel` (0 to 1.3), after `delay` samples, let go after `gate`.
    /// `song_s` is when it starts in the song, for LFOs that follow the song.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        prep: &Prepared,
        inst: usize,
        born: u64,
        hz: f32,
        vel: f32,
        pan: f32,
        delay: u32,
        gate: Option<u32>,
        sr: f32,
        seed: u32,
        song_s: f32,
    ) -> Voice {
        let i = &prep.inst;
        let mut rng = Rng::new(seed);
        let lfo_at = |rate: f32, rng: &mut Rng| {
            if i.sync {
                let p = song_s * rate;
                p - p.floor()
            } else {
                rng.f()
            }
        };
        let osc = match i.voice {
            VoiceKind::Fm => {
                let c = crate::dsp::fall_coef(i.index_ms.max(1.0), sr);
                let c2 = crate::dsp::fall_coef(i.mod2[2].max(1.0), sr);
                // A louder note is brighter: more index.
                let lift = 0.6 + 0.4 * vel;
                Osc::Fm {
                    pc: 0.0,
                    pm: 0.0,
                    pm2: 0.0,
                    fb: 0.0,
                    i1: i.index * lift,
                    i1_floor: i.index * i.index_sustain * lift,
                    i1_coef: c,
                    i2: i.mod2[1] * lift,
                    i2_coef: c2,
                }
            }
            VoiceKind::Table => {
                let n = usize::from(i.unison.clamp(1, UNISON as u8));
                let mut phases = [0.0; UNISON];
                let mut ratios = [1.0; UNISON];
                let mut pans = [(0.707, 0.707); UNISON];
                // The original instruments (unison at most 4, no pulse, the old stereo spread)
                // keep the detune and pan they were written with.
                let legacy = n <= 4 && i.pw == 0.0 && (i.spread - 0.6).abs() < 1e-3;
                for k in 0..n {
                    phases[k] = rng.f();
                    let spread = if n == 1 {
                        0.0
                    } else {
                        k as f32 / (n - 1) as f32 * 2.0 - 1.0
                    };
                    if legacy {
                        ratios[k] = 2f32.powf(spread * i.detune / 1200.0);
                        pans[k] = pan_gains((pan + spread * 0.6).clamp(-1.0, 1.0));
                    } else {
                        // A supersaw's voices crowd the middle: the outer ones detuned furthest.
                        let det = spread * (0.55 + 0.45 * spread.abs());
                        ratios[k] = 2f32.powf(det * i.detune / 1200.0);
                        let side = if k % 2 == 0 { spread } else { -spread };
                        pans[k] = pan_gains((pan + side * i.spread).clamp(-1.0, 1.0));
                    }
                }
                let formants = i
                    .formants
                    .iter()
                    .map(|f| Svf::new(f[0], f[1], sr))
                    .collect();
                Osc::Table {
                    phases,
                    ratios,
                    pans,
                    n,
                    breath: Svf::new(hz * 2.0, 1.5, sr),
                    pink: Pink::default(),
                    formants,
                }
            }
            VoiceKind::Pluck => {
                let t60 = i.sustain_s * (261.63 / hz).powf(0.5);
                Osc::Pluck(Box::new(Pluck::new(
                    hz,
                    sr,
                    (i.bright * (0.7 + 0.3 * vel)).min(1.0),
                    t60,
                    i.pick,
                    &mut rng,
                )))
            }
            VoiceKind::Bell => Osc::Bell {
                modes: Box::new(Modal::new(hz, &i.modes, i.beat, sr, 1.0)),
                strike: i.strike * vel,
                strike_coef: crate::dsp::fall_coef(25.0, sr),
                strike_f: Svf::new((hz * 6.0).min(9000.0), 1.2, sr),
            },
            VoiceKind::Drum => Osc::Drum {
                phase: 0.0,
                bend: 2f32.powf(i.drop / 12.0) - 1.0,
                bend_coef: crate::dsp::fall_coef(i.drop_ms, sr),
                click: i.click * vel,
                click_coef: crate::dsp::fall_coef(12.0, sr),
                click_f: Svf::new(3000.0, 0.8, sr),
            },
            VoiceKind::Noise => Osc::Noise {
                pink: Pink::default(),
            },
            VoiceKind::Dx => Osc::Dx(Box::new(DxVoice::new(&i.ops, hz, vel, pan, sr))),
            VoiceKind::Va => Osc::Va {
                osc: Box::new(VaVoice::new(
                    &i.va, i.unison, i.detune, i.spread, pan, sr, &mut rng,
                )),
                rest: i.va.sync + i.va.sync_vel * (vel.min(1.3) - 0.8),
                sweep: i.va.sync_env,
                sweep_coef: crate::dsp::fall_coef(i.va.sync_ms.max(1.0), sr),
                lfo: lfo_at(i.va.sync_lfo[0], &mut rng),
                slave: 1.0,
                formants: i
                    .formants
                    .iter()
                    .map(|f| Svf::new(f[0], f[1], sr))
                    .collect(),
            },
        };
        let (gl, gr) = pan_gains(pan);
        let (filter, cutoff) = match &i.filter {
            Some(f) => {
                let key = (hz / 261.63).powf(f.key);
                let v = 2f32.powf(f.vel * (vel - 0.8));
                let c = f.cutoff * key * v;
                (Some((Svf::new(c * 2f32.powf(f.env), f.q, sr), f.kind)), c)
            }
            None => (None, 0.0),
        };
        let fenv_coef = i
            .filter
            .map_or(0.0, |f| crate::dsp::fall_coef(f.env_ms, sr));
        Voice {
            inst,
            track: 0,
            midi: 0,
            stolen: false,
            born,
            delay,
            gate,
            env: Adsr::new(i.env.a, i.env.d, i.env.s, i.env.r, sr),
            osc,
            filter,
            cutoff,
            fenv: 1.0,
            fenv_coef,
            hz,
            amp: vel.clamp(0.0, 1.5).powf(1.4) * i.gain,
            gl,
            gr,
            send: i.send,
            t: 0,
            vib_phase: rng.f(),
            lfo_phase: lfo_at(i.filter.map_or(0.0, |f| f.lfo[0]), &mut rng),
            // Drawn only when the instrument uses them, so an older voice's noise stays put.
            pwm_phase: if i.pwm[0] > 0.0 {
                lfo_at(i.pwm[0], &mut rng)
            } else {
                0.0
            },
            trem_phase: if i.trem[0] > 0.0 {
                lfo_at(i.trem[0], &mut rng)
            } else {
                0.0
            },
            rng,
            fx: None,
            bend: 1.0,
            fx_vib: 0.0,
        }
    }

    /// The same note with a tracker's effect on it.
    pub fn with_fx(mut self, fx: VoiceFx) -> Voice {
        self.fx = Some(fx);
        self
    }

    /// Tags the voice with its track index for per-channel metering.
    pub fn with_track(mut self, track: u16) -> Voice {
        self.track = track;
        self
    }

    /// Tags the voice with its MIDI pitch (for live note-off lookup).
    pub fn with_midi(mut self, midi: i32) -> Voice {
        self.midi = midi;
        self
    }

    pub fn is_stolen(&self) -> bool {
        self.stolen
    }

    /// Lets the note go now.
    pub fn release(&mut self) {
        if self.delay > 0 {
            // Never started: it simply does not.
            self.env = Adsr::new(0.0, 0.0, 0.0, 0.0, 48_000.0);
            self.env.release();
            self.delay = 0;
            self.gate = None;
            self.amp = 0.0;
            return;
        }
        // A string keeps ringing under the release; the release is how long it is let ring.
        self.gate = None;
        self.env.release();
        if let Osc::Dx(d) = &mut self.osc {
            d.release();
        }
    }

    /// Fades out in a few milliseconds (a voice taken for a newer note).
    pub fn steal(&mut self, sr: f32) {
        self.stolen = true;
        self.gate = None;
        self.env.release_in(8.0, sr);
    }

    pub fn done(&self) -> bool {
        self.delay == 0 && self.env.done()
    }

    pub fn level(&self) -> f32 {
        self.env.level * self.amp
    }

    /// Adds the voice into the dry bus and the reverb, echo and chorus sends.
    /// Returns the peak stereo amplitude contributed during this block.
    pub fn render(&mut self, prep: &Prepared, sr: f32, outs: [&mut [f32]; 8]) -> f32 {
        let i = &prep.inst;
        let [ol, or, sl, sr_, el, er, cl, cr] = outs;
        let n = ol.len();
        let mut peak = 0.0f32;
        let pwm_rate = i.pwm[0] / sr;
        let trem_rate = i.trem[0] / sr;
        let vib_rate = i.vibrato[0] / sr;
        let vib_depth = i.vibrato[1];
        let vib_delay = (i.vibrato[2] * 0.001 * sr) as u32;
        let ramp = (0.3 * sr) as u32;
        let inv_sr = 1.0 / sr;
        let lfo = i.filter.map_or([0.0, 0.0], |f| f.lfo);
        let table_ix = prep.tables.as_ref().map(|t| t.for_hz(self.hz, sr));
        for k in 0..n {
            if self.delay > 0 {
                self.delay -= 1;
                continue;
            }
            if let Some(g) = &mut self.gate {
                if *g == 0 {
                    self.release();
                } else {
                    *g -= 1;
                }
            }
            let e = self.env.tick();
            if self.env.done() {
                break;
            }
            // Vibrato, easing in after its delay.
            let mut hz = self.hz;
            if vib_depth > 0.0 && self.t > vib_delay {
                let depth = vib_depth * ((self.t - vib_delay) as f32 / ramp as f32).min(1.0);
                self.vib_phase += vib_rate;
                hz *= 2f32.powf(depth * sin_cycles(self.vib_phase) / 12.0);
            }
            if let Some(fx) = &self.fx {
                // The effect column bends the pitch: a glide in, an arpeggio's steps, a vibrato.
                if self.t.is_multiple_of(8) {
                    let mut semis = 0.0;
                    if self.t < fx.glide_len {
                        semis += fx.glide * (1.0 - self.t as f32 / fx.glide_len as f32);
                    }
                    if let Some(note) = self.t.checked_div(fx.arp_len) {
                        semis += fx.arp[(note % 3) as usize];
                    }
                    if fx.vib_depth > 0.0 {
                        self.fx_vib += fx.vib_rate * 8.0 * inv_sr;
                        wrap(&mut self.fx_vib);
                        let ease = (self.t as f32 / (0.12 * sr)).min(1.0);
                        semis += fx.vib_depth * ease * sin_cycles(self.fx_vib);
                    }
                    self.bend = 2f32.powf(semis / 12.0);
                }
                hz *= self.bend;
            }
            let dt = hz * inv_sr;
            let (mut l, mut r) = match &mut self.osc {
                Osc::Fm {
                    pc,
                    pm,
                    pm2,
                    fb,
                    i1,
                    i1_floor,
                    i1_coef,
                    i2,
                    i2_coef,
                } => {
                    *pm += dt * i.ratio;
                    *pm2 += dt * i.mod2[0];
                    *pc += dt;
                    let m1 = sin_cycles(*pm + *fb * i.feedback);
                    *fb = m1;
                    let m2 = if *i2 > 1e-4 {
                        sin_cycles(*pm2) * *i2
                    } else {
                        0.0
                    };
                    let s = sin_cycles(*pc + (m1 * *i1 + m2) / std::f32::consts::TAU);
                    *i1 = *i1_floor + (*i1 - *i1_floor) * *i1_coef;
                    *i2 *= *i2_coef;
                    wrap(pc);
                    wrap(pm);
                    wrap(pm2);
                    (s, s)
                }
                Osc::Table {
                    phases,
                    ratios,
                    pans,
                    n,
                    breath,
                    pink,
                    formants,
                } => {
                    let t = table_ix.unwrap_or(&[]);
                    let (mut l, mut r) = (0.0, 0.0);
                    // A pulse: the table less itself a width later.
                    let width = if i.pw > 0.0 {
                        self.pwm_phase += pwm_rate;
                        wrap(&mut self.pwm_phase);
                        (i.pw + i.pwm[1] * sin_cycles(self.pwm_phase)).clamp(0.03, 0.97)
                    } else {
                        0.0
                    };
                    for u in 0..*n {
                        phases[u] += dt * ratios[u];
                        wrap(&mut phases[u]);
                        let mut s = if t.is_empty() {
                            sin_cycles(phases[u])
                        } else {
                            read_table(t, phases[u])
                        };
                        if width > 0.0 {
                            let q = phases[u] + width;
                            s = 0.5
                                * (s - if t.is_empty() {
                                    sin_cycles(q)
                                } else {
                                    read_table(t, q)
                                });
                        }
                        l += s * pans[u].0;
                        r += s * pans[u].1;
                    }
                    let norm = 1.0 / (*n as f32).sqrt();
                    l *= norm;
                    r *= norm;
                    if i.breath > 0.0 {
                        let b = breath.tick(pink.run(self.rng.bi())).1 * i.breath * 4.0;
                        l += b;
                        r += b;
                    }
                    if !formants.is_empty() {
                        let (mut fl, mut fr) = (0.0, 0.0);
                        let m = 0.5 * (l + r);
                        let side = 0.5 * (l - r);
                        for (f, row) in formants.iter_mut().zip(&i.formants) {
                            // A band's peak gain is its q: take it back out, so `gain` is the formant's own.
                            let b = f.tick(m).1 * row[2] / row[1];
                            fl += b;
                            fr += b;
                        }
                        l = fl + side * 0.5;
                        r = fr - side * 0.5;
                    }
                    (l, r)
                }
                Osc::Pluck(p) => {
                    let s = p.tick();
                    (s, s)
                }
                Osc::Bell {
                    modes,
                    strike,
                    strike_coef,
                    strike_f,
                } => {
                    let mut s = modes.tick();
                    if *strike > 1e-4 {
                        s += strike_f.tick(self.rng.bi()).1 * *strike;
                        *strike *= *strike_coef;
                    }
                    (s, s)
                }
                Osc::Drum {
                    phase,
                    bend,
                    bend_coef,
                    click,
                    click_coef,
                    click_f,
                } => {
                    *phase += dt * (1.0 + *bend);
                    *bend *= *bend_coef;
                    wrap(phase);
                    let mut s = sin_cycles(*phase);
                    if *click > 1e-4 {
                        s += click_f.tick(self.rng.bi()).1 * *click;
                        *click *= *click_coef;
                    }
                    (s, s)
                }
                Osc::Noise { pink } => {
                    let s = pink.run(self.rng.bi()) * 3.0;
                    (s, s)
                }
                Osc::Dx(d) => {
                    if self.t % 64 == 63 && d.silent() {
                        // Every carrier has rung out: the note is over.
                        self.env.release_in(6.0, sr);
                    }
                    d.tick(hz / self.hz)
                }
                Osc::Va {
                    osc,
                    rest,
                    sweep,
                    sweep_coef,
                    lfo,
                    slave,
                    formants,
                } => {
                    let va = &i.va;
                    let width = if va.wave == Wave::Pulse {
                        self.pwm_phase += pwm_rate;
                        wrap(&mut self.pwm_phase);
                        let w = if i.pw > 0.0 { i.pw } else { 0.5 };
                        (w + i.pwm[1] * sin_cycles(self.pwm_phase)).clamp(0.04, 0.96)
                    } else {
                        0.5
                    };
                    if va.wave == Wave::Sync {
                        if self.t.is_multiple_of(16) {
                            *lfo += va.sync_lfo[0] * 16.0 * inv_sr;
                            wrap(lfo);
                            let semis = *rest + *sweep + va.sync_lfo[1] * sin_cycles(*lfo);
                            *slave = 2f32.powf(semis.clamp(0.0, 60.0) / 12.0);
                        }
                        *sweep *= *sweep_coef;
                    }
                    let (mut l, mut r) = osc.tick(dt, width, *slave);
                    if !formants.is_empty() {
                        // A vowel over the tone: the bands on the middle, the sides thinned.
                        let m = 0.5 * (l + r);
                        let side = 0.5 * (l - r);
                        let mut f = 0.0;
                        for (band, row) in formants.iter_mut().zip(&i.formants) {
                            f += band.tick(m).1 * row[2] / row[1];
                        }
                        l = f + side * 0.5;
                        r = f - side * 0.5;
                    }
                    (l, r)
                }
            };
            if let Some((f, kind)) = &mut self.filter {
                if self.t.is_multiple_of(16) {
                    let fi = i.filter.unwrap_or_default();
                    let mut c = self.cutoff * 2f32.powf(fi.env * self.fenv);
                    if lfo[1] > 0.0 {
                        self.lfo_phase += lfo[0] * 16.0 * inv_sr;
                        c *= 2f32.powf(lfo[1] * sin_cycles(self.lfo_phase));
                    }
                    f.set(c, fi.q, sr);
                }
                self.fenv *= self.fenv_coef;
                if self.osc.stereo() {
                    // A stereo voice's filter runs on the middle; the sides keep their width.
                    let m = 0.5 * (l + r);
                    let side = 0.5 * (l - r);
                    let fm = f.run(m, *kind);
                    l = fm + side * 0.6;
                    r = fm - side * 0.6;
                } else {
                    l = f.run(l, *kind);
                    r = l;
                }
            }
            let mut g = e * self.amp;
            if i.trem[1] > 0.0 {
                self.trem_phase += trem_rate;
                wrap(&mut self.trem_phase);
                g *= 1.0 - i.trem[1] * (0.5 + 0.5 * sin_cycles(self.trem_phase));
            }
            if let Some(fx) = &self.fx
                && fx.vol_len > 0
            {
                let x = (self.t as f32 / fx.vol_len as f32).min(1.0);
                g *= if fx.vol_up { x } else { 1.0 - x };
            }
            // A table voice panned each of its unison voices already.
            let (vl, vr) = if self.osc.stereo() {
                (l * g, r * g)
            } else {
                (l * g * self.gl, r * g * self.gr)
            };
            peak = peak.max(vl.abs()).max(vr.abs());
            ol[k] += vl;
            or[k] += vr;
            sl[k] += vl * self.send;
            sr_[k] += vr * self.send;
            if i.echo > 0.0 {
                el[k] += vl * i.echo;
                er[k] += vr * i.echo;
            }
            if i.chorus > 0.0 {
                cl[k] += vl * i.chorus;
                cr[k] += vr * i.chorus;
            }
            self.t += 1;
        }
        peak
    }
}

impl Osc {
    /// The oscillator placed its own voices across the stereo field (the track's pan and all).
    fn stereo(&self) -> bool {
        matches!(self, Osc::Table { .. } | Osc::Dx(_) | Osc::Va { .. })
    }
}

#[inline]
fn wrap(p: &mut f32) {
    if *p >= 1.0 {
        *p -= p.floor();
    }
}
