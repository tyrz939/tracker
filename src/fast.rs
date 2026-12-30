//! The voices as a Pentium III plays them: [`Voice::render_fast`] is [`Voice::render`] in
//! chunks of at most sixteen samples. What moves slowly (filter coefficients, vibrato, slides,
//! LFOs) is worked out once a chunk; what is a sample's own (phases, envelopes) is added up in
//! the same order as the plain renderer does it, so the two stay in step for a whole song and
//! can be subtracted. `docs/p3.md` has every decision and what it costs in decibels.
//!
//! The state is the voice's own, so the sequencer, slurs, steals and releases are one code.

use super::*;
use crate::dsp::{Adsr, Modal, Stage, TABLE_LEN};
use crate::simd::{F32x4, Lane, MAGIC, Table, mix_by, part};
use std::sync::LazyLock;

/// The most samples worked on at once, and how often the slow things move.
pub(crate) const CHUNK: usize = 16;

/// Sixteen samples, on cache lines of their own: a load that crosses from one 32-byte line into
/// the next costs a Pentium III ten clocks more.
#[derive(Clone, Copy)]
#[repr(align(32))]
struct Buf([f32; CHUNK]);

impl Buf {
    const ZERO: Buf = Buf([0.0; CHUNK]);
}

impl std::ops::Deref for Buf {
    type Target = [f32; CHUNK];
    #[inline(always)]
    fn deref(&self) -> &[f32; CHUNK] {
        &self.0
    }
}

impl std::ops::DerefMut for Buf {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut [f32; CHUNK] {
        &mut self.0
    }
}

const SINES: usize = 512;

/// The sine and its slope side by side, one cache line a lookup.
#[repr(align(32))]
struct Sine([[f32; 2]; SINES]);

static SINE: LazyLock<Sine> = LazyLock::new(|| {
    let step = std::f64::consts::TAU / SINES as f64;
    // A tangent sits outside the curve: shrinking it all by a quarter of the worst error
    // halves what is left (6e-6 a half step out, under -100 dB).
    let g = 1.0 - step * step / 16.0;
    Sine(std::array::from_fn(|i| {
        let a = i as f64 * step;
        [(a.sin() * g) as f32, (a.cos() * step * g) as f32]
    }))
});

impl Sine {
    /// `sin(2 pi p)` for `p` in cycles, |p| under 8000: the nearest entry and its tangent.
    #[inline(always)]
    fn at(&self, p: f32) -> f32 {
        let x = p * SINES as f32;
        let m = x + MAGIC;
        let d = x - (m - MAGIC);
        let [s, c] = self.0[(m.to_bits() as usize) & (SINES - 1)];
        s + d * c
    }
}

/// `2^x` for x in +-126, to a few parts in ten million.
#[inline]
pub(crate) fn exp2(x: f32) -> f32 {
    let m = x + MAGIC;
    let f = x - (m - MAGIC);
    let n = (m.to_bits() & 0x7f_ffff) as i32 - 0x40_0000;
    let p = 1.0
        + f * (std::f32::consts::LN_2
            + f * (0.240_226_5
                + f * (0.055_504_11
                    + f * (0.009_618_13 + f * (0.001_333_36 + f * 0.000_154_035)))));
    p * f32::from_bits(((n + 127) << 23) as u32)
}

impl Svf {
    /// [`Svf::set`] at the same Q, with the tangent as a sine over a cosine and one division
    /// for the lot.
    #[inline]
    fn set_fast(&mut self, hz: f32, inv_sr: f32) {
        let x = (hz * inv_sr).clamp(2e-4, 0.45) * std::f32::consts::PI;
        let y = x * x;
        let s = x
            * (1.0
                + y * (-1.0 / 6.0
                    + y * (1.0 / 120.0 + y * (-1.0 / 5040.0 + y * (1.0 / 362_880.0)))));
        let c = 1.0
            + y * (-0.5
                + y * (1.0 / 24.0
                    + y * (-1.0 / 720.0 + y * (1.0 / 40_320.0 - y * (1.0 / 3_628_800.0)))));
        // g = s/c in 1/(1 + g(g + k)), times c^2 over and under.
        let d = 1.0 / (1.0 + s * c * self.k);
        self.a1 = c * c * d;
        self.a2 = s * c * d;
        self.a3 = s * s * d;
    }

    #[inline(always)]
    fn block<const KIND: u8>(&mut self, x: &mut [f32]) {
        let (a1, a2, a3, k) = (self.a1, self.a2, self.a3, self.k);
        let (mut ic1, mut ic2) = (self.ic1, self.ic2);
        for x in x {
            let v3 = *x - ic2;
            let v1 = a1 * ic1 + a2 * v3;
            let v2 = ic2 + a2 * ic1 + a3 * v3;
            ic1 = v1 + v1 - ic1;
            ic2 = v2 + v2 - ic2;
            *x = match KIND {
                0 => v2,
                1 => v1,
                _ => *x - k * v1 - v2,
            };
        }
        self.ic1 = ic1;
        self.ic2 = ic2;
    }

    fn run_block(&mut self, x: &mut [f32], kind: FilterKind) {
        match kind {
            FilterKind::Lp => self.block::<0>(x),
            FilterKind::Bp => self.block::<1>(x),
            FilterKind::Hp => self.block::<2>(x),
        }
    }
}

/// `m`'s bands through a voice's formants, four filters at a time, each at its own gain.
fn vowel(bank: &mut [Svf], rows: &[[f32; 3]], x: &mut [f32]) {
    let mut out = Buf::ZERO;
    for (bank, rows) in bank.chunks_mut(4).zip(rows.chunks(4)) {
        let col = |f: &dyn Fn(usize) -> f32| {
            let v: [f32; 4] = std::array::from_fn(|i| if i < bank.len() { f(i) } else { 0.0 });
            F32x4::load(&v)
        };
        let a1 = col(&|i| bank[i].a1);
        let a2 = col(&|i| bank[i].a2);
        let a3 = col(&|i| bank[i].a3);
        // A band's peak gain is its q: take it back out, so `gain` is the formant's own.
        let g = col(&|i| rows[i][2] / rows[i][1]);
        let mut ic1 = col(&|i| bank[i].ic1);
        let mut ic2 = col(&|i| bank[i].ic2);
        for (x, o) in x.iter().zip(out.iter_mut()) {
            let v3 = F32x4::splat(*x) - ic2;
            let v1 = a1 * ic1 + a2 * v3;
            let v2 = ic2 + a2 * ic1 + a3 * v3;
            ic1 = v1 + v1 - ic1;
            ic2 = v2 + v2 - ic2;
            *o += (v1 * g).sum();
        }
        let (mut s1, mut s2) = ([0.0; 4], [0.0; 4]);
        ic1.store(&mut s1);
        ic2.store(&mut s2);
        for (i, f) in bank.iter_mut().enumerate() {
            f.ic1 = s1[i];
            f.ic2 = s2[i];
        }
    }
    let n = x.len();
    x.copy_from_slice(&out[..n]);
}

impl Adsr {
    /// Fills `out` with the envelope and says how many of its samples sound: fewer than all of
    /// them when it ends in there.
    #[inline]
    fn block(&mut self, out: &mut [f32]) -> usize {
        let mut i = 0;
        while i < out.len() {
            match self.stage {
                Stage::Attack => {
                    // At its own pace: an attack is short, and its curve is what a strike is.
                    let (mut ramp, step) = (self.ramp, self.attack_step);
                    for o in &mut out[i..] {
                        ramp += step;
                        if ramp >= 1.0 {
                            ramp = 1.0;
                            self.stage = Stage::Decay;
                        }
                        *o = ramp * ramp * (3.0 - 2.0 * ramp);
                        i += 1;
                        if self.stage != Stage::Attack {
                            break;
                        }
                    }
                    self.ramp = ramp;
                    self.level = out[i - 1];
                }
                Stage::Decay | Stage::Release => {
                    let (floor, coef) = if self.stage == Stage::Decay {
                        (self.sustain, self.decay)
                    } else {
                        (0.0, self.release)
                    };
                    let mut x = self.level - floor;
                    if x == 0.0 && floor > 0.0 {
                        out[i..].fill(floor);
                        return out.len();
                    }
                    for o in &mut out[i..] {
                        x *= coef;
                        *o = floor + x;
                    }
                    self.level = floor + x;
                    if floor == 0.0 && x < 1e-4 {
                        // It ends in this chunk: find where.
                        let live = out[i..].iter().take_while(|x| **x >= 1e-4).count();
                        self.level = 0.0;
                        self.stage = Stage::Done;
                        out[i + live..].fill(0.0);
                        return i + live;
                    }
                    return out.len();
                }
                Stage::Done => {
                    self.level = 0.0;
                    out[i..].fill(0.0);
                    return i;
                }
            }
        }
        out.len()
    }
}

impl Pluck {
    #[inline]
    fn block(&mut self, out: &mut [f32]) {
        let mut done = 0;
        while done < out.len() {
            let n = (out.len() - done).min(self.buf.len() - self.idx);
            let (mut last, mut ap_x, mut ap_y) = (self.last, self.ap_x, self.ap_y);
            let (c, g) = (self.c, self.g);
            for (b, o) in self.buf[self.idx..self.idx + n]
                .iter_mut()
                .zip(&mut out[done..done + n])
            {
                let x = *b;
                let avg = 0.5 * (x + last);
                last = x;
                ap_y = c * (avg - ap_y) + ap_x;
                ap_x = avg;
                *b = ap_y * g;
                *o = x;
            }
            (self.last, self.ap_x, self.ap_y) = (last, ap_x, ap_y);
            self.idx += n;
            if self.idx == self.buf.len() {
                self.idx = 0;
            }
            done += n;
        }
    }
}

impl Modal {
    /// The modes four at a time. One that has fallen 100 dB under a full-scale sine is let go.
    fn block(&mut self, out: &mut [f32]) {
        const GONE: f32 = 1e-5;
        self.modes
            .retain(|m| m.amp * m.amp * (m.re * m.re + m.im * m.im) > GONE * GONE);
        for four in self.modes.chunks_mut(4) {
            let mut a = [[0.0f32; 4]; 4];
            for (i, m) in four.iter().enumerate() {
                // The level goes into the phasor, once a chunk, and out of the inner loop.
                a[0][i] = m.re * m.amp;
                a[1][i] = m.im * m.amp;
                a[2][i] = m.cr;
                a[3][i] = m.ci;
            }
            let [mut re, mut im, cr, ci] = a.map(|x| F32x4::load(&x));
            for o in out.iter_mut() {
                let r = re * cr - im * ci;
                im = re * ci + im * cr;
                re = r;
                *o += im.sum();
            }
            re.store(&mut a[0]);
            im.store(&mut a[1]);
            for (i, m) in four.iter_mut().enumerate() {
                m.re = a[0][i];
                m.im = a[1][i];
                m.amp = 1.0;
            }
        }
    }
}

impl Pink {
    #[inline(always)]
    fn fast(&mut self, white: f32) -> f32 {
        self.run(white)
    }
}

impl DxVoice {
    /// A chunk of the operators, one operator at a time from the top of the stack down.
    /// `mono`: every carrier sits where the first does, and only `l` is filled, unpanned.
    fn block(&mut self, sine: &Sine, bend: f32, mono: bool, l: &mut [f32], r: &mut [f32]) {
        const INV_TAU: f32 = 1.0 / std::f32::consts::TAU;
        let n = l.len();
        let mut pm = [Buf::ZERO; crate::dx::MAX_OPS];
        let mut env = Buf::ZERO;
        let mut out = Buf::ZERO;
        let mut fed = 0u32;
        for k in (0..self.n).rev() {
            if self.env[k].done() || self.level[k] == 0.0 {
                // Silent for good. (Its phase no longer matters to anyone.)
                if !self.env[k].done() {
                    self.env[k].block(&mut env[..n]);
                }
                continue;
            }
            self.env[k].block(&mut env[..n]);
            // Whole turns a sample are none.
            let step = wrap_any(self.step[k] * if self.fixed[k] { 1.0 } else { bend });
            let mut p = self.phase[k];
            let level = self.level[k];
            let fb = self.fb[k] * 0.5 * INV_TAU;
            let heard = fed & (1 << k) != 0;
            if fb > 0.0 {
                let [mut a, mut b] = self.last[k];
                for i in 0..n {
                    p = (p + step).wrap();
                    let s = sine.at(p + pm[k][i] * INV_TAU + (a + b) * fb) * env[i];
                    b = a;
                    a = s;
                    out[i] = s * level;
                }
                self.last[k] = [a, b];
            } else if heard {
                for i in 0..n {
                    p = (p + step).wrap();
                    out[i] = sine.at(p + pm[k][i] * INV_TAU) * env[i] * level;
                }
            } else {
                for i in 0..n {
                    p = (p + step).wrap();
                    out[i] = sine.at(p) * env[i] * level;
                }
            }
            self.phase[k] = p;
            if self.to[k] >= 0 {
                let to = self.to[k] as usize;
                fed |= 1 << to;
                for (y, x) in pm[to][..n].iter_mut().zip(&out[..n]) {
                    *y += x;
                }
            } else if mono {
                for (y, x) in l.iter_mut().zip(&out[..n]) {
                    *y += x;
                }
            } else {
                let (gl, gr) = self.pans[k];
                for i in 0..n {
                    l[i] += out[i] * gl;
                    r[i] += out[i] * gr;
                }
            }
        }
    }

    /// Where every carrier sits, if it is one place.
    fn place(&self) -> Option<(f32, f32)> {
        let mut at = (0..self.n)
            .filter(|&k| self.to[k] < 0)
            .map(|k| self.pans[k]);
        let first = at.next()?;
        at.all(|p| p == first).then_some(first)
    }
}

/// How far back the half-band filter reads into the first and the second of each pair of
/// oversampled samples.
const HIST: usize = 11;
const HIST_A: usize = 5;

/// One side of the oversampled signal, its two phases apart, after what the filter still needs
/// of the last chunk.
#[repr(C, align(32))]
struct Over {
    a: [f32; CHUNK + HIST_A],
    b: [f32; CHUNK + HIST],
}

impl Over {
    const ZERO: Over = Over {
        a: [0.0; CHUNK + HIST_A],
        b: [0.0; CHUNK + HIST],
    };

    #[inline]
    fn open(&mut self, h: &crate::va::Halfband) {
        self.a[..HIST_A].copy_from_slice(&h.buf[..HIST_A]);
        self.b[..HIST].copy_from_slice(&h.buf[HIST_A..HIST_A + HIST]);
    }

    /// Down to the sample rate: every other tap is zero, so the first phase only meets the
    /// centre tap and the second only the six pairs beside it. Four outputs at a time (a chunk
    /// that is not whole works a few too many, unread).
    #[inline]
    fn close(&self, h: &mut crate::va::Halfband, out: &mut [f32]) {
        let n = out.len();
        let centre = F32x4::splat(h.centre);
        let mut i = 0;
        while i < n {
            let mut s = F32x4::load(&self.a[i..]) * centre;
            for (j, t) in h.taps.iter().enumerate() {
                let near = F32x4::load(&self.b[HIST + i - 5 + j..]);
                let far = F32x4::load(&self.b[HIST + i - 6 - j..]);
                s += (near + far) * F32x4::splat(*t);
            }
            if let Some(out) = out.get_mut(i..i + 4) {
                s.store(out);
            } else {
                let mut last = [0.0; 4];
                s.store(&mut last);
                out[i..].copy_from_slice(&last[..n - i]);
            }
            i += 4;
        }
        h.buf[..HIST_A].copy_from_slice(&self.a[n..n + HIST_A]);
        h.buf[HIST_A..HIST_A + HIST].copy_from_slice(&self.b[n..n + HIST]);
    }
}

/// `max(0, x)^2`: half a polyBLEP, the part on one side of an edge.
#[inline(always)]
fn corner<V: Lane>(x: V) -> V {
    let x = x.max(V::splat(0.0));
    x * x
}

/// A polyBLEP saw at `p` with no branch: `inv` is one over the step.
#[inline(always)]
fn saw<V: Lane>(p: V, inv: V) -> V {
    let one = V::splat(1.0);
    let x = p * inv;
    p + p - one + corner(one - x) - corner(x + one - inv)
}

/// The oscillators of a VA note that share a shape, side by side: each unison voice, then each
/// one's second oscillator, four to a register (or one, when there is one).
#[repr(C, align(32))]
struct Lanes {
    p: [f32; 16],
    step: [f32; 16],
    inv: [f32; 16],
    l: [f32; 16],
    r: [f32; 16],
    n: usize,
}

impl Lanes {
    const ZERO: Lanes = Lanes {
        n: 0,
        p: [0.0; 16],
        step: [0.0; 16],
        inv: [0.0; 16],
        l: [0.0; 16],
        r: [0.0; 16],
    };

    fn set(&mut self, k: usize, p: f32, step: f32, pan: (f32, f32)) {
        self.p[k] = p;
        self.step[k] = step;
        self.inv[k] = 1.0 / step;
        (self.l[k], self.r[k]) = pan;
    }

    /// Fills `over` with `n` samples of the first `self.n` lanes.
    fn run(&mut self, wave: Wave, width: (f32, f32), n: usize, over: &mut [Over; 2]) {
        // Lanes to spare are silent.
        for k in self.n..self.n.next_multiple_of(4) {
            self.set(k, 0.0, 0.25, (0.0, 0.0));
        }
        match self.n.div_ceil(4) {
            1 => self.of::<1>(wave, width, n, over),
            2 => self.of::<2>(wave, width, n, over),
            3 => self.of::<3>(wave, width, n, over),
            _ => self.of::<4>(wave, width, n, over),
        }
    }

    /// [`Lanes::run`] for `G` registers.
    #[inline(always)]
    fn of<const G: usize>(
        &mut self,
        wave: Wave,
        width: (f32, f32),
        n: usize,
        over: &mut [Over; 2],
    ) {
        match wave {
            Wave::Saw => self.shape::<G>(n, over, width, |p, inv, _| saw(p, inv)),
            // A pulse is a saw less itself a width later.
            Wave::Pulse => self.shape::<G>(n, over, width, |p, inv, q| {
                saw((p + q).wrap(), inv) - saw(p, inv)
            }),
            _ => self.shape::<G>(n, over, width, |p, _, _| {
                let a = (p - F32x4::splat(0.5)).abs();
                a + a + a + a - F32x4::splat(1.0)
            }),
        }
    }

    #[inline(always)]
    fn shape<const G: usize>(
        &mut self,
        n: usize,
        over: &mut [Over; 2],
        width: (f32, f32),
        f: impl Fn(F32x4, F32x4, F32x4) -> F32x4,
    ) {
        let zero = F32x4::splat(0.0);
        let col =
            |x: &[f32; 16]| -> [F32x4; G] { std::array::from_fn(|g| F32x4::load(&x[4 * g..])) };
        let (step, inv, gl, gr) = (col(&self.step), col(&self.inv), col(&self.l), col(&self.r));
        let mut ps = col(&self.p);
        let mut q = 1.0 - width.0;
        let [l, r] = over;
        let (la, lb) = (&mut l.a[HIST_A..], &mut l.b[HIST..]);
        let (ra, rb) = (&mut r.a[HIST_A..], &mut r.b[HIST..]);
        for (((la, lb), ra), rb) in la.iter_mut().zip(lb).zip(ra).zip(rb).take(n) {
            q -= width.1;
            let qv = F32x4::splat(q);
            // Every register's lanes gather before they are added up, and the four sums (two
            // sides at two times) share one adding up.
            let (mut al, mut ar, mut bl, mut br) = (zero, zero, zero, zero);
            for g in 0..G {
                let p = (ps[g] + step[g]).wrap();
                let a = f(p, inv[g], qv);
                al += a * gl[g];
                ar += a * gr[g];
                let p = (p + step[g]).wrap();
                let b = f(p, inv[g], qv);
                bl += b * gl[g];
                br += b * gr[g];
                ps[g] = p;
            }
            let mut s = [0.0f32; 4];
            F32x4::sums(al, ar, bl, br).store(&mut s);
            [*la, *ra, *lb, *rb] = s;
        }
        for (g, p) in ps.iter().enumerate() {
            p.store(&mut self.p[4 * g..]);
        }
    }

    /// One oscillator, one side, no register.
    #[inline(always)]
    fn solo(&mut self, wave: Wave, width: (f32, f32), n: usize, over: &mut Over) {
        let (mut p, step, inv, gl) = (self.p[0], self.step[0], self.inv[0], self.l[0]);
        let mut q = 1.0 - width.0;
        for i in 0..n {
            q -= width.1;
            let mut two = [0.0; 2];
            for x in &mut two {
                p = (p + step).wrap();
                *x = match wave {
                    Wave::Saw => saw(p, inv),
                    Wave::Pulse => saw((p + q).wrap(), inv) - saw(p, inv),
                    _ => 4.0 * (p - 0.5).abs() - 1.0,
                } * gl;
            }
            over.a[HIST_A + i] = two[0];
            over.b[HIST + i] = two[1];
        }
        self.p[0] = p;
    }
}

/// Room to work in, kept off the stack so nothing is cleared or copied that need not be.
struct Desk {
    lanes: Lanes,
    over: [Over; 2],
}

impl VaVoice {
    /// A chunk of the note. `width` is the pulse's width before the chunk and what it moves by
    /// a sample. `mono`: only `l`, unpanned.
    #[allow(clippy::too_many_arguments)]
    fn block(
        &mut self,
        desk: &mut Desk,
        dt: f32,
        width: (f32, f32),
        slave: f32,
        mono: bool,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let n = l.len();
        let d = (dt * 0.5).min(0.24);
        let Desk { lanes, over } = desk;
        over[0].open(&self.down[0]);
        if !mono {
            over[1].open(&self.down[1]);
        }
        let place = |u: usize| if mono { (1.0, 0.0) } else { self.pans[u] };
        if self.wave == Wave::Sync {
            for o in over.iter_mut() {
                o.a[HIST_A..].fill(0.0);
                o.b[HIST..].fill(0.0);
            }
            for u in 0..self.n {
                let du = d * self.ratios[u];
                let sync = Sync::new(du, (du * slave).min(0.45));
                let (gl, gr) = place(u);
                let (mut pm, mut ps) = (self.ph[u], self.ph2[u]);
                let [ol, or] = &mut *over;
                for i in 0..n {
                    let a = sync.tick(&mut pm, &mut ps);
                    let b = sync.tick(&mut pm, &mut ps);
                    ol.a[HIST_A + i] += a * gl;
                    ol.b[HIST + i] += b * gl;
                    if !mono {
                        or.a[HIST_A + i] += a * gr;
                        or.b[HIST + i] += b * gr;
                    }
                }
                self.ph[u] = pm;
                self.ph2[u] = ps;
            }
        } else {
            let second = self.osc2.1 > 0.0;
            lanes.n = if second { 2 * self.n } else { self.n };
            for u in 0..self.n {
                let (du, (gl, gr)) = (d * self.ratios[u], place(u));
                lanes.set(u, self.ph[u], du, (gl, gr));
                if second {
                    let g = self.osc2.1;
                    let d2 = (du * self.osc2.0).min(0.45);
                    lanes.set(self.n + u, self.ph2[u], d2, (gl * g, gr * g));
                }
            }
            if lanes.n == 1 && mono {
                lanes.solo(self.wave, width, n, &mut over[0]);
            } else {
                lanes.run(self.wave, width, n, over);
            }
            self.ph[..self.n].copy_from_slice(&lanes.p[..self.n]);
            if second {
                self.ph2[..self.n].copy_from_slice(&lanes.p[self.n..2 * self.n]);
            }
        }
        if self.sub > 0.0 {
            // The sub sits where the first voice does, and is as loud as one voice.
            let (gl, gr) = place(self.n / 2);
            let g = self.sub * 0.7 * (self.n as f32).sqrt();
            let (step, inv) = (d * 0.5, 2.0 / d);
            let mut p = self.sub_ph;
            let [ol, or] = &mut *over;
            for i in 0..n {
                let mut tick = || {
                    p = (p + step).wrap();
                    (saw((p + 0.5).wrap(), inv) - saw(p, inv)) * g
                };
                let (a, b) = (tick(), tick());
                ol.a[HIST_A + i] += a * gl;
                ol.b[HIST + i] += b * gl;
                if !mono {
                    or.a[HIST_A + i] += a * gr;
                    or.b[HIST + i] += b * gr;
                }
            }
            self.sub_ph = p;
        }
        over[0].close(&mut self.down[0], l);
        if !mono {
            over[1].close(&mut self.down[1], r);
        }
        if self.noise > 0.0 {
            let g = self.noise * 1.4;
            let (gl, gr) = place(0);
            for i in 0..n {
                let x = self.rng.bi() * g;
                l[i] += x * gl;
                r[i] += x * gr;
            }
        }
        let norm = self.norm;
        for (x, st) in [l, r]
            .into_iter()
            .zip(&mut self.dc)
            .take(if mono { 1 } else { 2 })
        {
            let (mut x1, mut y1) = *st;
            for x in x.iter_mut() {
                y1 = *x - x1 + self.dc_r * y1;
                x1 = *x;
                *x = y1 * norm;
            }
            *st = (x1, y1);
        }
    }
}

/// [`crate::va::sync_saw`] at fixed steps: the same corrections, but it divides only beside an
/// edge, where there is something to correct.
struct Sync {
    dm: f32,
    ds: f32,
    /// One over each.
    im: f32,
    is: f32,
}

impl Sync {
    fn new(dm: f32, ds: f32) -> Sync {
        Sync {
            dm,
            ds,
            im: 1.0 / dm,
            is: 1.0 / ds,
        }
    }

    #[inline(always)]
    fn tick(&self, pm: &mut f32, ps: &mut f32) -> f32 {
        let (dm, ds) = (self.dm, self.ds);
        *pm += dm;
        let mut c = 0.0;
        if *pm >= 1.0 {
            *pm -= 1.0;
            let since = Lane::min(*pm * self.im, 1.0);
            let at = *ps + ds * (1.0 - since);
            let fell = at - at as i32 as f32;
            *ps = ds * since;
            c = fell * (1.0 - since) * (1.0 - since);
            if at >= 1.0 {
                let own = since + (at - 1.0) * self.is;
                if own < 1.0 {
                    c += (1.0 - own) * (1.0 - own);
                }
            }
        } else {
            *ps += ds;
            if *ps >= 1.0 {
                *ps -= 1.0;
                c = corner(1.0 - *ps * self.is);
            }
            let to_reset = 1.0 - *pm;
            let to_wrap = 1.0 - *ps;
            if to_reset <= dm {
                let until = to_reset * self.im;
                let at = *ps + ds * until;
                if at >= 1.0 {
                    let w = 1.0 - to_wrap * self.is;
                    c -= w * w;
                }
                let fell = at - at as i32 as f32;
                c -= fell * (1.0 - until) * (1.0 - until);
            } else if to_wrap <= ds {
                c -= corner(1.0 - to_wrap * self.is);
            }
        }
        *ps + *ps - 1.0 + c
    }
}

/// A table note's unison voices.
#[repr(C, align(32))]
struct Unison {
    p: [f32; 8],
    step: [f32; 8],
    l: [f32; 8],
    r: [f32; 8],
    n: usize,
}

impl Unison {
    /// Four to a register, `G` registers, into pairs of left and right, two samples at a time.
    #[inline(always)]
    fn wide<const PULSE: bool, const G: usize>(
        &mut self,
        t: &Table,
        width: (f32, f32),
        out: &mut [f32],
    ) {
        let zero = F32x4::splat(0.0);
        let col =
            |x: &[f32; 8]| -> [F32x4; G] { std::array::from_fn(|g| F32x4::load(&x[4 * g..])) };
        let (step, gl, gr) = (col(&self.step), col(&self.l), col(&self.r));
        let mut ps = col(&self.p);
        let mut w = width.0;
        for out in out.chunks_exact_mut(4) {
            let mut s = [zero; 4];
            for s in s.chunks_exact_mut(2) {
                w += width.1;
                for g in 0..G {
                    let p = (ps[g] + step[g]).wrap();
                    ps[g] = p;
                    let mut x = F32x4::read(t, p);
                    if PULSE {
                        let q = (p + F32x4::splat(w)).wrap();
                        x = (x - F32x4::read(t, q)) * F32x4::splat(0.5);
                    }
                    s[0] += x * gl[g];
                    s[1] += x * gr[g];
                }
            }
            F32x4::sums(s[0], s[1], s[2], s[3]).store(out);
        }
        for (g, p) in ps.iter().enumerate() {
            p.store(&mut self.p[4 * g..]);
        }
    }

    fn pairs(&mut self, pulse: bool, t: &Table, width: (f32, f32), out: &mut [f32]) {
        match (pulse, self.n > 4) {
            (false, false) => self.wide::<false, 1>(t, width, out),
            (false, true) => self.wide::<false, 2>(t, width, out),
            (true, false) => self.wide::<true, 1>(t, width, out),
            (true, true) => self.wide::<true, 2>(t, width, out),
        }
    }

    /// One after another, all in one place.
    #[inline(always)]
    fn solo<const PULSE: bool>(&mut self, t: &Table, width: (f32, f32), out: &mut [f32]) {
        for u in 0..self.n {
            let (mut p, step, g) = (self.p[u], self.step[u], self.l[u]);
            let mut w = width.0;
            for o in out.iter_mut() {
                p = (p + step).wrap();
                let mut x = <f32 as Lane>::read(t, p);
                if PULSE {
                    w += width.1;
                    x = (x - <f32 as Lane>::read(t, (p + w).wrap())) * 0.5;
                }
                *o += x * g;
            }
            self.p[u] = p;
        }
    }
}

/// Where voices of one track gather before the track is sent anywhere: a note adds itself in
/// once, and the pans, the sends and the song's gain are paid once a track instead.
#[repr(C, align(32))]
pub struct Bus {
    pub m: [f32; crate::engine::BLOCK],
    pub l: [f32; crate::engine::BLOCK],
    pub r: [f32; crate::engine::BLOCK],
    /// Which track, instrument and place it is for.
    pub key: (u16, usize, [u32; 2]),
    pub inst: usize,
    /// Where `m` goes.
    pub pan: (f32, f32),
    /// Whether anything is in `m`, and in `l` and `r`.
    pub mono: bool,
    pub wide: bool,
}

impl Bus {
    fn new() -> Bus {
        const N: usize = crate::engine::BLOCK;
        Bus {
            key: (0, 0, [0; 2]),
            inst: 0,
            pan: (0.0, 0.0),
            m: [0.0; N],
            l: [0.0; N],
            r: [0.0; N],
            mono: false,
            wide: false,
        }
    }
}

/// The buses in use this block, and the ones waiting.
pub struct Buses {
    all: Vec<Bus>,
    used: usize,
}

/// More buses than a song fills: a voice has at most one, and a player holds some 64.
const BUSES: usize = 64;

impl Default for Buses {
    /// Room for them all is asked for here, so that no note does on the audio thread. (What is
    /// not used is not touched.)
    fn default() -> Buses {
        Buses {
            all: Vec::with_capacity(BUSES),
            used: 0,
        }
    }
}

impl Buses {
    pub fn clear(&mut self) {
        self.used = 0;
    }

    pub fn used(&self) -> &[Bus] {
        &self.all[..self.used]
    }

    fn at(&mut self, track: u16, inst: usize, pan: (f32, f32)) -> &mut Bus {
        let key = (track, inst, [pan.0.to_bits(), pan.1.to_bits()]);
        let i = match self.all[..self.used].iter().position(|b| b.key == key) {
            Some(i) => i,
            None => {
                if self.used == self.all.len() {
                    self.all.push(Bus::new());
                }
                let b = &mut self.all[self.used];
                b.key = key;
                b.inst = inst;
                b.pan = pan;
                b.mono = false;
                b.wide = false;
                self.used += 1;
                self.used - 1
            }
        };
        &mut self.all[i]
    }
}

/// What every fast voice needs to hand.
pub struct Kit {
    sine: &'static Sine,
    desk: Box<Desk>,
    /// Dry pair, then the sends, for the voices the fast path leaves to the plain one.
    slow: [Vec<f32>; 8],
    /// Whether anything is in there.
    pub slow_used: bool,
}

impl Default for Kit {
    fn default() -> Kit {
        Kit {
            sine: &SINE,
            desk: Box::new(Desk {
                lanes: Lanes::ZERO,
                over: [Over::ZERO; 2],
            }),
            slow: std::array::from_fn(|_| vec![0.0; crate::engine::BLOCK]),
            slow_used: false,
        }
    }
}

impl Kit {
    /// What the plain voices left, taken out: the next block starts empty.
    pub fn take_slow(&mut self, n: usize, mut f: impl FnMut(&[Vec<f32>; 8])) {
        if self.slow_used {
            f(&self.slow);
            for b in &mut self.slow {
                b[..n].fill(0.0);
            }
            self.slow_used = false;
        }
    }
}

const SAME: f32 = 1e-6;

impl Voice {
    /// Whether the fast path knows everything this voice does. The rest is orchestral.
    fn plain_only(&self) -> bool {
        self.sample.is_some()
            || !self.body.is_empty()
            || self.air.is_some()
            || self.dry < 1.0
            || matches!(self.osc, Osc::Ens(_) | Osc::Sample)
    }

    /// Adds `n` samples of the voice into its track's bus.
    pub fn render_fast(
        &mut self,
        prep: &Prepared,
        sr: f32,
        n: usize,
        kit: &mut Kit,
        buses: &mut Buses,
    ) {
        if self.plain_only() {
            kit.slow_used = true;
            let outs = kit.slow.each_mut().map(|b| &mut b[..n]);
            self.render(prep, sr, outs);
            return;
        }
        let i = &prep.inst;
        let sine = kit.sine;
        let mut k = 0;
        if self.delay > 0 {
            k = (self.delay as usize).min(n);
            self.delay -= k as u32;
            if k == n {
                return;
            }
        }
        let inv_sr = 1.0 / sr;

        // Everything in one place in the stereo field is worked out once and panned at the end.
        // What is not linear in that place (a filter treats the middle and the sides apart)
        // only allows it in the very middle.
        let bare = i.filter.is_none() && i.formants.is_empty() && i.breath <= 0.0;
        let one_place = |p: (f32, f32)| bare || (p.0 - p.1).abs() < SAME;
        let pan = match &self.osc {
            Osc::Table { n, pans, .. }
                if one_place(pans[0]) && pans[..*n].iter().all(|p| *p == pans[0]) =>
            {
                Some(pans[0])
            }
            Osc::Va { osc, .. } if !osc.stereo && one_place(osc.pans[0]) => Some(osc.pans[0]),
            Osc::Dx(d) => d.place().filter(|p| one_place(*p)),
            Osc::Table { .. } | Osc::Va { .. } => None,
            _ => Some((self.gl, self.gr)),
        };
        let mono = pan.is_some();
        let bus = buses.at(self.track, self.inst, pan.unwrap_or((0.0, 0.0)));

        let table_hz = if self.pitch != 1.0 || self.slide_to != 1.0 {
            self.hz * self.slide_to.max(self.pitch)
        } else {
            self.hz
        };
        let table: Option<&Table> = prep
            .tables
            .as_ref()
            .and_then(|t| t.for_hz(table_hz, sr).first_chunk::<{ TABLE_LEN + 1 }>());
        let vib_rate = i.vibrato[0] * inv_sr;
        let vib_depth = i.vibrato[1];
        let vib_delay = (i.vibrato[2] * 0.001 * sr) as u32;
        let lfo = i.filter.map_or([0.0, 0.0], |f| f.lfo);
        // Pitch that moves is held for eight samples, not sixteen.
        let hold = if vib_depth > 0.0 || self.fx.is_some() {
            8
        } else {
            CHUNK as u32
        };

        while k < n {
            if self.gate == Some(0) {
                self.release();
            }
            let mut m = (hold - self.t % hold).min((n - k) as u32);
            if let Some(g) = self.gate {
                m = m.min(g);
            }
            if self.slide_t < self.slide_len {
                m = m
                    .min(8 - self.slide_t % 8)
                    .min(self.slide_len - self.slide_t);
            }
            if vib_depth > 0.0 && self.t <= vib_delay {
                m = m.min(vib_delay + 1 - self.t);
            }
            if let Some(g) = &mut self.gate {
                *g -= m;
            }
            let mut env = Buf::ZERO;
            let live = self.env.block(&mut env[..m as usize]);
            if live == 0 {
                break;
            }
            let t = self.t;
            let mut gain = Buf::ZERO;
            for (g, e) in gain[..live].iter_mut().zip(env.iter()) {
                *g = e * self.amp;
            }

            // The expression curve, a straight line from one sixteenth sample to the next.
            let mut dyn_oct = 0.0;
            if self.curve.n > 0 {
                if t.is_multiple_of(16) {
                    let x = self.curve.eval(t.saturating_sub(self.curve_t0));
                    if x != self.x || self.xg_step != 0.0 {
                        self.x = x;
                        self.xg_target = x.max(0.0).powf(1.4);
                        self.xg_step = (self.xg_target - self.xg) / 16.0;
                    }
                }
                if self.xg_step == 0.0 {
                    for g in &mut gain[..live] {
                        *g *= self.xg;
                    }
                } else {
                    for g in &mut gain[..live] {
                        self.xg = (self.xg + self.xg_step).max(0.0);
                        *g *= self.xg;
                    }
                }
                if i.dynamics != 0.0 {
                    dyn_oct = i.dynamics * self.x.max(0.05).log2();
                }
            }

            // The pitch, held over the chunk at what it is in its middle.
            let mut hz = self.hz;
            if self.slide_t < self.slide_len {
                if self.slide_t.is_multiple_of(8) {
                    let u = (self.slide_t as f32 / self.slide_len as f32).min(1.0);
                    self.pitch = self.slide_from * (self.slide_to / self.slide_from).powf(u);
                }
                self.slide_t += m;
                if self.slide_t >= self.slide_len {
                    self.pitch = self.slide_to;
                }
            }
            if self.pitch != 1.0 {
                hz *= self.pitch;
            }
            if vib_depth > 0.0 && t > vib_delay {
                let mid = 0.5 * (m - 1) as f32;
                let depth = vib_depth * (((t - vib_delay) as f32 + mid) / (0.3 * sr)).min(1.0);
                // The plain voice adds the rate to a phase that never wraps, sample by sample, and
                // some seconds in, that rounds to a rate up to a percent off. What it really adds
                // is taken here, or the two would drift apart.
                let step = (self.vib_phase + vib_rate) - self.vib_phase;
                let p = self.vib_phase + step * (mid + 1.0);
                self.vib_phase += step * m as f32;
                hz *= exp2(depth * sine.at(p) * (1.0 / 12.0));
            }
            if let Some(fx) = &self.fx {
                if t.is_multiple_of(8) {
                    let mut semis = 0.0;
                    if t < fx.glide_len {
                        semis += fx.glide * (1.0 - t as f32 / fx.glide_len as f32);
                    }
                    if let Some(note) = t.checked_div(fx.arp_len) {
                        semis += fx.arp[(note % 3) as usize];
                    }
                    if fx.vib_depth > 0.0 {
                        self.fx_vib += fx.vib_rate * 8.0 * inv_sr;
                        wrap(&mut self.fx_vib);
                        let ease = (t as f32 / (0.12 * sr)).min(1.0);
                        semis += fx.vib_depth * ease * sine.at(self.fx_vib);
                    }
                    self.bend = if semis == 0.0 {
                        1.0
                    } else {
                        exp2(semis * (1.0 / 12.0))
                    };
                }
                hz *= self.bend;
            }
            let dt = hz * inv_sr;

            let (mut lb, mut rb) = (Buf::ZERO, Buf::ZERO);
            let (l, r) = (&mut lb.0[..live], &mut rb.0[..live]);
            match &mut self.osc {
                Osc::Sample | Osc::Ens(_) => {}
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
                    const INV_TAU: f32 = 1.0 / std::f32::consts::TAU;
                    let scale = INV_TAU
                        * if dyn_oct != 0.0 {
                            exp2(0.5 * dyn_oct)
                        } else {
                            1.0
                        };
                    let (dt, d1, d2) = (
                        wrap_any(dt),
                        wrap_any(dt * i.ratio),
                        wrap_any(dt * i.mod2[0]),
                    );
                    let feed = i.feedback;
                    let mut x = *i1 - *i1_floor;
                    let (mut c, mut m1, mut p1, mut p2, mut a2) = (*pc, *fb, *pm, *pm2, *i2);
                    if a2 > 1e-4 {
                        for l in l.iter_mut() {
                            p1 += d1;
                            m1 = sine.at(p1 + m1 * feed);
                            p1 = p1.wrap();
                            p2 += d2;
                            let two = sine.at(p2) * a2 * INV_TAU;
                            p2 = p2.wrap();
                            c += dt;
                            *l = sine.at(c + m1 * (*i1_floor + x) * scale + two);
                            c = c.wrap();
                            x *= *i1_coef;
                            a2 *= *i2_coef;
                        }
                    } else {
                        for l in l.iter_mut() {
                            p1 += d1;
                            m1 = sine.at(p1 + m1 * feed);
                            p1 = p1.wrap();
                            c += dt;
                            *l = sine.at(c + m1 * (*i1_floor + x) * scale);
                            c = c.wrap();
                            x *= *i1_coef;
                        }
                    }
                    (*pc, *fb, *pm, *pm2, *i2) = (c, m1, p1, p2, a2);
                    *i1 = *i1_floor + x;
                }
                Osc::Table {
                    phases,
                    ratios,
                    pans,
                    n: voices,
                    breath,
                    pink,
                    formants,
                } => {
                    if let Some(table) = table {
                        let v = *voices;
                        let norm = 1.0 / (v as f32).sqrt();
                        let mut set = Unison {
                            p: [0.0; 8],
                            step: [0.0; 8],
                            l: [0.0; 8],
                            r: [0.0; 8],
                            n: v,
                        };
                        for u in 0..v {
                            set.p[u] = phases[u];
                            set.step[u] = dt * ratios[u];
                            set.l[u] = if mono { norm } else { pans[u].0 * norm };
                            set.r[u] = pans[u].1 * norm;
                        }
                        // A pulse: the table less itself a width later.
                        let width = if i.pw > 0.0 {
                            sweep(sine, &mut self.pwm_phase, i.pwm[0] * inv_sr, live, |s| {
                                (i.pw + i.pwm[1] * s).clamp(0.03, 0.97)
                            })
                        } else {
                            (0.0, 0.0)
                        };
                        if mono {
                            if i.pw > 0.0 {
                                set.solo::<true>(table, width, &mut l[..live]);
                            } else {
                                set.solo::<false>(table, width, &mut l[..live]);
                            }
                        } else {
                            // By twos: an odd chunk works one sample too many, and its phases
                            // are put back by hand.
                            let mut pairs = [0.0f32; 2 * CHUNK];
                            let even = live & !1;
                            let whole = &mut pairs[..2 * even];
                            set.pairs(i.pw > 0.0, table, width, whole);
                            if even < live {
                                let keep = set.p;
                                let mut last = [0.0; 4];
                                let at = width.0 + width.1 * even as f32;
                                set.pairs(i.pw > 0.0, table, (at, width.1), &mut last);
                                for u in 0..v {
                                    set.p[u] = (keep[u] + set.step[u]).wrap();
                                }
                                pairs[2 * even] = last[0];
                                pairs[2 * even + 1] = last[1];
                            }
                            part(&pairs, &mut l[..live], &mut r[..live]);
                        }
                        phases.copy_from_slice(&set.p[..UNISON]);
                    }
                    if i.breath > 0.0 {
                        // Panned to one place, the breath still sits in the middle.
                        let g = i.breath * 4.0 / pan.map_or(1.0, |p| p.0);
                        for i in 0..live {
                            let b = breath.tick(pink.fast(self.rng.bi())).1 * g;
                            l[i] += b;
                            r[i] += b;
                        }
                    }
                    if !formants.is_empty() {
                        speak(formants, &i.formants, mono, l, r);
                    }
                }
                Osc::Pluck(p) => p.block(l),
                Osc::Bell {
                    modes,
                    strike,
                    strike_coef,
                    strike_f,
                    drop_bend,
                    drop_coef,
                } => {
                    if *drop_bend != 0.0 {
                        if t.is_multiple_of(16) {
                            modes.bend(1.0 + *drop_bend);
                        }
                        for _ in 0..live {
                            *drop_bend *= *drop_coef;
                        }
                        if drop_bend.abs() <= 1e-4 {
                            *drop_bend = 0.0;
                            modes.bend(1.0);
                        }
                    }
                    modes.block(l);
                    if *strike > 1e-4 {
                        for l in l.iter_mut() {
                            *l += strike_f.tick(self.rng.bi()).1 * *strike;
                            *strike *= *strike_coef;
                        }
                    }
                }
                Osc::Drum {
                    phase,
                    bend,
                    bend_coef,
                    click,
                    click_coef,
                    click_f,
                } => {
                    let (mut p, mut b) = (*phase, *bend);
                    for l in l.iter_mut() {
                        p += dt * (1.0 + b);
                        b *= *bend_coef;
                        p = wrap_any(p);
                        *l = sine.at(p);
                    }
                    // A bend that has run out would sink into denormals.
                    (*phase, *bend) = (p, if b.abs() < 1e-9 { 0.0 } else { b });
                    if *click > 1e-4 {
                        for l in l.iter_mut() {
                            *l += click_f.tick(self.rng.bi()).1 * *click;
                            *click *= *click_coef;
                        }
                    }
                }
                Osc::Noise { pink } => {
                    for l in l.iter_mut() {
                        *l = pink.fast(self.rng.bi()) * 3.0;
                    }
                }
                Osc::Dx(d) => d.block(sine, hz / self.hz, mono, l, r),
                Osc::Va {
                    osc,
                    rest,
                    sweep: thrown,
                    sweep_coef,
                    lfo,
                    slave,
                    formants,
                } => {
                    let va = &i.va;
                    let width = if va.wave == Wave::Pulse {
                        let w = if i.pw > 0.0 { i.pw } else { 0.5 };
                        sweep(sine, &mut self.pwm_phase, i.pwm[0] * inv_sr, live, |s| {
                            (w + i.pwm[1] * s).clamp(0.04, 0.96)
                        })
                    } else {
                        (0.5, 0.0)
                    };
                    if va.wave == Wave::Sync {
                        if t.is_multiple_of(16) {
                            *lfo += va.sync_lfo[0] * 16.0 * inv_sr;
                            wrap(lfo);
                            let semis = *rest + *thrown + va.sync_lfo[1] * sine.at(*lfo);
                            *slave = exp2(semis.clamp(0.0, 60.0) * (1.0 / 12.0));
                        }
                        for _ in 0..live {
                            *thrown *= *sweep_coef;
                        }
                        if thrown.abs() < 1e-9 {
                            *thrown = 0.0;
                        }
                    }
                    osc.block(&mut kit.desk, dt, width, *slave, mono, l, r);
                    if !formants.is_empty() {
                        speak(formants, &i.formants, mono, l, r);
                    }
                }
            }

            if let Some((f, kind)) = &mut self.filter {
                if t.is_multiple_of(16) {
                    let fi = i.filter.unwrap_or_default();
                    let mut octaves = fi.env * self.fenv + dyn_oct;
                    if lfo[1] > 0.0 {
                        self.lfo_phase += lfo[0] * 16.0 * inv_sr;
                        octaves += lfo[1] * sine.at(self.lfo_phase);
                    }
                    let c = self.cutoff * exp2(octaves);
                    // Nothing hears a cutoff move by a thirtieth of a cent.
                    if (c - self.set_at).abs() > c * 2e-5 {
                        f.set_fast(c, inv_sr);
                        self.set_at = c;
                    }
                }
                for _ in 0..live {
                    self.fenv *= self.fenv_coef;
                }
                if self.fenv < 1e-9 {
                    self.fenv = 0.0;
                }
                if mono {
                    f.run_block(l, *kind);
                } else {
                    // A stereo voice's filter runs on the middle; the sides keep their width.
                    let mut side = Buf::ZERO;
                    for i in 0..live {
                        side[i] = 0.3 * (l[i] - r[i]);
                        l[i] = 0.5 * (l[i] + r[i]);
                    }
                    f.run_block(l, *kind);
                    for i in 0..live {
                        r[i] = l[i] - side[i];
                        l[i] += side[i];
                    }
                }
            }

            if i.trem[1] > 0.0 {
                let (from, by) = sweep(sine, &mut self.trem_phase, i.trem[0] * inv_sr, live, |s| {
                    1.0 - i.trem[1] * (0.5 + 0.5 * s)
                });
                let mut x = from;
                for g in &mut gain[..live] {
                    x += by;
                    *g *= x;
                }
            }
            if let Some(fx) = &self.fx
                && fx.vol_len > 0
            {
                let by = 1.0 / fx.vol_len as f32;
                for (j, g) in gain[..live].iter_mut().enumerate() {
                    let x = ((t + j as u32) as f32 * by).min(1.0);
                    *g *= if fx.vol_up { x } else { 1.0 - x };
                }
            }

            // A bus is cleared when the first voice reaches it.
            if mono {
                if !bus.mono {
                    bus.m.fill(0.0);
                    bus.mono = true;
                }
                mix_by(&mut bus.m[k..k + live], l, &gain[..live]);
            } else {
                if !bus.wide {
                    bus.l.fill(0.0);
                    bus.r.fill(0.0);
                    bus.wide = true;
                }
                mix_by(&mut bus.l[k..k + live], l, &gain[..live]);
                mix_by(&mut bus.r[k..k + live], r, &gain[..live]);
            }
            self.t += live as u32;
            k += live;
            if live < m as usize || self.env.done() {
                break;
            }
            if let Osc::Dx(d) = &self.osc
                && self.t.is_multiple_of(64)
                && d.silent()
            {
                // Every carrier has rung out: the note is over.
                self.env.release_in(6.0, sr);
            }
        }
    }
}

/// A vowel over the tone: the bands on the middle, the sides thinned.
fn speak(bank: &mut [Svf], rows: &[[f32; 3]], mono: bool, l: &mut [f32], r: &mut [f32]) {
    if mono {
        vowel(bank, rows, l);
        return;
    }
    let mut side = Buf::ZERO;
    for i in 0..l.len() {
        side[i] = 0.25 * (l[i] - r[i]);
        l[i] = 0.5 * (l[i] + r[i]);
    }
    vowel(bank, rows, l);
    for i in 0..l.len() {
        r[i] = l[i] - side[i];
        l[i] += side[i];
    }
}

/// Moves an LFO on by `n` samples and draws `f` of it as a straight line: what it is before the
/// first sample, and what each sample adds.
#[inline]
fn sweep(sine: &Sine, phase: &mut f32, rate: f32, n: usize, f: impl Fn(f32) -> f32) -> (f32, f32) {
    let from = f(sine.at(*phase));
    // The rate as adding it sample by sample rounds it, like the vibrato's.
    *phase += ((*phase + rate) - *phase) * n as f32;
    wrap(phase);
    let to = f(sine.at(*phase));
    (from, (to - from) / n as f32)
}

/// Takes the whole turns off a phase of 0 or more.
#[inline(always)]
fn wrap_any(p: f32) -> f32 {
    if p >= 1.0 { p - p as i32 as f32 } else { p }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sine_and_the_power_are_close_enough() {
        let mut worst = 0.0f64;
        for i in 0..100_000 {
            let p = i as f32 * 1.234e-4 - 6.0;
            let want = (f64::from(p) * std::f64::consts::TAU).sin();
            worst = worst.max((f64::from(SINE.at(p)) - want).abs());
        }
        assert!(worst < 1.1e-5, "{worst}");
        for i in -2000..2000 {
            let x = i as f32 * 0.01 + 0.003;
            let e = (exp2(x) / 2f32.powf(x) - 1.0).abs();
            assert!(e < 4e-7, "2^{x} is off by {e}");
        }
    }

    #[test]
    fn a_filter_set_fast_is_the_same_filter() {
        for (hz, q) in [(15.0, 0.7), (440.0, 4.0), (9000.0, 1.0), (21_600.0, 0.5)] {
            let a = Svf::new(hz, q, 48_000.0);
            let mut b = Svf::new(1000.0, q, 48_000.0);
            b.set_fast(hz, 1.0 / 48_000.0);
            for (x, y) in [(a.a1, b.a1), (a.a2, b.a2), (a.a3, b.a3)] {
                assert!((x - y).abs() < 2e-6, "{hz}: {x} {y}");
            }
        }
    }

    #[test]
    fn an_envelope_in_chunks_is_the_same_envelope() {
        let sr = 48_000.0;
        for (a, d, s, r) in [(0.0, 5.0, 0.0, 9.0), (30.0, 80.0, 0.4, 60.0)] {
            let mut x = Adsr::new(a, d, s, r, sr);
            let mut y = x;
            let (mut t, mut rng) = (0, Rng::new(1));
            while !x.done() {
                if t > 6000 {
                    x.release();
                    y.release();
                }
                let n = rng.range(1, 16) as usize;
                let mut buf = [0.0; 16];
                let live = y.block(&mut buf[..n]);
                for (i, b) in buf[..n].iter().enumerate() {
                    let want = x.tick();
                    assert!((want - b).abs() < 1e-5, "{want} {b} at {}", t + i);
                    assert!(!x.done() || i + 1 >= live, "ended early at {}", t + i);
                }
                assert_eq!(x.done(), y.done());
                t += n;
            }
        }
    }
}
