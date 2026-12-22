//! Sample cursors share immutable stereo PCM. Positions are in source frames.
use crate::{
    dsp::Rng,
    pack::Zone,
    voice::{Curve, Prepared},
};
use std::{f32::consts::FRAC_PI_2, sync::Arc};
#[derive(Clone, Copy, Debug, Default)]
pub struct Attack {
    pub art: Option<&'static str>,
    pub rr: u32,
    pub leg: bool,
    pub compensate: bool,
    pub parts: usize,
}
#[derive(Clone, Debug)]
struct Cursor {
    zone: usize,
    pos: f64,
    rate: f64,
    gain: [f32; 2],
    layer: f32,
    max: f32,
    weight: f32,
    picked: f32,
    phase: f32,
}
fn hermite(p: &[[f32; 2]], pos: f64, points: Option<[usize; 2]>) -> [f32; 2] {
    let i = pos as usize;
    let t = (pos - i as f64) as f32;
    let at = |j: usize| {
        let k = match points {
            Some([a, b]) if j >= b => a + (j - b) % (b - a),
            _ => j,
        };
        p[k.min(p.len() - 1)]
    };
    let (a, b, c, d) = (at(i.saturating_sub(1)), at(i), at(i + 1), at(i + 2));
    std::array::from_fn(|q| {
        let (a, b, c, d) = (a[q], b[q], c[q], d[q]);
        b + 0.5 * t * (c - a + t * (2. * a - 5. * b + 4. * c - d + t * (3. * (b - c) + d - a)))
    })
}
#[derive(Clone, Debug)]
pub struct Sample {
    zones: Arc<[Zone]>,
    cursors: Vec<Cursor>,
    pub ring: bool,
    pub done: bool,
    pub level: f32,
    sr: f32,
    gate: u32,
    release: u32,
    leg: bool,
    connected: bool,
    wind: bool,
    drive: f32,
    tilt: f32,
    lp: [f32; 2],

    expr: f32,
    accent: f32,
}
impl Sample {
    pub fn new(
        prep: &Prepared,
        midi: i32,
        pan: f32,
        gate: Option<u32>,
        delay: &mut u32,
        sr: f32,
        a: Attack,
    ) -> Option<Self> {
        let spec = prep.inst.sample.as_ref()?;
        let zones = prep.zones.clone()?;
        let art = a.art.unwrap_or(&spec.default_art);
        let key = match art {
            "leg" | "marc" | "sfz" => "sus",
            _ => art,
        };
        let primary = zones
            .iter()
            .find(|z| !z.release && z.art == key && (z.lo..=z.hi).contains(&midi))?;
        let mut roots = vec![primary.root];
        for z in zones
            .iter()
            .filter(|z| !z.release && z.art == key && (z.root - midi).abs() <= 2)
        {
            if !roots.contains(&z.root) {
                roots.push(z.root)
            }
        }
        let players = (spec.players as usize / a.parts.max(1)).max(1);
        let mut rng = Rng::new(a.rr.wrapping_mul(7919) ^ midi as u32);
        let mut cursors = Vec::new();
        let mut lead = 0.;
        let real = zones
            .iter()
            .filter(|z| !z.release && z.art == key && z.root == primary.root && z.layer == 0)
            .count()
            .max(1);
        for player in 0..players {
            let turn = a.rr as usize + player;
            let root = if players > 1 {
                roots[turn % roots.len()]
            } else if real < 3 && turn % (real + roots.len() - 1) >= real {
                roots[turn % (real + roots.len() - 1) - real + 1]
            } else {
                primary.root
            };
            let max = zones
                .iter()
                .filter(|z| !z.release && z.art == key && z.root == root)
                .map(|z| z.layer)
                .max()
                .unwrap_or(0);
            let stagger = if player == 0 { 0. } else { rng.f() * 0.019 };
            let offset = if players == 1 {
                0.
            } else {
                0.32 * (player as f32 / (players - 1) as f32 - 0.5)
            };
            let p = if spec.image == "baked" {
                0.
            } else {
                (pan + offset).clamp(-1., 1.)
            };
            let cents = (rng.f() - 0.5) * 4.;
            let trim = (rng.f() - 0.5) * 1.2;
            for layer in 0..=max {
                let choices = zones.iter().enumerate().filter(|(_, z)| {
                    !z.release && z.art == key && z.root == root && z.layer == layer
                });
                let n = choices.clone().count();
                if n == 0 {
                    continue;
                }
                let (ix, z) = choices.into_iter().nth(turn % n)?;
                let semis = if z.unpitched {
                    0.
                } else {
                    (midi - root) as f32
                };
                let rate = z.pcm.rate as f32 / sr
                    * 2f32.powf((semis + (z.tune_cents + cents) / 100.) / 12.);
                let gain = 10f32.powf((z.gain_db + trim) / 20.) / (players as f32).sqrt();
                let pos = if a.leg {
                    (0.105 + z.onset_ms * 0.001) * z.pcm.rate as f32
                } else {
                    0.
                };
                if a.compensate && !a.leg {
                    lead = f32::max(lead, z.onset_ms * 0.001 * z.pcm.rate as f32 / rate)
                }
                cursors.push(Cursor {
                    zone: ix,
                    pos: (pos - stagger * rate * sr) as f64,
                    rate: rate as f64,
                    gain: [gain * (1. - p).sqrt(), gain * (1. + p).sqrt()],
                    layer: layer as f32,
                    max: max as f32,
                    weight: 0.,
                    picked: -1.,
                    phase: rng.f() * std::f32::consts::TAU,
                });
            }
        }
        for c in &mut cursors {
            let z = &zones[c.zone];
            if lead > 0. {
                c.pos += f64::from(z.onset_ms * 0.001 * z.pcm.rate as f32) - lead as f64 * c.rate
            }
        }
        *delay = delay.saturating_sub(lead as u32);
        let gate = if primary.mode == "loop" {
            gate.unwrap_or(u32::MAX).saturating_add(lead as u32)
        } else {
            u32::MAX
        };
        let release = (primary.release_ms * sr * 0.001).max(1.) as u32;
        let ring = primary.mode == "ring";
        if let Some((ix, z)) = zones
            .iter()
            .enumerate()
            .find(|(_, z)| z.release && z.art == key && (z.lo..=z.hi).contains(&midi))
        {
            let mut c = cursors.first()?.clone();
            c.zone = ix;
            c.rate = z.pcm.rate as f64 / sr as f64 * 2f64.powf((midi - z.root) as f64 / 12.);
            c.pos = 0.;
            c.gain = [10f32.powf(z.gain_db / 20.); 2];
            c.max = 0.;
            c.layer = 0.;
            cursors.push(c)
        }
        Some(Self {
            zones,
            cursors,
            ring,
            done: false,
            level: 0.,
            sr,
            gate,
            release,
            leg: a.leg,
            connected: false,
            wind: !matches!(spec.id.as_str(), "violins" | "violas" | "celli" | "basses"),
            drive: spec.drive,
            tilt: spec.dyn_tilt,
            lp: [0.; 2],

            expr: 1.,
            accent: match art {
                "marc" => 0.4,
                "sfz" => 0.8,
                _ => 0.,
            },
        })
    }
    pub fn streams(&self) -> usize {
        self.cursors.len()
    }
    pub fn released(&self, t: u32) -> bool {
        t >= self.gate
    }
    pub fn fade(&mut self, t: u32, ms: f32, leg: bool) {
        if t < self.gate
            || t.saturating_add((ms * self.sr * 0.001) as u32)
                < self.gate.saturating_add(self.release)
        {
            self.gate = t;
            self.release = (ms * self.sr * 0.001).max(1.) as u32;
            self.connected = leg;
        }
    }
    pub fn tick(&mut self, t: u32, curve: Curve) -> [f32; 2] {
        let age = t as f32 / self.sr;
        let fade = t.saturating_sub(self.gate) as f32 / self.release as f32;
        let leg = (age / 0.065).min(1.);
        let env = if self.leg {
            (leg * FRAC_PI_2).sin()
        } else {
            1.
        } * (fade.min(1.) * FRAC_PI_2).cos().max(0.);
        if t.is_multiple_of(16) {
            self.expr = curve.eval(t);
            let dyn_level = (0.667 + self.expr.max(0.01).log2() / 3.).clamp(0., 1.);
            for c in &mut self.cursors {
                let z = &self.zones[c.zone];
                let target = dyn_level * c.max;
                if c.picked < 0. || (target - c.picked).abs() > 0.59 {
                    c.picked = target.round();
                }
                if z.xfade == "pick" {
                    let goal = if c.picked == c.layer { 1. } else { 0. };
                    let step = 16. / (0.15 * self.sr);
                    c.weight = if t == 0 {
                        goal
                    } else {
                        c.weight + (goal - c.weight).clamp(-step, step)
                    };
                } else {
                    c.weight = ((target - c.layer).abs().min(1.) * FRAC_PI_2).cos().max(0.);
                }
            }
        }
        let mut y = [0.; 2];
        let mut live = false;
        for c in &mut self.cursors {
            let z = &self.zones[c.zone];
            if z.release && (t < self.gate || self.connected) {
                continue;
            }
            if !z.release && fade >= 1. {
                continue;
            }
            if let Some([a, b]) = z.points
                && c.pos >= b as f64
            {
                c.pos = a as f64 + (c.pos - b as f64) % (b - a) as f64
            }
            if c.pos >= z.pcm.frames.len() as f64 {
                continue;
            }
            live = true;
            if c.pos >= 0. && c.weight > 0.0001 {
                let x = hermite(&z.pcm.frames, c.pos, z.points);
                let w = c.weight * if z.release { 1. } else { env };
                for k in 0..2 {
                    y[k] += x[k] * w * c.gain[k]
                }
            }
            let bend = if self.leg && !self.wind {
                0.004 * (leg - 1.)
            } else {
                0.
            };
            c.pos += c.rate * (1. + (bend + 0.00055 * (age * 3.1 + c.phase).sin()) as f64);
        }
        self.done = !live;
        let breath = if self.wind && self.leg {
            1. - 0.29 * (1. - (age / 0.015).min(1.))
        } else {
            1.
        };
        let gain = self.expr.powf(1.3) * breath * (1. + self.accent * (1. - (age / 0.14).min(1.)));
        let drive = self.drive * (self.expr - 1.).max(0.);
        for (x, lp) in y.iter_mut().zip(&mut self.lp) {
            *lp += (*x - *lp) * 0.25;
            *x += (*x - *lp) * self.tilt * (self.expr - 1.);
            if drive > 0. {
                *x = (*x * (1. + drive) + drive * 0.24 * *x * *x).tanh() / (1. + drive * 0.7)
            }
            *x *= gain;
        }
        self.level = self
            .level
            .mul_add(0.998, 0.)
            .max(y[0].abs())
            .max(y[1].abs());
        y
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interpolation_preserves_channels() {
        let p = [[0., 0.], [1., -1.], [2., -2.], [3., -3.]];
        assert_eq!(hermite(&p, 1.5, None), [1.5, -1.5]);
        assert_eq!(hermite(&p, 3., Some([0, 4])), p[3]);
    }

    fn patch(mode: &str) -> Prepared {
        let inst = toml::from_str(
            r#"name="test"
voice="sample"
sample={pack="fixture",id="flute",fallback="sine",image="baked"}"#,
        )
        .unwrap();
        let mut p = Prepared::new(inst);
        let mut z: Zone = toml::from_str(
            r#"id="flute"
root=60
lo=58
hi=62
file="a.wav"
art="sus"
mode="loop"
xfade="dyn"
release_ms=10
onset_ms=12"#,
        )
        .unwrap();
        z.mode = mode.to_owned();
        z.pcm = crate::pack::Pcm {
            rate: 48000,
            frames: vec![[0.4, -0.2]; 12000].into(),
        };
        if mode == "loop" {
            z.points = Some([1000, 8000]);
        }
        let mut upper = z.clone();
        upper.layer = 1;
        p.zones = Some(vec![z.clone(), z, upper].into());
        p
    }
    #[test]
    fn round_robin_onset_and_legato() {
        let p = patch("loop");
        let mut delay = 5760;
        let a = Sample::new(
            &p,
            60,
            0.,
            None,
            &mut delay,
            48000.,
            Attack {
                compensate: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert!((5100..5300).contains(&delay));
        let mut b = Sample::new(
            &p,
            60,
            0.,
            None,
            &mut delay,
            48000.,
            Attack {
                leg: true,
                rr: 1,
                ..Default::default()
            },
        )
        .unwrap();
        assert_ne!(a.cursors[0].zone, b.cursors[0].zone);
        assert!(b.cursors[0].pos > 4800.);
        assert_eq!(b.tick(0, Curve::default()), [0.; 2]);
        assert!(Sample::new(&p, 70, 0., None, &mut delay, 48000., Default::default()).is_none());
    }
    #[test]
    fn ring_ignores_gate_until_rest() {
        let mut s = Sample::new(
            &patch("ring"),
            60,
            0.,
            Some(1),
            &mut 0,
            48000.,
            Default::default(),
        )
        .unwrap();
        assert!(s.tick(2, Curve::default())[0].is_finite());
        assert!(!s.done);
        s.fade(100, 80., false);
        s.tick(4000, Curve::default());
        assert!(s.done);
    }
    #[test]
    fn loop_and_dynamic_layers() {
        let mut s = Sample::new(
            &patch("loop"),
            60,
            0.,
            None,
            &mut 0,
            48000.,
            Default::default(),
        )
        .unwrap();
        let mut c = Curve {
            n: 1,
            ..Default::default()
        };
        assert_eq!(s.tick(0, c), [0.; 2]);
        c.to[0] = 0.25;
        let quiet = s.tick(16, c)[0];
        c.to[0] = 2.;
        let loud = s.tick(32, c);
        assert!(quiet > 0. && loud[0] > quiet && loud[1] < 0.);
        for i in 33..20000 {
            assert!(s.tick(i, c)[0] > 0.)
        }
        assert!(!s.done);
    }
}
