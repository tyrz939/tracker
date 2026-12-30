//! An ensemble of independent players reading a band-limited harmonic table: strings, brass,
//! woodwinds and choir. Each player has its own seeded onset, detune, slow pitch drift, vibrato
//! and stereo place, feeding a level-coupled tilt low-pass so louder passages open up and quieter
//! ones soften.

use serde::Deserialize;

use crate::dsp::{Pink, Rng, Svf, fall_coef, pan_gains, read_table, sin_cycles};
use crate::model::Instrument;

/// The most players an ensemble voice can run.
pub const MAX_PLAYERS: usize = 12;

/// An `ens` instrument's ensemble parameters.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Ens {
    /// Independent players (1 to 12).
    pub players: u8,
    /// Seeded onset stagger across players, milliseconds.
    pub stagger_ms: f32,
    /// Slow pitch wander per player, cents.
    pub drift: f32,
    /// How much players differ in vibrato rate/depth/delay and rise time, 0 to 1.
    pub vary: f32,
    /// Harmonic multiple the tilt low-pass sits on at full level (0: off).
    pub tilt: f32,
    /// Octaves the tilt low-pass moves per doubling of level.
    pub bright: f32,
    /// Attack character: [scoop semitones, ms, chiff level, blat octaves].
    pub attack: [f32; 4],
    /// Centre frequency of the breath/chiff band-pass, Hz (0: twice the note).
    pub air_hz: f32,
}

impl Default for Ens {
    fn default() -> Ens {
        Ens {
            players: 1,
            stagger_ms: 0.0,
            drift: 0.0,
            vary: 0.3,
            tilt: 0.0,
            bright: 1.0,
            attack: [0.0, 40.0, 0.0, 0.0],
            air_hz: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct PlayerState {
    phase: f32,
    detune_cents: f32,
    ratio: f32,
    onset: u32,
    rise_step: f32,
    rise_ramp: f32,
    vib_rate_hz: f32,
    vib_depth: f32,
    vib_phase: f32,
    vib_delay: u32,
    drift_rate: [f32; 2],
    drift_phase: [f32; 2],
    pan: (f32, f32),
}

/// One sounding note of an `ens` instrument.
#[derive(Clone, Debug)]
pub struct EnsVoice {
    players: Vec<PlayerState>,
    norm: f32,
    drift: f32,
    tilt_harm: f32,
    bright: f32,
    tilt: Option<[Svf; 2]>,
    scoop: f32,
    chiff: f32,
    blat: f32,
    attack_coef: f32,
    breath_amt: f32,
    air_hz: f32,
    breath_f: Svf,
    pink: Pink,
    rng: Rng,
    pan_gains: (f32, f32),
    t: u32,
    sr: f32,
    inv_sr: f32,
    vib_ramp: f32,
}

impl EnsVoice {
    pub fn new(
        inst: &Instrument,
        hz: f32,
        pan: f32,
        sr: f32,
        rng: &mut Rng,
    ) -> EnsVoice {
        let e = &inst.ens;
        let n = usize::from(e.players.clamp(1, MAX_PLAYERS as u8));
        let vary = e.vary.clamp(0.0, 1.0);
        let stagger_ms = e.stagger_ms.max(0.0);

        // Evenly spaced positions across [-1, 1], shuffled so neighbours don't correlate with index.
        let mut slots: Vec<f32> = (0..n)
            .map(|k| {
                if n == 1 {
                    0.0
                } else {
                    k as f32 / (n - 1) as f32 * 2.0 - 1.0
                }
            })
            .collect();
        for k in (1..n).rev() {
            let j = rng.range(0, k as u32) as usize;
            slots.swap(k, j);
        }

        let mut players = Vec::with_capacity(n);
        let single_direct = n == 1 && stagger_ms <= 0.0;
        for u in slots {
            let phase = rng.f();
            let detune_cents = inst.detune * rng.bi();
            let onset = if stagger_ms > 0.0 {
                (rng.f() * stagger_ms * 0.001 * sr) as u32
            } else {
                0
            };
            let rise_step = if single_direct {
                1.0
            } else {
                let rise_ms = (inst.env.a * (1.0 + vary * rng.bi() * 0.5)).max(5.0);
                1.0 / (rise_ms * 0.001 * sr).max(1.0)
            };
            let vib_rate_hz = (inst.vibrato[0] * (1.0 + 0.25 * vary * rng.bi())).max(0.0);
            let vib_depth = if inst.vibrato[1] > 0.0 {
                (inst.vibrato[1] * (1.0 + 0.6 * vary * rng.bi())).max(0.0)
            } else {
                0.0
            };
            let vib_phase = rng.f();
            let vib_delay = ((inst.vibrato[2] * (1.0 + vary * rng.bi())).max(0.0) * 0.001 * sr)
                as u32;
            let drift_rate = [0.11 + 0.8 * rng.f(), 0.11 + 0.8 * rng.f()];
            let drift_phase = [rng.f(), rng.f()];
            let p = pan_gains((pan + 0.85 * inst.spread * u).clamp(-1.0, 1.0));
            let ratio = 2f32.powf(detune_cents / 1200.0);
            players.push(PlayerState {
                phase,
                detune_cents,
                ratio,
                onset,
                rise_step,
                rise_ramp: if single_direct { 1.0 } else { 0.0 },
                vib_rate_hz,
                vib_depth,
                vib_phase,
                vib_delay,
                drift_rate,
                drift_phase,
                pan: p,
            });
        }

        let tilt = (e.tilt > 0.0).then(|| {
            let c = (hz * e.tilt).clamp(80.0, 0.45 * sr);
            [Svf::new(c, 0.7, sr), Svf::new(c, 0.7, sr)]
        });
        let air_centre = if e.air_hz > 0.0 {
            e.air_hz.clamp(80.0, 0.45 * sr)
        } else {
            (hz * 2.0).clamp(80.0, 0.45 * sr)
        };
        let sub_rng = Rng::new(rng.next_u32());
        EnsVoice {
            players,
            norm: 1.0 / (n as f32).sqrt(),
            drift: e.drift,
            tilt_harm: e.tilt,
            bright: e.bright,
            tilt,
            scoop: e.attack[0],
            chiff: e.attack[2],
            blat: e.attack[3],
            attack_coef: fall_coef(e.attack[1].max(1.0), sr),
            breath_amt: inst.breath,
            air_hz: e.air_hz,
            breath_f: Svf::new(air_centre, 1.5, sr),
            pink: Pink::default(),
            rng: sub_rng,
            pan_gains: pan_gains(pan),
            t: 0,
            sr,
            inv_sr: 1.0 / sr,
            vib_ramp: (0.3 * sr).max(1.0),
        }
    }

    /// One sample, left and right. `hz` is the note's current pitch (including slurs/fx),
    /// `dt = hz / sr`, and `level = env * expr * vel / 0.8`.
    #[inline]
    pub fn tick(&mut self, table: &[f32], hz: f32, dt: f32, level: f32) -> (f32, f32) {
        let update = self.t.is_multiple_of(16);
        let step_16 = 16.0 * self.inv_sr;

        if update {
            let scoop_cents = self.scoop * 100.0;
            let drift = self.drift;
            let t = self.t;
            let vib_ramp = self.vib_ramp;
            for p in &mut self.players {
                let mut cents = p.detune_cents + scoop_cents;
                if drift > 0.0 {
                    p.drift_phase[0] += p.drift_rate[0] * step_16;
                    p.drift_phase[1] += p.drift_rate[1] * step_16;
                    if p.drift_phase[0] >= 1.0 {
                        p.drift_phase[0] -= p.drift_phase[0].floor();
                    }
                    if p.drift_phase[1] >= 1.0 {
                        p.drift_phase[1] -= p.drift_phase[1].floor();
                    }
                    let d = 0.6 * sin_cycles(p.drift_phase[0]) + 0.4 * sin_cycles(p.drift_phase[1]);
                    cents += drift * d;
                }
                if p.vib_depth > 0.0 && t > p.onset + p.vib_delay {
                    let age = (t - p.onset - p.vib_delay) as f32;
                    let ease = (age / vib_ramp).min(1.0);
                    p.vib_phase += p.vib_rate_hz * step_16;
                    if p.vib_phase >= 1.0 {
                        p.vib_phase -= p.vib_phase.floor();
                    }
                    cents += p.vib_depth * 100.0 * ease * sin_cycles(p.vib_phase);
                }
                p.ratio = 2f32.powf(cents / 1200.0);
            }
            if let Some(tilt) = &mut self.tilt {
                let lv = level.clamp(0.02, 4.0);
                let oct = self.bright * lv.log2() + self.blat;
                let cut = (hz * self.tilt_harm * 2f32.powf(oct)).clamp(80.0, 0.45 * self.sr);
                tilt[0].set(cut, 0.7, self.sr);
                tilt[1].set(cut, 0.7, self.sr);
            }
            if self.air_hz <= 0.0 && (self.breath_amt > 0.0 || self.chiff > 1e-4) {
                self.breath_f
                    .set((hz * 2.0).clamp(80.0, 0.45 * self.sr), 1.5, self.sr);
            }
        }

        let (mut l, mut r) = (0.0f32, 0.0f32);
        let t = self.t;
        for p in &mut self.players {
            if t < p.onset {
                continue;
            }
            let g = if p.rise_ramp >= 1.0 {
                1.0
            } else {
                p.rise_ramp = (p.rise_ramp + p.rise_step).min(1.0);
                let x = p.rise_ramp;
                x * x * (3.0 - 2.0 * x)
            };
            p.phase += dt * p.ratio;
            if p.phase >= 1.0 {
                p.phase -= p.phase.floor();
            }
            let s = if table.is_empty() {
                sin_cycles(p.phase)
            } else {
                read_table(table, p.phase)
            } * g;
            l += s * p.pan.0;
            r += s * p.pan.1;
        }
        l *= self.norm;
        r *= self.norm;

        if let Some(tilt) = &mut self.tilt {
            l = tilt[0].tick(l).0;
            r = tilt[1].tick(r).0;
        }

        if self.breath_amt > 0.0 || self.chiff > 1e-4 {
            let white = self.rng.bi();
            let b = self.breath_f.tick(self.pink.run(white)).1
                * (self.breath_amt * 4.0 * level.clamp(0.0, 2.5) + self.chiff * 2.0);
            l += b * self.pan_gains.0;
            r += b * self.pan_gains.1;
        }

        self.scoop *= self.attack_coef;
        self.chiff *= self.attack_coef;
        self.blat *= self.attack_coef;
        self.t += 1;

        (l, r)
    }
}

#[cfg(all(test, feature = "orch"))]
mod tests {
    use super::*;
    use crate::engine::library;
    use crate::measure::{RATE, fft, fold_db};
    use crate::model::VoiceKind;
    use crate::voice::{Curve, Prepared, Voice, VoiceFx};

    fn render_voice(prep: &Prepared, hz: f32, pan: f32, expr: Option<f32>, secs: f32) -> (Vec<f32>, Vec<f32>) {
        let sr = RATE as f32;
        let n = (secs * sr) as usize;
        let mut v = Voice::new(prep, 0, 0, hz, 0.8, pan, 0, None, sr, 17, 0.0);
        if let Some(x) = expr {
            let curve = Curve {
                n: 1,
                at: [0; 8],
                to: [x, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            };
            v = v.with_fx(VoiceFx {
                curve,
                ..VoiceFx::default()
            });
        }
        let mut bufs = vec![vec![0.0f32; n]; 8];
        {
            let [a, b, c, d, e, f, g, h] = &mut bufs[..] else {
                unreachable!()
            };
            v.render(prep, sr, [a, b, c, d, e, f, g, h]);
        }
        (bufs[0].clone(), bufs[1].clone())
    }

    fn centroid_hz(x: &[f32]) -> f64 {
        let n = 8192usize;
        let slice = &x[x.len() - n..];
        let mut re: Vec<f64> = slice
            .iter()
            .enumerate()
            .map(|(i, &v)| {
                let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).cos();
                f64::from(v) * w
            })
            .collect();
        let mut im = vec![0.0f64; n];
        fft(&mut re, &mut im);
        let bin = f64::from(RATE) / n as f64;
        let (mut num, mut den) = (0.0f64, 0.0f64);
        for k in 1..n / 2 {
            let p = re[k] * re[k] + im[k] * im[k];
            num += k as f64 * bin * p;
            den += p;
        }
        num / den.max(1e-30)
    }

    #[test]
    fn an_ensemble_is_bounded_and_wide() {
        let lib = library();
        let inst = lib
            .instruments
            .iter()
            .find(|i| i.name == "orch_violins")
            .unwrap()
            .clone();
        let prep = Prepared::new(inst);
        let (l, r) = render_voice(&prep, 440.0, 0.0, None, 1.0);
        let mut peak = 0.0f32;
        let (mut mid_e, mut side_e) = (0.0f64, 0.0f64);
        for (&a, &b) in l.iter().zip(&r) {
            assert!(a.is_finite() && b.is_finite());
            peak = peak.max(a.abs()).max(b.abs());
            let m = f64::from(a + b);
            let s = f64::from(a - b);
            mid_e += m * m;
            side_e += s * s;
        }
        assert!(peak > 0.05 && peak < 2.0, "peak {peak}");
        assert!(
            side_e > 0.05 * mid_e,
            "expected side > 5% of mid, got {:.4}",
            side_e / mid_e.max(1e-30)
        );
    }

    #[test]
    fn players_do_not_start_together() {
        let i0 = Instrument {
            name: "test_ens".into(),
            voice: VoiceKind::Ens,
            partials: 16,
            detune: 6.0,
            spread: 0.6,
            env: crate::model::Env {
                a: 20.0,
                d: 200.0,
                s: 1.0,
                r: 200.0,
            },
            ens: Ens {
                players: 8,
                stagger_ms: 0.0,
                vary: 0.0,
                ..Ens::default()
            },
            ..Instrument::default()
        };
        let mut i40 = i0.clone();
        i40.ens.stagger_ms = 40.0;

        let half_time = |inst: Instrument| -> usize {
            let prep = Prepared::new(inst);
            let (l, r) = render_voice(&prep, 261.63, 0.0, None, 0.3);
            let win = 256usize;
            let env: Vec<f32> = (0..l.len() - win)
                .step_by(64)
                .map(|k| {
                    let s: f32 = (k..k + win)
                        .map(|j| l[j] * l[j] + r[j] * r[j])
                        .sum();
                    (s / win as f32).sqrt()
                })
                .collect();
            let steady = env[env.len() * 3 / 4..].iter().copied().fold(0.0f32, f32::max);
            env.iter()
                .position(|&x| x >= 0.5 * steady)
                .unwrap_or(env.len())
                * 64
        };
        let t0 = half_time(i0);
        let t40 = half_time(i40);
        assert!(t40 > t0 + 200, "expected staggered onset later: t0={t0}, t40={t40}");
    }

    #[test]
    fn louder_is_brighter() {
        let lib = library();
        let inst = lib
            .instruments
            .iter()
            .find(|i| i.name == "orch_horns")
            .unwrap()
            .clone();
        let prep = Prepared::new(inst);
        let (l_lo, _) = render_voice(&prep, 220.0, 0.0, Some(0.38), 0.6);
        let (l_hi, _) = render_voice(&prep, 220.0, 0.0, Some(2.0), 0.6);
        let c_lo = centroid_hz(&l_lo);
        let c_hi = centroid_hz(&l_hi);
        assert!(
            c_hi >= 1.5 * c_lo,
            "expected ff centroid >= 1.5x pp centroid: pp={c_lo:.1} Hz, ff={c_hi:.1} Hz"
        );
    }

    #[test]
    fn an_ensemble_does_not_fold_back() {
        let lib = library();
        let inst = lib
            .instruments
            .iter()
            .find(|i| i.name == "orch_violins")
            .unwrap();
        for midi in [72.0, 84.0, 96.0] {
            let db = fold_db(inst, midi);
            assert!(db < -60.0, "midi {midi}: fold_db = {db:.1} dB");
        }
    }
}
