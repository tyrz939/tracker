//! The shared effects a block at a time, for the Pentium III: the same reverb, space, echo,
//! chorus, DC blocker and limiter as [`crate::dsp`], with the same line lengths, gains and
//! filters, each fed by one mono send (all of them only ever hear the middle).
//!
//! Every ring is exactly as long as its delay, so what is read and what is written over it sit
//! in one cache line. A power of two and a mask would save an instruction that running whole
//! stretches between wraps saves already, and would drag twice the memory through the cache.

use crate::dsp::{
    DcBlock, ECHO_MAX_S, Limiter, OnePole, ReverbPlan, one_pole_coef, sin_forward as sin_cycles,
};
use crate::engine::BLOCK;
use crate::simd::{F32x4, Lane, Lined, peak};

type Block = Lined<BLOCK>;

/// Far under hearing and far over where floats turn denormal, which a Pentium III takes a
/// hundred cycles each over: a trickle of it into every loop keeps a dying tail quick.
const TRICKLE: f32 = 1e-18;

/// A ring read and written in stretches.
#[derive(Clone, Debug)]
struct Ring {
    buf: Vec<f32>,
    at: usize,
}

impl Ring {
    fn new(n: usize) -> Ring {
        Ring {
            buf: vec![0.0; n.max(BLOCK)],
            at: 0,
        }
    }

    /// Copies out what was written `back` samples before the next one to be.
    #[inline]
    fn read(&self, back: usize, out: &mut [f32]) {
        let len = self.buf.len();
        let from = if self.at >= back {
            self.at - back
        } else {
            self.at + len - back
        };
        let first = out.len().min(len - from);
        out[..first].copy_from_slice(&self.buf[from..from + first]);
        let rest = out.len() - first;
        if rest > 0 {
            out[first..].copy_from_slice(&self.buf[..rest]);
        }
    }

    #[inline]
    fn write(&mut self, x: &[f32]) {
        let first = x.len().min(self.buf.len() - self.at);
        self.buf[self.at..self.at + first].copy_from_slice(&x[..first]);
        let rest = x.len() - first;
        if rest > 0 {
            self.buf[..rest].copy_from_slice(&x[first..]);
        }
        self.at += x.len();
        if self.at >= self.buf.len() {
            self.at -= self.buf.len();
        }
    }
}

/// A Schroeder all-pass over a block, no longer than its line.
#[inline]
fn all_pass(line: &mut Ring, g: f32, x: &mut [f32]) {
    let mut z = Block::ZERO;
    let z = &mut z[..x.len()];
    line.read(line.buf.len(), z);
    for (x, z) in x.iter_mut().zip(z.iter_mut()) {
        let v = *x + g * *z;
        *x = *z - g * v;
        *z = v;
    }
    // `z` now holds what goes in.
    line.write(z);
}

/// [`crate::dsp::Reverb`], a block at a time.
#[derive(Clone, Debug)]
pub struct FastReverb {
    pre: Ring,
    diff: [(Ring, f32); 2],
    lines: [Ring; 8],
    gains: Lined<8>,
    damp: Lined<8>,
    damp_a: f32,
    hp: [DcBlock; 2],
    tone: [OnePole; 2],
    t60: f32,
    sr: f32,
    mod_depth: f32,
    mod_phase: f32,
    mod_step: f32,
    out: f32,
    /// Samples since anything went in that could still be heard coming out.
    quiet: u32,
}

impl FastReverb {
    /// The room `p` tells of, empty.
    pub(crate) fn of(p: &ReverbPlan) -> FastReverb {
        let sr = p.sr;
        FastReverb {
            pre: Ring::new(p.pre),
            diff: p.diff.map(|(n, g)| (Ring::new(n), g)),
            lines: p.lines.map(Ring::new),
            gains: Lined(p.gains),
            damp: Lined::ZERO,
            damp_a: p.damp,
            hp: [DcBlock::new(sr); 2],
            tone: [OnePole { a: p.tone, y: 0.0 }; 2],
            t60: p.t60,
            sr,
            mod_depth: p.mod_depth,
            mod_phase: 0.0,
            mod_step: p.mod_step,
            out: p.out,
            quiet: u32::MAX / 2,
        }
    }

    pub fn set_t60(&mut self, t60: f32) {
        let t60 = t60.clamp(0.2, 30.0);
        if (t60 - self.t60).abs() < 1e-3 {
            return;
        }
        self.t60 = t60;
        for (g, d) in self.gains.iter_mut().zip(&self.lines) {
            *g = 0.001f32.powf(d.buf.len() as f32 / (t60 * self.sr));
        }
    }

    /// `x` (the middle of what is sent) in, the wet pair added to `l` and `r` at `gain`.
    pub fn run(&mut self, x: &[f32], gain: f32, l: &mut [f32], r: &mut [f32]) {
        let n = x.len();
        // The sway goes on whether or not anyone hears it.
        let sway = |p: f32| {
            let (s, c) = (sin_cycles(p), sin_cycles(p + 0.25));
            [s, c, -s, -c]
        };
        let from = self.mod_phase;
        if self.mod_depth > 0.0 {
            // Added up a sample at a time: a step this small rounds, and the plain reverb's
            // sway is the rounded one.
            let mut p = self.mod_phase;
            for _ in 0..n {
                p += self.mod_step;
                if p >= 1.0 {
                    p -= 1.0;
                }
            }
            self.mod_phase = p;
        }
        if peak(x) > 1e-7 {
            self.quiet = 0;
        } else {
            self.quiet = self.quiet.saturating_add(n as u32);
            // Down 140 dB from full scale and nothing new: stop working.
            if self.quiet as f32 > (self.t60 * 2.4 + 0.5) * self.sr {
                return;
            }
        }
        let mut store: Block = Block::ZERO;
        let y = &mut store[..n];
        self.pre.read(self.pre.buf.len(), y);
        let mut fresh: Block = Block::ZERO;
        for (f, x) in fresh.iter_mut().zip(x) {
            *f = x + TRICKLE;
        }
        self.pre.write(&fresh[..n]);
        for (line, g) in &mut self.diff {
            all_pass(line, *g, y);
        }

        let mut o = [Block::ZERO; 8];
        for (k, (line, o)) in self.lines.iter().zip(&mut o).enumerate() {
            let len = line.buf.len();
            if self.mod_depth > 0.0 && k % 2 == 1 {
                // The odd lines sway: a straight line across the block, at most a thirtieth of
                // a sample long, off one whole-sample place.
                let back = |s: [f32; 4]| len as f32 - 1.0 - self.mod_depth * (0.5 + 0.5 * s[k / 2]);
                let first = self.mod_phase_after(from, 1);
                let (b0, b1) = (back(sway(first)), back(sway(self.mod_phase)));
                let whole = b0 as usize;
                let mut near: Block = Block::ZERO;
                let mut far: Block = Block::ZERO;
                line.read(whole, &mut near[..n]);
                line.read(whole + 1, &mut far[..n]);
                let mut f = b0 - whole as f32;
                let df = (b1 - b0) / (n.max(2) - 1) as f32;
                for i in 0..n {
                    o[i] = near[i] + (far[i] - near[i]) * f;
                    f += df;
                }
            } else {
                line.read(len, &mut o[..n]);
            }
        }

        // Eight lines are two registers of four; a block goes four samples at a time, turned
        // on its side and back.
        let a = F32x4::splat(self.damp_a);
        let (g0, g1) = (F32x4::load(&self.gains[..4]), F32x4::load(&self.gains[4..]));
        let (mut d0, mut d1) = (F32x4::load(&self.damp[..4]), F32x4::load(&self.damp[4..]));
        let quarter = F32x4::splat(0.25);
        let feed = F32x4::new(0.35, -0.35, 0.35, -0.35);
        let mut wl: Block = Block::ZERO;
        let mut wr: Block = Block::ZERO;
        let mut i = 0;
        // A block that is no multiple of four runs on over zeros, and its state is taken where
        // it ends.
        let mut states = [(d0, d1); 4];
        while i < n {
            let mut p = F32x4::transpose([0, 1, 2, 3].map(|k| F32x4::load(&o[k][i..])));
            let mut q = F32x4::transpose([4, 5, 6, 7].map(|k| F32x4::load(&o[k][i..])));
            for t in 0..4 {
                d0 += a * (p[t] - d0);
                d1 += a * (q[t] - d1);
                states[t] = (d0, d1);
                let (x0, x1) = (d0 * g0, d1 * g1);
                let k = F32x4::splat((x0 + x1).sum()) * quarter;
                let f = F32x4::splat(store[i + t]) * feed - k;
                p[t] = x0;
                q[t] = x1;
                let mut e = [0.0f32; 8];
                x0.store(&mut e[..4]);
                x1.store(&mut e[4..]);
                wl[i + t] = e[0] - e[2] + e[4] - e[6] + 0.5 * (e[1] - e[5]);
                wr[i + t] = e[1] - e[3] + e[5] - e[7] + 0.5 * (e[2] - e[6]);
                p[t] += f;
                q[t] += f;
            }
            for (k, v) in F32x4::transpose(p).into_iter().enumerate() {
                v.store(&mut o[k][i..]);
            }
            for (k, v) in F32x4::transpose(q).into_iter().enumerate() {
                v.store(&mut o[4 + k][i..]);
            }
            i += 4;
        }
        let (d0, d1) = states[(n + 3) % 4];
        d0.store(&mut self.damp[..4]);
        d1.store(&mut self.damp[4..]);
        for (line, o) in self.lines.iter_mut().zip(&o) {
            line.write(&o[..n]);
        }
        let g = self.out * gain;
        for i in 0..n {
            l[i] += self.tone[0].lp(self.hp[0].run(wl[i])) * g;
            r[i] += self.tone[1].lp(self.hp[1].run(wr[i])) * g;
        }
    }

    /// The sway's phase `n` samples after `p`.
    fn mod_phase_after(&self, p: f32, n: u32) -> f32 {
        let p = p + self.mod_step * n as f32;
        if p >= 1.0 { p - 1.0 } else { p }
    }
}

const CHORUS_LEN: usize = 2048;

/// [`crate::dsp::Chorus`], its sweeps straight lines sixteen samples long.
#[derive(Clone, Debug)]
pub struct FastChorus {
    /// The line, and its first sample again past the end.
    buf: Box<[f32; CHORUS_LEN + 1]>,
    at: usize,
    phase: f32,
    step: f32,
    fast: f32,
    fast_step: f32,
    base: f32,
    depth: f32,
    shimmer: f32,
    quiet: u32,
}

impl FastChorus {
    pub fn new(sr: f32) -> FastChorus {
        FastChorus {
            buf: Box::new([0.0; CHORUS_LEN + 1]),
            at: 0,
            phase: 0.0,
            step: 0.42 / sr,
            fast: 0.0,
            fast_step: 5.7 / sr,
            base: 0.013 * sr,
            depth: 0.0045 * sr,
            shimmer: 0.0003 * sr,
            quiet: CHORUS_LEN as u32,
        }
    }

    /// How far back the three left and the three right taps sit.
    fn backs(&self) -> [f32; 6] {
        let quiver = self.shimmer * sin_cycles(self.fast);
        std::array::from_fn(|k| {
            let s = self.depth * sin_cycles(self.phase + (k % 3) as f32 / 3.0) + quiver;
            self.base + if k < 3 { s } else { -s }
        })
    }

    /// Adds the wet pair to `l` and `r`.
    pub fn run(&mut self, x: &[f32], l: &mut [f32], r: &mut [f32]) {
        if peak(x) > 0.0 {
            self.quiet = 0;
        } else {
            self.quiet = self.quiet.saturating_add(x.len() as u32);
        }
        let heard = self.quiet < CHORUS_LEN as u32;
        for ((x, l), r) in x.chunks(16).zip(l.chunks_mut(16)).zip(r.chunks_mut(16)) {
            let from = if heard { self.backs() } else { [0.0; 6] };
            for _ in 0..x.len() {
                self.phase += self.step;
                if self.phase >= 1.0 {
                    self.phase -= 1.0;
                }
                self.fast += self.fast_step;
                if self.fast >= 1.0 {
                    self.fast -= 1.0;
                }
            }
            for (i, x) in x.iter().enumerate() {
                let at = (self.at + i) & (CHORUS_LEN - 1);
                self.buf[at] = *x;
                if at == 0 {
                    self.buf[CHORUS_LEN] = *x;
                }
            }
            if heard {
                let to = self.backs();
                let per = 1.0 / x.len() as f32;
                for k in 0..6 {
                    let out = if k < 3 { &mut *l } else { &mut *r };
                    let by = (to[k] - from[k]) * per;
                    // Counted from a line's length behind, so it is never negative.
                    let p = CHORUS_LEN as f32 - from[k];
                    let step = 1.0 - by;
                    for (i, o) in out.iter_mut().enumerate() {
                        let q = p + i as f32 * step - by;
                        let whole = q as i32;
                        let f = q - whole as f32;
                        let j = (self.at + whole as usize) & (CHORUS_LEN - 1);
                        let a = self.buf[j];
                        *o += (a + (self.buf[j + 1] - a) * f) * 0.4;
                    }
                }
            }
            self.at = (self.at + x.len()) & (CHORUS_LEN - 1);
        }
    }
}

/// [`crate::dsp::Echo`]: a pair of lines side by side, only as long as the repeat is.
#[derive(Clone, Debug)]
pub struct FastEcho {
    /// Left and right, interleaved.
    buf: Vec<[f32; 2]>,
    at: usize,
    time: f32,
    target: f32,
    feedback: f32,
    a: f32,
    hp_a: f32,
    lp: [f32; 2],
    hp: [f32; 2],
    sr: f32,
    /// Samples in a row that were too quiet to hear, in and out.
    quiet: u32,
}

impl FastEcho {
    pub fn new(sr: f32) -> FastEcho {
        // Room for the longest, so that no song's asks for more; what it does not use is never
        // touched, and never in a cache.
        let most = (ECHO_MAX_S * sr) as usize + 1 + BLOCK + 2;
        let mut e = FastEcho {
            buf: Vec::with_capacity(most),
            at: 0,
            time: 0.375 * sr,
            target: 0.375 * sr,
            feedback: 0.4,
            a: one_pole_coef(3000.0, sr),
            hp_a: one_pole_coef(160.0, sr),
            lp: [0.0; 2],
            hp: [0.0; 2],
            sr,
            quiet: 0,
        };
        e.fit();
        e.quiet = e.buf.len() as u32;
        e
    }

    /// Makes the ring as long as the longer of where the time is and where it is going, and
    /// keeps what it holds, faded in where it now begins, so a longer time that glides back past
    /// it does not hit an edge. Only when a song brings a new time, and once it has got there.
    fn fit(&mut self) {
        let n = self.time.max(self.target) as usize + BLOCK + 2;
        if n == self.buf.len() {
            return;
        }
        let had = self.buf.len();
        self.buf.rotate_left(self.at);
        self.at = 0;
        if n < had {
            self.buf.copy_within(had - n.., 0);
            self.buf.truncate(n);
            return;
        }
        for (i, x) in self.buf.iter_mut().take(256).enumerate() {
            *x = x.map(|x| x * (i as f32 / 256.0));
        }
        self.buf.resize(n, [0.0; 2]);
        self.buf.rotate_right(n - had);
    }

    pub fn set(&mut self, secs: f32, feedback: f32, tone_hz: f32) {
        let longest = (ECHO_MAX_S * self.sr) as usize + 1;
        let target = (secs * self.sr).clamp(16.0, longest as f32);
        self.feedback = feedback.clamp(0.0, 0.9);
        self.a = one_pole_coef(tone_hz, self.sr);
        if target != self.target {
            self.target = target;
            self.fit();
        }
    }

    /// `x` (the middle) in, the wet pair out: written, not added.
    pub fn run(&mut self, x: &[f32], l: &mut [f32], r: &mut [f32]) {
        let len = self.buf.len();
        if self.quiet as usize > len && peak(x) == 0.0 {
            for _ in 0..x.len() {
                self.time += (self.target - self.time) * 0.0002;
            }
            l.fill(0.0);
            r.fill(0.0);
            return;
        }
        let before = self.time;
        let mut loudest = 0.0f32;
        for ((x, l), r) in x.iter().zip(l.iter_mut()).zip(r.iter_mut()) {
            self.time += (self.target - self.time) * 0.0002;
            let whole = self.time as i32;
            let f = self.time - whole as f32;
            let whole = whole as usize;
            let i = if self.at >= whole {
                self.at - whole
            } else {
                self.at + len - whole
            };
            let [al, ar] = self.buf[i];
            let [bl, br] = self.buf[if i == 0 { len - 1 } else { i - 1 }];
            let yl = al + (bl - al) * f;
            let yr = ar + (br - ar) * f;
            // Over to the other side, darker, its bottom taken out.
            self.lp[0] += self.a * (yr - self.lp[0]);
            self.hp[0] += self.hp_a * (self.lp[0] - self.hp[0]);
            self.lp[1] += self.a * (yl - self.lp[1]);
            self.hp[1] += self.hp_a * (self.lp[1] - self.hp[1]);
            self.buf[self.at] = [
                *x + TRICKLE + self.feedback * (self.lp[0] - self.hp[0]),
                self.feedback * (self.lp[1] - self.hp[1]) + TRICKLE,
            ];
            self.at += 1;
            if self.at == len {
                self.at = 0;
            }
            loudest = Lane::max(loudest, Lane::max(yl.abs(), yr.abs()));
            *l = yl;
            *r = yr;
        }
        if before == self.time && len > self.time.max(self.target) as usize + BLOCK + 2 {
            self.fit();
        }
        if loudest < 1e-7 && peak(x) < 1e-7 {
            self.quiet = self.quiet.saturating_add(x.len() as u32);
        } else {
            self.quiet = 0;
        }
    }
}

/// [`Limiter`], which costs a copy while nothing is loud.
#[derive(Clone, Debug)]
pub struct FastLimiter {
    inner: Limiter,
    /// Samples the window still holds something loud for.
    busy: u32,
}

impl FastLimiter {
    pub fn new(sr: f32, ceiling: f32) -> FastLimiter {
        FastLimiter {
            inner: Limiter::new(sr, ceiling),
            busy: 0,
        }
    }

    pub fn gain(&self) -> f32 {
        self.inner.current_gain()
    }

    /// How many samples late the sound comes out.
    pub fn delay(&self) -> usize {
        self.inner.window()
    }

    /// `l` and `r` in place.
    pub fn run(&mut self, l: &mut [f32], r: &mut [f32]) {
        let loud = Lane::max(peak(l), peak(r)) > self.inner.ceiling;
        if loud {
            self.busy = self.inner.window() as u32 + l.len() as u32;
        }
        if self.busy == 0 && self.inner.settled() {
            self.inner.pass(l, r);
        } else {
            self.busy = self.busy.saturating_sub(l.len() as u32);
            for (l, r) in l.iter_mut().zip(r.iter_mut()) {
                (*l, *r) = self.inner.run(*l, *r);
            }
        }
    }
}

/// All of them, and the DC blocker the mix goes through.
#[derive(Clone, Debug)]
pub struct FastFx {
    pub room: FastReverb,
    pub space: FastReverb,
    pub echo: FastEcho,
    pub chorus: FastChorus,
    pub dc: [DcBlock; 2],
    pub limiter: FastLimiter,
}

impl FastFx {
    /// The tracker's own: [`crate::engine::Engine`] has the plain ones with the same numbers.
    pub fn new(sr: f32) -> FastFx {
        FastFx {
            room: FastReverb::of(&ReverbPlan::room(sr, 2.4, 1.25)),
            space: FastReverb::of(&ReverbPlan::space(sr, 6.0)),
            echo: FastEcho::new(sr),
            chorus: FastChorus::new(sr),
            dc: [DcBlock::new(sr); 2],
            limiter: FastLimiter::new(sr, crate::engine::CEILING),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::{Chorus, Echo, Reverb, Rng};

    /// Noise in bursts, so the tails between them count too.
    fn send(n: usize) -> Vec<f32> {
        let mut r = Rng::new(9);
        let mut lp = OnePole::new(4000.0, 48_000.0);
        (0..n)
            .map(|i| lp.lp(r.bi()) * if i % 40_000 < 9000 { 0.8 } else { 0.0 })
            .collect()
    }

    fn snr(want: &[(f32, f32)], got: &[(f32, f32)]) -> f64 {
        let sq = |x: f32| f64::from(x).powi(2);
        let s: f64 = want.iter().map(|w| sq(w.0) + sq(w.1)).sum();
        let e: f64 = want
            .iter()
            .zip(got)
            .map(|(w, g)| sq(w.0 - g.0) + sq(w.1 - g.1))
            .sum();
        10.0 * (s / e.max(1e-30)).log10()
    }

    #[test]
    fn it_looks_ahead_as_far_as_the_card_s() {
        // The player tells of one latency for both.
        let l = FastLimiter::new(48_000.0, crate::engine::CEILING);
        assert_eq!(l.delay(), crate::fx8010::LOOK);
    }

    /// Runs `f` over odd block sizes as well as whole ones.
    fn blocks(x: &[f32], mut f: impl FnMut(&[f32], &mut [f32], &mut [f32])) -> Vec<(f32, f32)> {
        let mut out = Vec::new();
        let mut at = 0;
        let mut k = 0;
        while at < x.len() {
            let n = [64, 64, 17, 64, 3, 50][k % 6].min(x.len() - at);
            k += 1;
            let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
            f(&x[at..at + n], &mut l[..n], &mut r[..n]);
            out.extend(l[..n].iter().copied().zip(r[..n].iter().copied()));
            at += n;
        }
        out
    }

    #[test]
    fn the_fast_reverbs_are_the_reverbs() {
        let sr = 48_000.0;
        let x = send(240_000);
        // The space's sway is where they part: the plain one works out a place thousands of
        // samples back in one float, which has a thousandth of a sample to give.
        for (mut slow, plan, least) in [
            (
                Reverb::new(sr, 2.4, 1.25),
                ReverbPlan::room(sr, 2.4, 1.25),
                100.0,
            ),
            (Reverb::space(sr, 6.0), ReverbPlan::space(sr, 6.0), 62.0),
        ] {
            let mut fast = FastReverb::of(&plan);
            let want: Vec<_> = x.iter().map(|x| slow.run(*x, *x)).collect();
            let got = blocks(&x, |x, l, r| fast.run(x, 1.0, l, r));
            let db = snr(&want, &got);
            assert!(db > least, "{db}");
        }
    }

    #[test]
    fn the_fast_chorus_is_the_chorus() {
        let sr = 48_000.0;
        let x = send(240_000);
        let mut slow = Chorus::new(sr);
        let mut fast = FastChorus::new(sr);
        let want: Vec<_> = x.iter().map(|x| slow.run(*x, *x)).collect();
        let got = blocks(&x, |x, l, r| fast.run(x, l, r));
        let db = snr(&want, &got);
        assert!(db > 60.0, "{db}");
    }

    #[test]
    fn the_fast_echo_is_the_echo_through_changes_of_time() {
        let sr = 48_000.0;
        let x = send(480_000);
        let mut slow = Echo::new(sr);
        let mut fast = FastEcho::new(sr);
        let mut want = Vec::new();
        let mut got = Vec::new();
        for (x, secs) in x.chunks(120_000).zip([0.3, 0.71, 0.2, 2.5]) {
            // A glide to a longer time passes over what was heard long before it, which the
            // short ring has let go of: compare from an empty line.
            if secs > 0.4 {
                slow = Echo::new(sr);
                fast = FastEcho::new(sr);
            }
            slow.set(secs, 0.5, 2500.0);
            fast.set(secs, 0.5, 2500.0);
            want.extend(x.iter().map(|x| slow.run(*x, *x)));
            got.extend(blocks(x, |x, l, r| fast.run(x, l, r)));
        }
        let db = snr(&want, &got);
        assert!(db > 90.0, "{db}");
    }

    #[test]
    fn the_fast_limiter_is_the_limiter() {
        let sr = 48_000.0;
        let x: Vec<f32> = send(240_000)
            .iter()
            .enumerate()
            .map(|(i, x)| x * if i / 60_000 % 2 == 0 { 1.0 } else { 6.0 })
            .collect();
        let mut slow = Limiter::new(sr, 0.93);
        let mut fast = FastLimiter::new(sr, 0.93);
        let want: Vec<_> = x.iter().map(|x| slow.run(*x, -*x)).collect();
        let got = blocks(&x, |x, l, r| {
            for ((x, l), r) in x.iter().zip(l.iter_mut()).zip(r.iter_mut()) {
                (*l, *r) = (*x, -*x);
            }
            fast.run(l, r);
        });
        assert_eq!(want, got);
    }

    #[test]
    fn a_tail_never_turns_denormal_and_ends() {
        let sr = 48_000.0;
        let mut fx = FastFx::new(sr);
        fx.space.set_t60(0.5);
        fx.echo.set(0.1, 0.3, 3000.0);
        let small = |x: &f32| *x != 0.0 && x.abs() < f32::MIN_POSITIVE;
        for i in 0..6000 {
            let x = [if i < 20 { 0.5 } else { 0.0 }; BLOCK];
            let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
            fx.echo.run(&x, &mut l, &mut r);
            fx.chorus.run(&x, &mut l, &mut r);
            fx.space.run(&x, 1.0, &mut l, &mut r);
            fx.room.run(&x, 1.0, &mut l, &mut r);
            assert!(!l.iter().chain(&r).any(small), "block {i}");
            assert!(!fx.space.lines.iter().any(|b| b.buf.iter().any(small)));
            assert!(!fx.echo.buf.iter().flatten().any(small));
            if i == 5999 {
                assert!(peak(&l) == 0.0 && peak(&r) == 0.0, "still working");
            }
        }
    }
}
