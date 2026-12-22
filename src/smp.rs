//! Sample cursors share immutable stereo PCM. Positions are in source frames.
use crate::{
    dsp::Rng,
    pack::Zone,
    phrase::Shape,
    voice::{Curve, Prepared},
};
use std::{f32::consts::FRAC_PI_2, sync::Arc};
/// The recording an articulation plays from.
pub fn recorded(art: &str) -> &str {
    match art {
        "leg" | "marc" | "sfz" | "nv" => "sus",
        _ => art,
    }
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Attack {
    pub art: Option<&'static str>,
    pub rr: u32,
    pub leg: bool,
    pub compensate: bool,
    pub parts: usize,
    /// Take the recorded vibrato where the instrument has it.
    pub vibrato: bool,
    pub shape: Shape,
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
    ending: Option<Ending>,
}
/// The recorded end of a note, entered from wherever its loop was when the player let go.
#[derive(Clone, Copy, Debug)]
struct Ending {
    pos: f64,
    /// Level that joins it to the loop, and how alike the two are there.
    gain: f32,
    like: f32,
}
impl Ending {
    /// Lines the ending up with the wave being left, within one period, so that the two do not cancel.
    fn from(z: &Zone, pos: f64, tail: usize) -> Self {
        let p = &z.pcm.frames;
        let hz = 440. * 2f32.powf((z.root as f32 - 69.) / 12.);
        let period = (z.pcm.rate as f32 / hz) as usize;
        let window = (2 * period).clamp(256, 1024);
        let here = pos as usize;
        let plain = Self {
            pos: tail as f64,
            gain: 1.,
            like: 0.,
        };
        if here < window || here >= p.len() || tail + period >= p.len() || tail < window {
            return plain;
        }
        let mono = |i: usize| p[i][0] + p[i][1];
        let power = |end: usize| (0..window).step_by(4).map(|k| mono(end - k).powi(2)).sum::<f32>();
        let now = power(here);
        let mut best = (f32::MIN, tail);
        for d in (0..period).step_by(2 + period / 400) {
            let c: f32 = (0..window)
                .step_by(4)
                .map(|k| mono(here - k) * mono(tail + d - k))
                .sum();
            if c > best.0 {
                best = (c, tail + d)
            }
        }
        let then = power(best.1);
        if now <= 0. || then <= 0. {
            return plain;
        }
        Self {
            pos: best.1 as f64,
            gain: (now / then).sqrt().clamp(0.05, 1.3),
            like: (best.0 / (now * then).sqrt()).clamp(0., 1.),
        }
    }
}
/// How long the loop takes to give way to the recorded ending.
const JOIN_S: f32 = 0.07;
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
    /// When the player lets go, and how long a note without a recorded ending then takes to die.
    gate: u32,
    release: u32,
    /// A fade that overrides the ending: when, how long, and whether the next note takes over.
    cut: Option<(u32, u32, bool)>,
    leg: bool,
    wind: bool,
    drive: f32,
    tilt: f32,
    lp: [f32; 2],
    shape: Shape,
    expr: f32,
    accent: f32,
}
/// A sound dying away by itself: quick at first, then lingering.
fn dying(u: f32) -> f32 {
    let u = u.clamp(0., 1.);
    (1. - u).powi(2) * (-1.2 * u).exp()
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
        let held = matches!(art, "sus" | "leg");
        let mut key = recorded(art);
        let covers = |z: &Zone, key: &str| z.art == key && (z.lo..=z.hi).contains(&midi);
        if a.vibrato && held && zones.iter().any(|z| covers(z, "vib")) {
            key = "vib"
        }
        let primary = zones.iter().find(|z| covers(z, key))?;
        let players = (spec.players as usize / a.parts.max(1)).max(1);
        // The takes to choose from: (recording, root, alternate), nearest first.
        let mut takes: Vec<(&str, i32, usize)> = vec![];
        if players > 1 {
            // Every player of a section needs a recording of their own. Two copies of one
            // recording a few milliseconds apart are a chorus effect, not two players.
            // Straight and vibrato takes never mix: the whole section plays one way.
            let near = (primary.root - midi).abs().max(5);
            let count = |root: i32, layer: usize| {
                let of = |z: &&Zone| z.art == key && z.root == root && z.layer == layer;
                zones.iter().filter(of).count()
            };
            for z in zones
                .iter()
                .filter(|z| z.art == key && z.layer == 0 && (z.root - midi).abs() <= near)
            {
                let n = takes.iter().filter(|t| t.1 == z.root).count();
                // A louder layer with fewer alternates has to go round as well.
                let own = (0..).map(|l| count(z.root, l)).take_while(|&c| c > 0).min();
                if own.is_some_and(|own| n < own) {
                    takes.push((key, z.root, n))
                }
            }
            takes.sort_by_key(|&(_, root, n)| ((root - midi).abs(), n));
            takes.truncate(players + 2);
            // Each time round, the alternates left over get their turn.
            let round = a.rr as usize / takes.len().max(1);
            takes.iter_mut().for_each(|t| t.2 += round);
        } else {
            let real = zones
                .iter()
                .filter(|z| z.art == key && z.root == primary.root && z.layer == 0)
                .count()
                .max(1);
            takes.extend((0..real).map(|n| (key, primary.root, n)));
            if real < 3 {
                for z in zones.iter().filter(|z| z.art == key && (z.root - midi).abs() <= 2) {
                    if !takes.iter().any(|t| t.1 == z.root) {
                        takes.push((key, z.root, a.rr as usize))
                    }
                }
            }
        }
        let players = players.min(takes.len());
        let mut rng = Rng::new(a.rr.wrapping_mul(7919) ^ midi as u32);
        let mut cursors = Vec::new();
        let mut lead = 0.;
        for player in 0..players {
            let (key, root, turn) = takes[(a.rr as usize + player) % takes.len()];
            let max = zones
                .iter()
                .filter(|z| z.art == key && z.root == root)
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
                let choices = zones
                    .iter()
                    .enumerate()
                    .filter(|(_, z)| z.art == key && z.root == root && z.layer == layer);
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
                    ending: None,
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
        Some(Self {
            zones,
            cursors,
            ring,
            done: false,
            level: 0.,
            sr,
            gate,
            release,
            cut: None,
            leg: a.leg,
            wind: !matches!(
                spec.id.as_str(),
                "violins" | "violas" | "celli" | "basses" | "violin_solo"
            ),
            drive: spec.drive,
            tilt: spec.dyn_tilt,
            lp: [0.; 2],
            shape: a.shape,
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
        t >= self.gate || self.cut.is_some_and(|(at, ..)| t >= at)
    }
    /// Lets the note go now, to end as it was recorded.
    pub fn let_go(&mut self, t: u32) {
        self.gate = self.gate.min(t)
    }
    /// A hand laid on a ringing instrument.
    pub fn damp(&mut self, t: u32) {
        self.fade(t, self.release as f32 * 1000. / self.sr, false)
    }
    pub fn fade(&mut self, t: u32, ms: f32, leg: bool) {
        let len = (ms * self.sr * 0.001).max(1.) as u32;
        if self
            .cut
            .is_none_or(|(at, was, _)| t.saturating_add(len) < at.saturating_add(was))
        {
            self.cut = Some((t, len, leg))
        }
    }
    pub fn tick(&mut self, t: u32, curve: Curve) -> [f32; 2] {
        let age = t as f32 / self.sr;
        let leg = (age / 0.065).min(1.);
        let mut env = if self.leg {
            (leg * FRAC_PI_2).sin()
        } else {
            1.
        };
        let mut over = false;
        if let Some((at, len, joined)) = self.cut
            && t >= at
        {
            let u = (t - at) as f32 / len as f32;
            over = u >= 1.;
            env *= if joined {
                (u.min(1.) * FRAC_PI_2).cos().max(0.)
            } else {
                dying(u)
            }
        }
        if t.is_multiple_of(16) {
            // The voice's gain follows expr^1.3, so this many decibels come out as asked.
            self.expr = curve.eval(t) * 10f32.powf(self.shape.at(t) / 26.);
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
        let since = t.saturating_sub(self.gate) as f32;
        for c in &mut self.cursors {
            let z = &self.zones[c.zone];
            let len = z.pcm.frames.len() as f64;
            // How much of the loop is left, and how much of the ending is in.
            let (mut hold, mut end) = (1., 0.);
            if t >= self.gate {
                if let Some(tail) = z.tail {
                    let e = *c
                        .ending
                        .get_or_insert_with(|| Ending::from(z, c.pos, tail));
                    let u = (since / (JOIN_S * self.sr)).min(1.) * FRAC_PI_2;
                    let (s, k) = u.sin_cos();
                    let both = (1. + 2. * e.like * s * k).sqrt();
                    hold = if u >= FRAC_PI_2 { 0. } else { k.max(0.) / both };
                    // The ending comes to its own level as it goes.
                    let settle = (since / (0.3 * self.sr)).min(1.);
                    end = s / both * (e.gain + (e.gain.min(1.) - e.gain) * settle);
                } else {
                    let u = since / self.release as f32;
                    hold = if u >= 1. { 0. } else { dying(u) };
                }
            }
            if over {
                continue;
            }
            if let Some([a, b]) = z.points
                && c.pos >= b as f64
            {
                c.pos = a as f64 + (c.pos - b as f64) % (b - a) as f64
            }
            let sway = if self.leg && !self.wind {
                0.004 * (leg - 1.)
            } else {
                0.
            } + 0.00055 * (age * 3.1 + c.phase).sin();
            let rate = c.rate * (1. + sway as f64);
            let w = c.weight * env;
            let mut add = |pos: f64, points, w: f32| {
                if pos >= 0. && w > 0.0001 {
                    let x = hermite(&z.pcm.frames, pos, points);
                    for k in 0..2 {
                        y[k] += x[k] * w * c.gain[k]
                    }
                }
            };
            if hold > 0. && c.pos < len {
                live = true;
                add(c.pos, z.points, w * hold);
                c.pos += rate;
            }
            if let Some(e) = &mut c.ending
                && e.pos < len
            {
                live = true;
                add(e.pos, None, w * end);
                e.pos += rate;
            }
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
        assert!(s.tick(2000, Curve::default())[0] > 0.);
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
    #[test]
    fn a_let_go_note_plays_its_recorded_ending() {
        let mut p = patch("loop");
        let mut zones = p.zones.as_ref().unwrap().to_vec();
        // A 200 Hz tone whose last 3000 frames die away.
        let tone: Vec<[f32; 2]> = (0..12000)
            .map(|i| {
                let left = ((12000 - i) as f32 / 3000.).min(1.);
                [(i as f32 * std::f32::consts::TAU / 240.).sin() * 0.4 * left; 2]
            })
            .collect();
        for z in &mut zones {
            z.root = 55;
            z.lo = 50;
            z.points = Some([960, 7920]);
            z.tail = Some(8000);
            z.pcm.frames = tone.clone().into();
        }
        p.zones = Some(zones.into());
        let mut s = Sample::new(&p, 55, 0., Some(9000), &mut 0, 48000., Default::default()).unwrap();
        let y: Vec<f32> = (0..16000).map(|t| s.tick(t, Curve::default())[0]).collect();
        let peak = |a: usize, b: usize| y[a..b].iter().fold(0f32, |m, x| m.max(x.abs()));
        let held = peak(7000, 8900);
        // No dip or bump while the ending takes over, then the recorded decay, then nothing.
        for at in (9000..9900).step_by(240) {
            let now = peak(at, at + 240);
            assert!((0.85..1.15).contains(&(now / held)), "{at}: {now} of {held}");
        }
        assert!(peak(11600, 11840) < held * 0.6 && peak(11600, 11840) > held * 0.1);
        assert!(s.done);
        // A steal still silences it at once.
        let mut s = Sample::new(&p, 55, 0., Some(100), &mut 0, 48000., Default::default()).unwrap();
        for t in 0..2000 {
            if t == 1000 {
                s.fade(t, 8., false)
            }
            s.tick(t, Curve::default());
        }
        assert!(s.done);
    }
    #[test]
    fn section_players_never_share_a_recording() {
        let mut p = patch("loop");
        p.inst.sample.as_mut().unwrap().players = 3;
        let of = |s: &Sample| {
            let mut z: Vec<_> = s.cursors.iter().map(|c| c.zone).collect();
            z.sort();
            z
        };
        for rr in 0..4 {
            let s = Sample::new(
                &p,
                60,
                0.,
                None,
                &mut 0,
                48000.,
                Attack {
                    rr,
                    ..Default::default()
                },
            )
            .unwrap();
            // The louder layer has one recording, so one player takes both alternates in turn.
            assert_eq!(of(&s), [rr as usize % 2, 2]);
        }
        let mut z = p.zones.as_ref().unwrap().to_vec();
        z.push(z[2].clone());
        p.zones = Some(z.into());
        let s = Sample::new(&p, 60, 0., None, &mut 0, 48000., Attack::default()).unwrap();
        assert_eq!(of(&s), [0, 1, 2, 3]);
    }

    #[test]
    fn a_section_plays_all_straight_or_all_with_vibrato() {
        let mut p = patch("loop");
        p.inst.sample.as_mut().unwrap().players = 2;
        let straight = p.zones.as_ref().unwrap()[0].clone();
        let zones = [("sus", 60), ("sus", 64), ("vib", 60), ("vib", 64)].map(|(art, root)| {
            let mut z = straight.clone();
            z.art = art.to_owned();
            z.root = root;
            z.lo = root - 2;
            z.hi = root + 1;
            z
        });
        p.zones = Some(zones.to_vec().into());
        for (vibrato, want) in [(false, "sus"), (true, "vib")] {
            for rr in 0..4 {
                let a = Attack {
                    rr,
                    vibrato,
                    ..Default::default()
                };
                let s = Sample::new(&p, 60, 0., None, &mut 0, 48000., a).unwrap();
                assert_eq!(s.cursors.len(), 2);
                assert!(s.cursors.iter().all(|c| s.zones[c.zone].art == want));
            }
        }
    }
}
