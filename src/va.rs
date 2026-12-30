//! A virtual analog oscillator: a saw, a pulse with a moving width, a triangle, and a saw
//! hard-synced to a master (the slave starts its cycle over each time the master does, so
//! sweeping the slave's pitch sweeps a formant: the early-80s lead). Up to seven in unison
//! make a supersaw. A square an octave under and a little noise can sit beneath.
//!
//! Every edge is rounded with a polyBLEP (a two-sample polynomial band-limited step, scaled to
//! the size of the jump, which a sync reset needs since its jump is whatever the slave had
//! reached), and the whole oscillator runs at twice the sample rate and comes down through a
//! half-band filter, so what the polyBLEP leaves over the Nyquist does not fold back to be
//! heard.

use serde::Deserialize;

use crate::dsp::{Rng, pan_gains};

/// The most unison voices a note has.
pub const UNISON: usize = 7;

/// The oscillator's shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Wave {
    #[default]
    Saw,
    /// The instrument's `pw` is its width (0 reads as 0.5, a square) and `pwm` its sweep.
    Pulse,
    Tri,
    /// A saw restarted by a master at the note's pitch.
    Sync,
}

/// A `va` instrument's oscillator.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Va {
    pub wave: Wave,
    /// Sync: semitones the slave sits above the master at rest.
    pub sync: f32,
    /// Semitones more at the attack, falling away over `sync_ms`: the sweep.
    pub sync_env: f32,
    pub sync_ms: f32,
    /// A slow sweep of the slave: rate Hz, depth semitones.
    pub sync_lfo: [f32; 2],
    /// Semitones more for a note played hard.
    pub sync_vel: f32,
    /// A second oscillator of the same shape: semitones off, cents off, level.
    pub osc2: [f32; 3],
    /// A square an octave under, 0 to 1.
    pub sub: f32,
    /// White noise under the tone, 0 to 1.
    pub noise: f32,
}

impl Default for Va {
    fn default() -> Va {
        Va {
            wave: Wave::Saw,
            sync: 7.0,
            sync_env: 0.0,
            sync_ms: 400.0,
            sync_lfo: [0.0, 0.0],
            sync_vel: 0.0,
            osc2: [0.0, 0.0, 0.0],
            sub: 0.0,
            noise: 0.0,
        }
    }
}

/// The polyBLEP residual of a falling unit saw at phase `t` stepping `dt`: what to take from
/// `2t - 1` so its edge is band-limited. A rising edge adds it instead.
#[inline]
pub fn blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

#[inline]
fn saw(p: f32, d: f32) -> f32 {
    2.0 * p - 1.0 - blep(p, d)
}

#[inline]
fn pulse(p: f32, d: f32, w: f32) -> f32 {
    let q = p + 1.0 - w;
    let q = q - q.floor();
    (if p < w { 1.0 } else { -1.0 }) + blep(p, d) - blep(q, d) - (2.0 * w - 1.0)
}

#[inline]
fn tri(p: f32) -> f32 {
    4.0 * (p - 0.5).abs() - 1.0
}

/// One step of a hard-synced saw. `pm` and `ps` are the master's and the slave's phases, `dm`
/// and `ds` their steps. Both the slave's own wraps and the master's resets are rounded, each
/// over the sample before and the sample after, by how big the jump is.
#[inline]
pub fn sync_saw(pm: &mut f32, ps: &mut f32, dm: f32, ds: f32) -> f32 {
    let before = *ps;
    let mut c = 0.0;
    *pm += dm;
    if *pm >= 1.0 {
        // The master wrapped `since` of a sample ago, and the slave starts over from there.
        *pm -= 1.0;
        let since = (*pm / dm).min(1.0);
        let at = before + ds * (1.0 - since);
        let fell = at - at.floor();
        *ps = ds * since;
        c += fell * (1.0 - since) * (1.0 - since);
        if at >= 1.0 {
            // It had also wrapped of its own accord, just before.
            let own = since + (at - 1.0) / ds;
            if own < 1.0 {
                c += (1.0 - own) * (1.0 - own);
            }
        }
    } else {
        *ps += ds;
        if *ps >= 1.0 {
            *ps -= 1.0;
            let since = *ps / ds;
            c += (1.0 - since) * (1.0 - since);
        }
        // What the next step brings: the sample before an edge leans toward it.
        let until_reset = (1.0 - *pm) / dm;
        let until_wrap = (1.0 - *ps) / ds;
        if until_reset <= 1.0 {
            let at = *ps + ds * until_reset;
            if at >= 1.0 {
                c -= (1.0 - until_wrap) * (1.0 - until_wrap);
            }
            let fell = at - at.floor();
            c -= fell * (1.0 - until_reset) * (1.0 - until_reset);
        } else if until_wrap <= 1.0 {
            c -= (1.0 - until_wrap) * (1.0 - until_wrap);
        }
    }
    2.0 * *ps - 1.0 + c
}

/// Halves the sample rate: a 23-tap windowed-sinc half-band low-pass (every other tap is
/// zero), then every second sample.
#[derive(Clone, Copy, Debug)]
pub struct Halfband {
    pub(crate) buf: [f32; 32],
    pub(crate) idx: usize,
    pub(crate) taps: [f32; 6],
    pub(crate) centre: f32,
}

impl Halfband {
    pub fn new() -> Halfband {
        let mut taps = [0.0f32; 6];
        let mut sum = 0.5;
        for (j, t) in taps.iter_mut().enumerate() {
            let k = (2 * j + 1) as f32;
            let x = std::f32::consts::PI * k;
            let sinc = (x * 0.5).sin() / x;
            // A Blackman window, zero at the twelfth tap out.
            let w = 0.42 + 0.5 * (x / 12.0).cos() + 0.08 * (x / 6.0).cos();
            *t = sinc * w;
            sum += 2.0 * *t;
        }
        for t in &mut taps {
            *t /= sum;
        }
        Halfband {
            buf: [0.0; 32],
            idx: 0,
            taps,
            centre: 0.5 / sum,
        }
    }

    /// Two samples in at the high rate, one out at the low.
    #[inline]
    pub fn run(&mut self, a: f32, b: f32) -> f32 {
        self.buf[self.idx & 31] = a;
        self.buf[(self.idx + 1) & 31] = b;
        self.idx = (self.idx + 2) & 31;
        // The newest sample is at idx - 1; the centre tap sits 11 behind it.
        let c = self.idx + 32 - 12;
        let mut y = self.centre * self.buf[c & 31];
        for (j, t) in self.taps.iter().enumerate() {
            let k = 2 * j + 1;
            y += t * (self.buf[(c + k) & 31] + self.buf[(c + 32 - k) & 31]);
        }
        y
    }
}

impl Default for Halfband {
    fn default() -> Halfband {
        Halfband::new()
    }
}

/// One note of a `va` instrument.
#[derive(Clone, Debug)]
pub struct VaVoice {
    pub(crate) wave: Wave,
    pub(crate) n: usize,
    /// Each unison voice's phase, and its second phase (the sync slave, or the second
    /// oscillator).
    pub(crate) ph: [f32; UNISON],
    pub(crate) ph2: [f32; UNISON],
    pub(crate) ratios: [f32; UNISON],
    pub(crate) pans: [(f32, f32); UNISON],
    /// The second oscillator's pitch over the first's, and its level.
    pub(crate) osc2: (f32, f32),
    pub(crate) sub: f32,
    pub(crate) sub_ph: f32,
    pub(crate) noise: f32,
    pub(crate) rng: Rng,
    pub(crate) down: [Halfband; 2],
    /// A 20 Hz high-pass a side: a synced saw's mean moves as it sweeps.
    pub(crate) dc: [(f32, f32); 2],
    pub(crate) dc_r: f32,
    pub(crate) stereo: bool,
    pub(crate) norm: f32,
}

impl VaVoice {
    /// `unison` voices `detune` cents wide, spread `spread` across the field around `pan`.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        va: &Va,
        unison: u8,
        detune: f32,
        spread: f32,
        pan: f32,
        sr: f32,
        rng: &mut Rng,
    ) -> VaVoice {
        let n = usize::from(unison.clamp(1, UNISON as u8));
        let mut ph = [0.0; UNISON];
        let mut ph2 = [0.0; UNISON];
        let mut ratios = [1.0; UNISON];
        let mut pans = [pan_gains(pan); UNISON];
        for k in 0..n {
            // One voice starts where its edge is, as a struck note does; more start anywhere,
            // so a chord of supersaws never lines its edges up.
            if n > 1 {
                ph[k] = rng.f();
                ph2[k] = rng.f();
            }
            let across = if n == 1 {
                0.0
            } else {
                k as f32 / (n - 1) as f32 * 2.0 - 1.0
            };
            // A supersaw's voices crowd the middle: the outer ones are detuned furthest.
            let det = across * (0.55 + 0.45 * across.abs());
            ratios[k] = 2f32.powf(det * detune / 1200.0);
            let side = if k % 2 == 0 { across } else { -across };
            pans[k] = pan_gains((pan + side * spread).clamp(-1.0, 1.0));
        }
        let second = va.osc2[2] > 0.0 && va.wave != Wave::Sync;
        let osc2 = if second {
            (
                2f32.powf(va.osc2[0] / 12.0 + va.osc2[1] / 1200.0),
                va.osc2[2],
            )
        } else {
            (1.0, 0.0)
        };
        VaVoice {
            wave: va.wave,
            n,
            ph,
            ph2,
            ratios,
            pans,
            osc2,
            sub: va.sub,
            sub_ph: 0.0,
            noise: va.noise,
            rng: Rng::new(rng.next_u32()),
            down: [Halfband::new(); 2],
            dc: [(0.0, 0.0); 2],
            dc_r: 1.0 - std::f32::consts::TAU * 20.0 / sr,
            stereo: n > 1 && spread > 0.0,
            norm: 1.0 / ((n as f32).sqrt() * (1.0 + osc2.1 + va.sub * 0.7)),
        }
    }

    /// One sample, left and right. `dt` is the note's cycles a sample, `width` the pulse's
    /// width, `slave` the synced saw's pitch over the master's.
    #[inline]
    pub fn tick(&mut self, dt: f32, width: f32, slave: f32) -> (f32, f32) {
        // Twice the rate: half the step.
        let d = (dt * 0.5).min(0.24);
        let mut hi = [(0.0f32, 0.0f32); 2];
        for h in &mut hi {
            let (mut l, mut r) = (0.0, 0.0);
            for u in 0..self.n {
                let du = d * self.ratios[u];
                let s = match self.wave {
                    Wave::Sync => {
                        let ds = (du * slave).min(0.45);
                        sync_saw(&mut self.ph[u], &mut self.ph2[u], du, ds)
                    }
                    wave => {
                        self.ph[u] += du;
                        if self.ph[u] >= 1.0 {
                            self.ph[u] -= 1.0;
                        }
                        let p = self.ph[u];
                        let mut s = match wave {
                            Wave::Saw => saw(p, du),
                            Wave::Pulse => pulse(p, du, width),
                            _ => tri(p),
                        };
                        if self.osc2.1 > 0.0 {
                            let d2 = (du * self.osc2.0).min(0.45);
                            self.ph2[u] += d2;
                            if self.ph2[u] >= 1.0 {
                                self.ph2[u] -= 1.0;
                            }
                            let p2 = self.ph2[u];
                            s += self.osc2.1
                                * match wave {
                                    Wave::Saw => saw(p2, d2),
                                    Wave::Pulse => pulse(p2, d2, width),
                                    _ => tri(p2),
                                };
                        }
                        s
                    }
                };
                l += s * self.pans[u].0;
                r += s * self.pans[u].1;
            }
            if self.sub > 0.0 {
                self.sub_ph += d * 0.5;
                if self.sub_ph >= 1.0 {
                    self.sub_ph -= 1.0;
                }
                // The sub sits where the first voice does, and is as loud as one voice.
                let s = pulse(self.sub_ph, d * 0.5, 0.5) * self.sub * 0.7 * (self.n as f32).sqrt();
                l += s * self.pans[self.n / 2].0;
                r += s * self.pans[self.n / 2].1;
            }
            *h = (l, r);
        }
        let (mut l, mut r) = if self.stereo {
            (
                self.down[0].run(hi[0].0, hi[1].0),
                self.down[1].run(hi[0].1, hi[1].1),
            )
        } else {
            // One voice in the middle of its pan: the two sides differ only by a gain.
            let (gl, gr) = self.pans[0];
            let m = self.down[0].run(hi[0].0, hi[1].0);
            (
                m,
                if gl > 1e-6 {
                    m * gr / gl
                } else {
                    self.down[1].run(hi[0].1, hi[1].1)
                },
            )
        };
        if self.noise > 0.0 {
            let x = self.rng.bi() * self.noise;
            l += x * self.pans[0].0 * 1.4;
            r += x * self.pans[0].1 * 1.4;
        }
        for (x, st) in [&mut l, &mut r].into_iter().zip(&mut self.dc) {
            let y = *x - st.0 + self.dc_r * st.1;
            st.0 = *x;
            st.1 = y;
            *x = y;
        }
        (l * self.norm, r * self.norm)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice(wave: Wave, unison: u8) -> VaVoice {
        let va = Va {
            wave,
            sub: 0.3,
            ..Va::default()
        };
        VaVoice::new(&va, unison, 18.0, 0.8, 0.0, 48_000.0, &mut Rng::new(7))
    }

    #[test]
    fn every_shape_is_bounded_from_the_bass_to_the_top() {
        for wave in [Wave::Saw, Wave::Pulse, Wave::Tri, Wave::Sync] {
            for unison in [1, 7] {
                for midi in [24.0, 60.0, 96.0, 115.0] {
                    let dt = crate::dsp::midi_hz(midi) / 48_000.0;
                    let mut v = voice(wave, unison);
                    let mut peak = 0.0f32;
                    for i in 0..48_000 {
                        // The width and the slave both sweep, as they do in a patch.
                        let sweep = (i as f32 * 0.0007).sin();
                        let (l, r) = v.tick(dt, 0.5 + 0.42 * sweep, 2.5 + 2.0 * sweep);
                        assert!(l.is_finite() && r.is_finite(), "{wave:?} {midi} {i}");
                        peak = peak.max(l.abs()).max(r.abs());
                    }
                    assert!(peak < 2.5, "{wave:?} x{unison} at {midi}: {peak}");
                    assert!(peak > 0.05, "{wave:?} x{unison} at {midi} is silent");
                }
            }
        }
    }

    /// The energy of `x` that is not on a harmonic of `hz`, over the energy that is, in dB:
    /// a periodic wave that does not alias has none.
    fn off_harmonic_db(x: &[f32], hz: f32, sr: f32) -> f32 {
        let n = x.len();
        // A plain DFT at a few thousand points is enough here, with a Blackman-Harris window.
        let w: Vec<f32> = (0..n)
            .map(|i| {
                let t = std::f32::consts::TAU * i as f32 / n as f32;
                0.35875 - 0.48829 * t.cos() + 0.14128 * (2.0 * t).cos() - 0.01168 * (3.0 * t).cos()
            })
            .collect();
        let (mut on, mut off) = (0.0f64, 0.0f64);
        for k in 1..n / 2 {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for i in 0..n {
                let a = std::f64::consts::TAU * (k * i % n) as f64 / n as f64;
                let v = f64::from(x[i] * w[i]);
                re += v * a.cos();
                im -= v * a.sin();
            }
            let f = k as f32 * sr / n as f32;
            // Under 16 kHz, where a fold would be heard.
            if !(60.0..16_000.0).contains(&f) {
                continue;
            }
            let h = (f / hz).round().max(1.0);
            let near = (f - h * hz).abs() < 5.0 * sr / n as f32;
            if near {
                on += re * re + im * im;
            } else {
                off += re * re + im * im;
            }
        }
        (10.0 * (off / on.max(1e-30)).log10()) as f32
    }

    #[test]
    fn the_edges_do_not_fold_back() {
        let sr = 48_000.0;
        // A high G sharp, which divides nothing: a fold lands between the harmonics.
        let hz = 1661.2;
        for (wave, slave, limit) in [
            (Wave::Saw, 1.0, -60.0),
            (Wave::Pulse, 1.0, -60.0),
            (Wave::Sync, 2.37, -50.0),
        ] {
            let va = Va {
                wave,
                ..Va::default()
            };
            let mut v = VaVoice::new(&va, 1, 0.0, 0.0, 0.0, sr, &mut Rng::new(3));
            for _ in 0..4096 {
                v.tick(hz / sr, 0.31, slave);
            }
            let x: Vec<f32> = (0..2048).map(|_| v.tick(hz / sr, 0.31, slave).0).collect();
            let db = off_harmonic_db(&x, hz, sr);
            assert!(db < limit, "{wave:?}: folded energy at {db} dB");
        }
    }
}
