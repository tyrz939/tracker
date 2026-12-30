//! The instruments' voices: FM, additive tables with unison and pulse width, Karplus-Strong
//! strings, struck modes, a pitched drum, filtered noise, a six-operator FM stack and a virtual
//! analog oscillator, each through its own filter and envelope. A voice is one note; the sequencer starts it with a delay in samples, so a note
//! lands on its sample, not on the block it falls in.

use crate::dsp::{
    Adsr, Modal, OnePole, Pink, Pluck, Rng, Svf, Tables, pan_gains, read_table, sin_cycles,
};
use crate::dx::DxVoice;
use crate::ens::EnsVoice;
use crate::model::{FilterKind, Instrument, VoiceKind};
use crate::va::{VaVoice, Wave};

#[cfg(feature = "p3")]
#[path = "fast.rs"]
pub(crate) mod fast;

/// Piecewise-linear dynamic expression curve (at most 8 points) across a note and its holds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Curve {
    pub n: u8,
    pub at: [u32; 8],
    pub to: [f32; 8],
}

impl Curve {
    /// Evaluates the expression multiplier at sample offset `t`.
    #[inline]
    pub fn eval(&self, t: u32) -> f32 {
        let n = self.n as usize;
        if n == 0 {
            return 1.0;
        }
        if n == 1 || t <= self.at[0] {
            return self.to[0];
        }
        let last = n - 1;
        if t >= self.at[last] {
            return self.to[last];
        }
        for i in 0..last {
            if t < self.at[i + 1] {
                let dt = (self.at[i + 1] - self.at[i]).max(1) as f32;
                let u = (t - self.at[i]) as f32 / dt;
                let (a, b) = (self.to[i], self.to[i + 1]);
                return if a > 0.0 && b > 0.0 {
                    a * (b / a).powf(u)
                } else {
                    a + (b - a) * u
                };
            }
        }
        self.to[last]
    }
}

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
    /// Dynamic expression hairpins (`:eN` on note and hold rows).
    pub curve: Curve,
}

/// An instrument ready to play: its tables built.
#[derive(Clone, Debug)]
pub struct Prepared {
    pub zones: Option<std::sync::Arc<[crate::pack::Zone]>>,
    pub inst: Instrument,
    tables: Option<Tables>,
}

impl Prepared {
    /// Whether it is struck or plucked and left to ring.
    pub fn rings(&self) -> bool {
        self.zones
            .as_ref()
            .is_some_and(|z| z.iter().any(|z| z.mode == "ring"))
    }
    pub fn new(inst: Instrument) -> Prepared {
        let tables = matches!(inst.voice, VoiceKind::Table | VoiceKind::Ens).then(|| {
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
        Prepared {
            inst,
            tables,
            zones: None,
        }
    }
}

/// The most unison voices a note has (a supersaw's seven).
const UNISON: usize = 7;

#[derive(Clone, Debug)]
enum Osc {
    Sample,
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
        drop_bend: f32,
        drop_coef: f32,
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
    Ens(Box<EnsVoice>),
}

/// One sounding note.
#[derive(Clone, Debug)]
pub struct Voice {
    pub(crate) sample: Option<crate::smp::Sample>,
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
    /// The cutoff the fast path last set the filter to (0: none yet).
    #[cfg(feature = "p3")]
    set_at: f32,
    hz: f32,
    vel: f32,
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
    /// Slur pitch multiplier and log-domain glide state.
    pitch: f32,
    slide_from: f32,
    slide_to: f32,
    slide_len: u32,
    slide_t: u32,
    /// Dynamic expression level and per-sample smoothed gain multiplier.
    x: f32,
    xg: f32,
    xg_target: f32,
    xg_step: f32,
    curve: Curve,
    curve_t0: u32,
    /// Stereo-preserving body resonance bands (empty unless instrument defines `body`).
    body: Vec<[Svf; 2]>,
    /// Distance air absorption and dry attenuation (inactive at depth 0).
    air: Option<[OnePole; 2]>,
    dry: f32,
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
        Self::attack(
            prep,
            inst,
            born,
            hz,
            vel,
            pan,
            delay,
            gate,
            sr,
            seed,
            song_s,
            Default::default(),
        )
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn attack(
        prep: &Prepared,
        inst: usize,
        born: u64,
        hz: f32,
        vel: f32,
        pan: f32,
        mut delay: u32,
        gate: Option<u32>,
        sr: f32,
        seed: u32,
        song_s: f32,
        attack: crate::smp::Attack,
    ) -> Voice {
        let sample = if prep.zones.is_some() {
            crate::smp::Sample::new(
                prep,
                (69. + 12. * (hz / 440.).log2()).round() as i32,
                pan,
                gate,
                &mut delay,
                sr,
                attack,
            )
        } else {
            None
        };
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
            VoiceKind::Sample => Osc::Sample,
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
            VoiceKind::Bell => {
                let mut modes = Box::new(Modal::new(hz, &i.modes, i.beat, sr, 1.0));
                let (drop_bend, drop_coef) = if i.drop != 0.0 {
                    let b = 2f32.powf(i.drop / 12.0) - 1.0;
                    modes.bend(1.0 + b);
                    (b, crate::dsp::fall_coef(i.drop_ms, sr))
                } else {
                    (0.0, 0.0)
                };
                Osc::Bell {
                    modes,
                    strike: i.strike * vel,
                    strike_coef: crate::dsp::fall_coef(25.0, sr),
                    strike_f: Svf::new((hz * 6.0).min(9000.0), 1.2, sr),
                    drop_bend,
                    drop_coef,
                }
            }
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
            VoiceKind::Ens => Osc::Ens(Box::new(EnsVoice::new(i, hz, pan, sr, &mut rng))),
        };
        let body: Vec<[Svf; 2]> = if i.body.is_empty() {
            Vec::new()
        } else {
            i.body
                .iter()
                .map(|b| [Svf::new(b[0], b[1], sr), Svf::new(b[0], b[1], sr)])
                .collect()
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
            sample,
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
            #[cfg(feature = "p3")]
            set_at: 0.0,
            hz,
            vel,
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
            pitch: 1.0,
            slide_from: 1.0,
            slide_to: 1.0,
            slide_len: 0,
            slide_t: 0,
            x: 1.0,
            xg: 1.0,
            xg_target: 1.0,
            xg_step: 0.0,
            curve: Curve::default(),
            curve_t0: 0,
            body,
            air: None,
            dry: 1.0,
        }
    }

    /// The same note with a tracker's effect on it.
    pub fn with_fx(mut self, fx: VoiceFx) -> Voice {
        if fx.curve.n > 0 {
            self.curve = fx.curve;
            self.curve_t0 = 0;
            self.x = fx.curve.to[0];
            self.xg = self.x.max(0.0).powf(1.4);
            self.xg_target = self.xg;
            self.xg_step = 0.0;
        }
        self.fx = Some(fx);
        self
    }

    /// Applies stage depth: attenuates the dry/echo/chorus buses and adds air absorption while
    /// keeping the reverberant send level full.
    pub fn with_depth(mut self, depth: f32, sr: f32) -> Voice {
        let d = depth.clamp(0.0, 1.0);
        if d > 0.0 {
            self.dry = 1.0 / (1.0 + 1.8 * d);
            let cut = 20_000.0 * 0.25f32.powf(d);
            self.air = Some([OnePole::new(cut, sr), OnePole::new(cut, sr)]);
        }
        self
    }

    /// Slurs a live voice to a new pitch without restarting its attack envelope.
    #[allow(clippy::too_many_arguments)]
    pub fn slur(
        &mut self,
        hz: f32,
        glide: u32,
        gate: u32,
        curve: Curve,
        carry_expr: bool,
        vib: [f32; 2],
        sr: f32,
    ) -> bool {
        if self.stolen || self.env.done() {
            return false;
        }
        match &self.osc {
            Osc::Pluck(_) | Osc::Bell { .. } | Osc::Noise { .. } => return false,
            Osc::Dx(_) if self.released() => return false,
            _ => {}
        }
        self.slide_from = self.pitch;
        self.slide_to = hz / self.hz.max(1.0);
        self.slide_len = glide;
        self.slide_t = 0;
        if glide == 0 {
            self.pitch = self.slide_to;
        }
        self.gate = Some(gate);
        self.env.regate();
        if curve.n > 0 {
            let mut c = curve;
            if carry_expr {
                c.to[0] = self.x;
            } else {
                // Smoothly ramp from current expression to the slurred note's dynamic mark over
                // at least 20 ms (or the slur glide time) so neither amp nor tilt clicks.
                let ramp = glide.max((0.020 * sr) as u32);
                let target = c.to[0];
                if (target - self.x).abs() > 1e-4 {
                    if c.n == 1 {
                        c.n = 2;
                        c.at[0] = 0;
                        c.to[0] = self.x;
                        c.at[1] = ramp;
                        c.to[1] = target;
                    } else if (c.n as usize) < 8 {
                        let reach = ramp.min(c.at[1].max(1));
                        let old_n = c.n as usize;
                        for k in (1..old_n).rev() {
                            c.at[k + 1] = c.at[k];
                            c.to[k + 1] = c.to[k];
                        }
                        c.at[0] = 0;
                        c.to[0] = self.x;
                        c.at[1] = reach;
                        c.to[1] = target;
                        c.n += 1;
                    } else {
                        c.to[0] = self.x;
                    }
                }
            }
            self.curve = c;
            self.curve_t0 = self.t;
        }
        if vib[1] > 0.0 {
            let fx = self.fx.get_or_insert_with(VoiceFx::default);
            fx.vib_rate = vib[0];
            fx.vib_depth = vib[1];
        } else if let Some(fx) = &mut self.fx {
            fx.vib_rate = 0.0;
            fx.vib_depth = 0.0;
        }
        true
    }

    /// Chokes a voice on a monophonic track with a short smooth fade.
    pub fn choke(&mut self, ms: f32, sr: f32) {
        if let Some(s) = &mut self.sample {
            s.fade(self.t, ms, false);
            return;
        }
        self.gate = None;
        self.env.release_in(ms, sr);
    }

    /// Whether the note has been let go and is in its release tail.
    pub fn released(&self) -> bool {
        if let Some(s) = &self.sample {
            return s.released(self.t);
        }
        self.gate.is_none() && self.env.stage == crate::dsp::Stage::Release
    }

    /// How many samples this voice has been sounding.
    pub fn age(&self) -> u32 {
        self.t
    }

    /// Tags the voice with its track index for per-channel metering.
    pub(crate) fn transition(&mut self, delay: u32, leg: bool) {
        if let Some(s) = &mut self.sample
            && (leg || s.ring)
        {
            let at = self.t + delay.saturating_sub(self.delay);
            if leg {
                s.fade(at, 65., true)
            } else {
                s.damp(at)
            }
        }
    }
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
        if let Some(s) = &mut self.sample {
            if s.ring {
                s.damp(self.t)
            } else {
                s.let_go(self.t)
            }
            return;
        }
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
        if let Some(s) = &mut self.sample {
            self.stolen = true;
            s.fade(self.t, 20., false);
            if self.delay > 0 {
                s.done = true
            }
            return;
        }
        self.stolen = true;
        self.gate = None;
        self.env.release_in(8.0, sr);
    }

    pub fn done(&self) -> bool {
        if let Some(s) = &self.sample {
            return s.done;
        }
        self.delay == 0 && self.env.done()
    }

    pub fn level(&self) -> f32 {
        if let Some(s) = &self.sample {
            return s.level * self.vel;
        }
        if self.curve.n > 0 {
            self.env.level * self.amp * self.xg
        } else {
            self.env.level * self.amp
        }
    }

    /// Adds the voice into the dry bus and the reverb, echo and chorus sends.
    /// Returns the peak stereo amplitude contributed during this block.
    pub fn render(&mut self, prep: &Prepared, sr: f32, outs: [&mut [f32]; 8]) -> f32 {
        let i = &prep.inst;
        let [ol, or, sl, sr_, el, er, cl, cr] = outs;
        let n = ol.len();
        let mut peak = 0.0f32;
        if let Some(s) = &mut self.sample {
            for k in 0..n {
                if self.delay > 0 {
                    self.delay -= 1;
                    continue;
                }
                let [mut l, mut r] = s.tick(self.t, self.curve);
                if let Some([a, b]) = &mut self.air {
                    l = a.lp(l) * self.dry;
                    r = b.lp(r) * self.dry;
                }
                self.t += 1;
                let g = self.vel * i.gain;
                ol[k] += l * g;
                or[k] += r * g;
                sl[k] += l * g * i.send;
                sr_[k] += r * g * i.send;
                peak = peak.max(l.abs().max(r.abs()) * g);
                if s.done {
                    break;
                }
            }
            return peak;
        }
        let pwm_rate = i.pwm[0] / sr;
        let trem_rate = i.trem[0] / sr;
        let vib_rate = i.vibrato[0] / sr;
        let vib_depth = i.vibrato[1];
        let vib_delay = (i.vibrato[2] * 0.001 * sr) as u32;
        let ramp = (0.3 * sr) as u32;
        let inv_sr = 1.0 / sr;
        let lfo = i.filter.map_or([0.0, 0.0], |f| f.lfo);
        let table_hz = if self.pitch != 1.0 || self.slide_to != 1.0 {
            self.hz * self.slide_to.max(self.pitch)
        } else {
            self.hz
        };
        let table_ix = prep.tables.as_ref().map(|t| t.for_hz(table_hz, sr));
        let is_ens = matches!(self.osc, Osc::Ens(_));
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
            // Dynamic expression curve update (no-op when no curve).
            if self.curve.n > 0 {
                if self.t.is_multiple_of(16) {
                    let rel = self.t.saturating_sub(self.curve_t0);
                    self.x = self.curve.eval(rel);
                    self.xg_target = self.x.max(0.0).powf(1.4);
                    self.xg_step = (self.xg_target - self.xg) / 16.0;
                }
                self.xg = (self.xg + self.xg_step).max(0.0);
            }
            let dyn_oct = if self.curve.n > 0 && i.dynamics != 0.0 {
                i.dynamics * self.x.max(0.05).log2()
            } else {
                0.0
            };
            // Vibrato, easing in after its delay (skipped for Ens, whose players carry their own).
            let mut hz = self.hz;
            if self.slide_t < self.slide_len {
                if self.slide_t.is_multiple_of(8) {
                    let u = (self.slide_t as f32 / self.slide_len as f32).min(1.0);
                    self.pitch = self.slide_from * (self.slide_to / self.slide_from).powf(u);
                }
                self.slide_t += 1;
                if self.slide_t >= self.slide_len {
                    self.pitch = self.slide_to;
                }
            }
            if self.pitch != 1.0 {
                hz *= self.pitch;
            }
            if !is_ens && vib_depth > 0.0 && self.t > vib_delay {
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
                Osc::Sample => (0., 0.),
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
                    let idx_scale = if dyn_oct != 0.0 {
                        2f32.powf(0.5 * dyn_oct)
                    } else {
                        1.0
                    };
                    let s = sin_cycles(*pc + (m1 * (*i1 * idx_scale) + m2) / std::f32::consts::TAU);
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
                    drop_bend,
                    drop_coef,
                } => {
                    if drop_bend.abs() > 1e-4 {
                        if self.t.is_multiple_of(16) {
                            modes.bend(1.0 + *drop_bend);
                        }
                        *drop_bend *= *drop_coef;
                        if drop_bend.abs() <= 1e-4 {
                            *drop_bend = 0.0;
                            modes.bend(1.0);
                        }
                    }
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
                Osc::Ens(ens) => {
                    let t = table_ix.unwrap_or(&[]);
                    let level = e * self.x * self.vel / 0.8;
                    ens.tick(t, hz, dt, level)
                }
            };
            if !self.body.is_empty() {
                let mix = i.body_mix;
                let mono = !self.osc.stereo();
                let (mut bl, mut br) = (0.0f32, 0.0f32);
                for (pair, row) in self.body.iter_mut().zip(&i.body) {
                    let scale = row[2] / row[1].max(0.1);
                    let fl = pair[0].tick(l).1 * scale;
                    bl += fl;
                    if mono {
                        br += fl;
                    } else {
                        br += pair[1].tick(r).1 * scale;
                    }
                }
                l = l * (1.0 - mix) + bl * mix;
                r = r * (1.0 - mix) + br * mix;
            }
            if let Some((f, kind)) = &mut self.filter {
                if self.t.is_multiple_of(16) {
                    let fi = i.filter.unwrap_or_default();
                    let mut c = self.cutoff * 2f32.powf(fi.env * self.fenv);
                    if dyn_oct != 0.0 {
                        c *= 2f32.powf(dyn_oct);
                    }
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
            if self.curve.n > 0 {
                g *= self.xg;
            }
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
            // A table or ensemble voice panned each of its voices already.
            let (mut vl, mut vr) = if self.osc.stereo() {
                (l * g, r * g)
            } else {
                (l * g * self.gl, r * g * self.gr)
            };
            if let Some(air) = &mut self.air {
                vl = air[0].lp(vl);
                vr = air[1].lp(vr);
            }
            if self.dry < 1.0 {
                let dl = vl * self.dry;
                let dr = vr * self.dry;
                peak = peak.max(dl.abs()).max(dr.abs());
                ol[k] += dl;
                or[k] += dr;
                sl[k] += vl * self.send;
                sr_[k] += vr * self.send;
                if i.echo > 0.0 {
                    el[k] += dl * i.echo;
                    er[k] += dr * i.echo;
                }
                if i.chorus > 0.0 {
                    cl[k] += dl * i.chorus;
                    cr[k] += dr * i.chorus;
                }
            } else {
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
            }
            self.t += 1;
        }
        peak
    }
}

impl Osc {
    /// The oscillator placed its own voices across the stereo field (the track's pan and all).
    fn stereo(&self) -> bool {
        matches!(
            self,
            Osc::Table { .. } | Osc::Dx(_) | Osc::Va { .. } | Osc::Ens(_)
        )
    }
}

#[inline]
fn wrap(p: &mut f32) {
    if *p >= 1.0 {
        *p -= p.floor();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::{RATE, fft};
    use crate::model::{Env, Instrument, VoiceKind};

    #[test]
    fn a_body_keeps_the_stereo_field() {
        let sr = RATE as f32;
        let inst = Instrument {
            name: "body_test".into(),
            voice: VoiceKind::Table,
            partials: 20,
            unison: 2,
            detune: 5.0,
            spread: 0.0,
            body: vec![[460.0, 5.0, 1.0], [1200.0, 3.0, 0.7], [2600.0, 3.0, 0.8]],
            body_mix: 0.8,
            env: Env {
                a: 5.0,
                d: 200.0,
                s: 1.0,
                r: 200.0,
            },
            ..Instrument::default()
        };
        let prep = Prepared::new(inst);
        let mut v = Voice::new(&prep, 0, 0, 261.63, 1.0, -1.0, 0, None, sr, 5, 0.0);
        let n = 8192usize;
        let mut bufs = vec![vec![0.0f32; n]; 8];
        {
            let [a, b, c, d, e, f, g, h] = &mut bufs[..] else {
                unreachable!()
            };
            v.render(&prep, sr, [a, b, c, d, e, f, g, h]);
        }
        let el: f64 = bufs[0].iter().map(|&x| f64::from(x).powi(2)).sum();
        let er: f64 = bufs[1].iter().map(|&x| f64::from(x).powi(2)).sum();
        let sep_db = 10.0 * (el / er.max(1e-30)).log10();
        assert!(
            sep_db > 10.0,
            "expected >10 dB left separation, got {sep_db:.2} dB"
        );
    }

    #[test]
    fn depth_dulls_and_recedes() {
        let sr = RATE as f32;
        let inst = Instrument {
            name: "depth_test".into(),
            voice: VoiceKind::Table,
            partials: 32,
            rolloff: 0.8,
            send: 0.5,
            env: Env {
                a: 5.0,
                d: 200.0,
                s: 1.0,
                r: 200.0,
            },
            ..Instrument::default()
        };
        let prep = Prepared::new(inst);
        let run = |depth: f32| {
            let mut v = Voice::new(&prep, 0, 0, 440.0, 1.0, 0.0, 0, None, sr, 7, 0.0);
            if depth > 0.0 {
                v = v.with_depth(depth, sr);
            }
            let n = 16_384usize;
            let mut bufs = vec![vec![0.0f32; n]; 8];
            {
                let [a, b, c, d, e, f, g, h] = &mut bufs[..] else {
                    unreachable!()
                };
                v.render(&prep, sr, [a, b, c, d, e, f, g, h]);
            }
            (bufs[0].clone(), bufs[2].clone())
        };
        let (dry0, send0) = run(0.0);
        let (dry1, send1) = run(1.0);
        let rms = |x: &[f32]| -> f64 {
            (x.iter().map(|&v| f64::from(v).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
        };
        let dry_drop_db = 20.0 * (rms(&dry0) / rms(&dry1).max(1e-12)).log10();
        assert!(
            (7.0..=11.0).contains(&dry_drop_db),
            "expected dry drop 7..11 dB, got {dry_drop_db:.2} dB"
        );
        // Send should drop much less than dry (only air rolloff, not dry attenuation).
        let send_drop_db = 20.0 * (rms(&send0) / rms(&send1).max(1e-12)).log10();
        assert!(
            send_drop_db < dry_drop_db - 4.0,
            "send fell too much: dry={dry_drop_db:.2} dB, send={send_drop_db:.2} dB"
        );

        // Energy over 8 kHz drops even further than overall dry RMS.
        let hi_ratio = |x: &[f32]| -> f64 {
            let n = 8192usize;
            let mut re: Vec<f64> = x[x.len() - n..].iter().map(|&v| f64::from(v)).collect();
            let mut im = vec![0.0f64; n];
            fft(&mut re, &mut im);
            let cut = 8000 * n / RATE as usize;
            let hi: f64 = (cut..n / 2).map(|k| re[k] * re[k] + im[k] * im[k]).sum();
            let all: f64 = (1..n / 2).map(|k| re[k] * re[k] + im[k] * im[k]).sum();
            hi / all.max(1e-30)
        };
        assert!(
            hi_ratio(&dry1) < hi_ratio(&dry0) * 0.5,
            "expected >8 kHz fraction to drop at depth 1: d0={}, d1={}",
            hi_ratio(&dry0),
            hi_ratio(&dry1)
        );
    }

    #[test]
    fn a_timpani_falls_into_its_pitch() {
        let sr = RATE as f32;
        let inst = Instrument {
            name: "timp_test".into(),
            voice: VoiceKind::Bell,
            modes: vec![[1.0, 1.0, 2.4]],
            drop: 1.2,
            drop_ms: 90.0,
            strike: 0.0,
            env: Env {
                a: 1.5,
                d: 2400.0,
                s: 0.0,
                r: 500.0,
            },
            ..Instrument::default()
        };
        let prep = Prepared::new(inst);
        let mut v = Voice::new(&prep, 0, 0, 110.0, 1.0, 0.0, 0, Some(RATE), sr, 3, 0.0);
        let n = (0.4 * sr) as usize;
        let mut bufs = vec![vec![0.0f32; n]; 8];
        {
            let [a, b, c, d, e, f, g, h] = &mut bufs[..] else {
                unreachable!()
            };
            v.render(&prep, sr, [a, b, c, d, e, f, g, h]);
        }
        let zc_hz = |slice: &[f32]| -> f32 {
            let xs: Vec<f32> = slice
                .windows(2)
                .enumerate()
                .filter_map(|(i, w)| {
                    if w[0] <= 0.0 && w[1] > 0.0 {
                        let frac = -w[0] / (w[1] - w[0]).max(1e-12);
                        Some(i as f32 + frac)
                    } else {
                        None
                    }
                })
                .collect();
            assert!(xs.len() >= 2, "not enough cycles in window");
            (xs.len() - 1) as f32 * sr / (xs[xs.len() - 1] - xs[0])
        };
        let n30 = (0.03 * sr) as usize;
        let early_hz = zc_hz(&bufs[0][..n30]);
        let late_hz = zc_hz(&bufs[0][(0.18 * sr) as usize..(0.35 * sr) as usize]);
        assert!(
            early_hz > late_hz + 1.5,
            "expected timpani attack sharper than settled pitch: early={early_hz:.1} Hz, late={late_hz:.1} Hz"
        );
    }
}
