//! Multi-operator FM in the manner of the early-80s Yamahas: up to six sine operators, each
//! with its own envelope, each feeding one lower-numbered operator or the output. An electric
//! piano is a quiet high tine into a carrier beside a soft body pair; a brass stab is a
//! modulator whose envelope opens late; a bell is two carriers a clanging ratio apart.
//!
//! Nothing here is band-limited by oversampling. Instead a modulator's index is held to what
//! Carson's rule says fits under the Nyquist for the note it plays (`Op::key` thins it further
//! up the keyboard, as a DX7's level scaling does), and an operator over the Nyquist is silent.

use serde::Deserialize;

use crate::dsp::{Adsr, pan_gains, sin_cycles};

/// The most operators a voice has.
pub const MAX_OPS: usize = 6;

/// One operator.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Op {
    /// Its frequency over the note's.
    pub ratio: f32,
    /// Over 0: a fixed frequency in Hz, whatever the note (`ratio` is ignored).
    pub fixed: f32,
    /// Cents off its ratio: two carriers a few cents apart beat slowly.
    pub detune: f32,
    /// A carrier's level (0 to 1), or a modulator's index in radians.
    pub level: f32,
    /// Attack ms, decay ms, sustain level (0 to 1), release ms.
    pub env: [f32; 4],
    /// The operator it modulates (a lower number, counted from 0), or -1: the output.
    pub to: i32,
    /// How much of itself it feeds back: 0 a sine, toward 1.5 a saw, past that noise.
    pub fb: f32,
    /// 0: its level ignores how hard the note is played; 1: it follows it wholly.
    pub vel: f32,
    /// Its level halves this many times per octave above middle C (and grows below).
    pub key: f32,
    /// Its envelope's times halve this many times per octave above middle C.
    pub rate_key: f32,
    /// A carrier's place in the stereo field, -1 to 1, beside the track's own.
    pub pan: f32,
}

impl Default for Op {
    fn default() -> Op {
        Op {
            ratio: 1.0,
            fixed: 0.0,
            detune: 0.0,
            level: 1.0,
            env: [2.0, 600.0, 1.0, 300.0],
            to: -1,
            fb: 0.0,
            vel: 0.0,
            key: 0.0,
            rate_key: 0.0,
            pan: 0.0,
        }
    }
}

/// What is wrong with an instrument's operators, if anything.
pub fn check(ops: &[Op]) -> Result<(), String> {
    if ops.is_empty() || ops.len() > MAX_OPS {
        return Err(format!("a dx voice has 1 to {MAX_OPS} ops"));
    }
    for (k, op) in ops.iter().enumerate() {
        if op.to >= k as i32 || op.to < -1 {
            return Err(format!(
                "op {k}: `to` is -1 (the output) or a lower op, not {}",
                op.to
            ));
        }
        if !(0.0..=1.0).contains(&op.env[2]) || op.env[0] < 0.0 || op.env[3] < 0.0 {
            return Err(format!("op {k}: env is [a ms, d ms, s 0 to 1, r ms]"));
        }
        if !(0.0..=3.0).contains(&op.fb) || op.level < 0.0 || (op.ratio <= 0.0 && op.fixed <= 0.0) {
            return Err(format!("op {k}: fb 0 to 3, level and ratio over 0"));
        }
    }
    if ops.iter().all(|o| o.to >= 0) {
        return Err("no op reaches the output".to_string());
    }
    Ok(())
}

/// One note of a `dx` instrument.
#[derive(Clone, Debug)]
pub struct DxVoice {
    pub(crate) n: usize,
    pub(crate) phase: [f32; MAX_OPS],
    /// Cycles a sample.
    pub(crate) step: [f32; MAX_OPS],
    pub(crate) fixed: [bool; MAX_OPS],
    pub(crate) level: [f32; MAX_OPS],
    pub(crate) env: [Adsr; MAX_OPS],
    pub(crate) to: [i8; MAX_OPS],
    pub(crate) fb: [f32; MAX_OPS],
    /// Each operator's last two outputs: the feedback reads their mean, which keeps it from
    /// ringing at the Nyquist.
    pub(crate) last: [[f32; 2]; MAX_OPS],
    pub(crate) pans: [(f32, f32); MAX_OPS],
}

impl DxVoice {
    /// A note at `hz`, played `vel` hard (0 to 1.3), on a track panned `pan`.
    pub fn new(ops: &[Op], hz: f32, vel: f32, pan: f32, sr: f32) -> DxVoice {
        let n = ops.len().min(MAX_OPS);
        let oct = (hz / 261.63).max(1e-3).log2();
        let mut v = DxVoice {
            n,
            phase: [0.0; MAX_OPS],
            step: [0.0; MAX_OPS],
            fixed: [false; MAX_OPS],
            level: [0.0; MAX_OPS],
            env: [Adsr::new(1.0, 1.0, 0.0, 1.0, sr); MAX_OPS],
            to: [-1; MAX_OPS],
            fb: [0.0; MAX_OPS],
            last: [[0.0; 2]; MAX_OPS],
            pans: [(1.0, 1.0); MAX_OPS],
        };
        let mut freq = [0.0f32; MAX_OPS];
        for (k, op) in ops.iter().enumerate().take(n) {
            freq[k] = if op.fixed > 0.0 {
                op.fixed
            } else {
                hz * op.ratio * 2f32.powf(op.detune / 1200.0)
            };
        }
        let top = 0.47 * sr;
        for (k, op) in ops.iter().enumerate().take(n) {
            v.fixed[k] = op.fixed > 0.0;
            v.step[k] = freq[k] / sr;
            v.to[k] = op.to.clamp(-1, k as i32 - 1) as i8;
            let hard = 1.0 - op.vel + op.vel * vel.clamp(0.0, 1.3);
            let mut level = op.level * hard * 2f32.powf(-op.key * oct);
            if freq[k] >= top {
                level = 0.0;
            } else if v.to[k] >= 0 {
                // Carson's rule: sidebands worth hearing reach (index + 1) modulator steps
                // out from the carrier. Keep that under the Nyquist.
                let carrier = freq[v.to[k] as usize];
                level = level.min(((top - carrier) / freq[k].max(1.0) - 1.0).max(0.0));
            }
            v.level[k] = level;
            // Feedback makes a saw's worth of harmonics: thin it as the operator climbs.
            let room = (top / freq[k].max(1.0) / 12.0).min(1.0);
            v.fb[k] = op.fb * room;
            let rate = 2f32.powf(-op.rate_key * oct);
            v.env[k] = Adsr::new(
                op.env[0] * rate,
                op.env[1] * rate,
                op.env[2],
                op.env[3] * rate,
                sr,
            );
            let (l, r) = pan_gains((pan + op.pan).clamp(-1.0, 1.0));
            v.pans[k] = (l, r);
        }
        v
    }

    /// Lets every operator go.
    pub fn release(&mut self) {
        for e in &mut self.env[..self.n] {
            e.release();
        }
    }

    /// Every carrier has died away: there is nothing more to hear.
    pub fn silent(&self) -> bool {
        (0..self.n).all(|k| self.to[k] >= 0 || self.env[k].done())
    }

    /// One sample, left and right. `bend` is the pitch over the note's own (vibrato, a glide).
    #[inline]
    pub fn tick(&mut self, bend: f32) -> (f32, f32) {
        const INV_TAU: f32 = 1.0 / std::f32::consts::TAU;
        let mut pm = [0.0f32; MAX_OPS];
        let (mut l, mut r) = (0.0, 0.0);
        for k in (0..self.n).rev() {
            let e = self.env[k].tick();
            self.phase[k] += self.step[k] * if self.fixed[k] { 1.0 } else { bend };
            if self.phase[k] >= 1.0 {
                self.phase[k] -= self.phase[k].floor();
            }
            let fb = self.fb[k] * 0.5 * (self.last[k][0] + self.last[k][1]);
            let s = sin_cycles(self.phase[k] + (pm[k] + fb) * INV_TAU) * e;
            self.last[k][1] = self.last[k][0];
            self.last[k][0] = s;
            let out = s * self.level[k];
            if self.to[k] >= 0 {
                pm[self.to[k] as usize] += out;
            } else {
                l += out * self.pans[k].0;
                r += out * self.pans[k].1;
            }
        }
        (l, r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stack() -> Vec<Op> {
        vec![
            Op {
                level: 0.8,
                env: [2.0, 900.0, 0.0, 200.0],
                ..Op::default()
            },
            Op {
                ratio: 14.0,
                level: 2.5,
                env: [1.0, 120.0, 0.0, 100.0],
                to: 0,
                vel: 1.0,
                ..Op::default()
            },
            Op {
                ratio: 1.0,
                detune: 7.0,
                level: 0.7,
                env: [2.0, 1400.0, 0.0, 300.0],
                pan: 0.5,
                ..Op::default()
            },
            Op {
                ratio: 1.0,
                level: 1.4,
                env: [2.0, 500.0, 0.2, 300.0],
                to: 2,
                fb: 1.2,
                ..Op::default()
            },
        ]
    }

    #[test]
    fn a_stack_is_bounded_at_every_pitch_and_dies_away() {
        let sr = 48_000.0;
        let ops = stack();
        assert!(check(&ops).is_ok());
        for midi in [24.0, 48.0, 72.0, 96.0, 120.0] {
            let hz = crate::dsp::midi_hz(midi);
            let mut v = DxVoice::new(&ops, hz, 1.3, 0.0, sr);
            let mut peak = 0.0f32;
            for i in 0..(sr as usize * 4) {
                if i == sr as usize {
                    v.release();
                }
                let (l, r) = v.tick(1.0 + 0.01 * (i as f32 * 0.001).sin());
                assert!(l.is_finite() && r.is_finite(), "midi {midi} sample {i}");
                peak = peak.max(l.abs()).max(r.abs());
            }
            // Two carriers of 0.8 and 0.7: never more than their sum.
            assert!(peak <= 1.5 + 1e-3, "midi {midi}: {peak}");
            assert!(v.silent(), "midi {midi} still sounds");
        }
    }

    #[test]
    fn the_index_is_held_under_the_nyquist() {
        let sr = 48_000.0;
        let ops = stack();
        // At C8 the tine (14 times 4186 Hz) is past the Nyquist: it is silent.
        let v = DxVoice::new(&ops, 4186.0, 1.0, 0.0, sr);
        assert_eq!(v.level[1], 0.0);
        // At C6 an index of 2.5 would reach past it: it is cut back.
        let v = DxVoice::new(&ops, 1046.5, 1.0, 0.0, sr);
        assert!(v.level[1] < 1.0, "{}", v.level[1]);
        // At C3 it is left alone.
        let v = DxVoice::new(&ops, 130.8, 1.0, 0.0, sr);
        assert!((v.level[1] - 2.5).abs() < 1e-3);
    }

    #[test]
    fn a_modulator_must_sit_above_what_it_feeds() {
        let mut ops = stack();
        ops[0].to = 1;
        assert!(check(&ops).is_err());
        assert!(check(&[]).is_err());
    }
}
