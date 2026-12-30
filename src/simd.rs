//! Four floats at once, in what a Pentium III has: SSE1's packed singles and nothing newer
//! (no integer lanes, no `movd`, no packed compares of anything but floats). Anywhere without
//! SSE the same type is four plain floats.
//!
//! [`Lane`] is one float or four, so a unison of one does not pay for four.

use std::ops::{Add, AddAssign, Mul, MulAssign, Sub, SubAssign};

/// Adding and subtracting this rounds a float under 2^22 to a whole number, and leaves that
/// number in the low bits of the sum: SSE1's way to an index, since it has no packed convert.
pub const MAGIC: f32 = 12_582_912.0; // 2^23 + 2^22

/// `x` rounded to the nearest whole number, for |x| < 2^22.
#[inline(always)]
pub fn round_small(x: f32) -> f32 {
    (x + MAGIC) - MAGIC
}

/// The fraction of `x` in [0, 1), for 0 <= x < 2^22. No library call, as `floor` is on SSE1.
#[inline(always)]
pub fn fract_small(x: f32) -> f32 {
    x - x as i32 as f32
}

/// A pair, already in 16-bit units, rounded, held to 16 bits and interleaved.
#[inline]
pub fn to_i16(l: &[f32], r: &[f32], out: &mut [i16]) {
    for ((o, l), r) in out.chunks_exact_mut(2).zip(l).zip(r) {
        o[0] = nearest(Lane::max(Lane::min(*l, 32_767.0), -32_768.0)) as i16;
        o[1] = nearest(Lane::max(Lane::min(*r, 32_767.0), -32_768.0)) as i16;
    }
}

/// A mix that one is full scale in, as 16-bit samples.
pub fn to_pcm(x: &[f32], out: &mut [i16]) {
    for (o, x) in out.iter_mut().zip(x) {
        *o = nearest(Lane::max(Lane::min(x * 32_767.0, 32_767.0), -32_768.0)) as i16;
    }
}

/// The nearest whole number: `cvtss2si`, where `round` would be a library call.
#[inline(always)]
fn nearest(x: f32) -> i32 {
    #[cfg(all(target_arch = "x86", target_feature = "sse"))]
    // SAFETY: the build has SSE.
    return unsafe { std::arch::x86::_mm_cvtss_si32(std::arch::x86::_mm_set_ss(x)) };
    #[cfg(target_arch = "x86_64")]
    // SAFETY: every x86-64 has SSE.
    return unsafe { std::arch::x86_64::_mm_cvtss_si32(std::arch::x86_64::_mm_set_ss(x)) };
    #[allow(unreachable_code)]
    {
        x.round_ties_even() as i32
    }
}

/// Floats that start on a 32-byte cache line. A Pentium III pays ten clocks for every load that
/// crosses from one line into the next, and 16 bytes at a time from here none does.
#[derive(Clone, Copy, Debug)]
#[repr(C, align(32))]
pub struct Lined<const N: usize>(pub [f32; N]);

impl<const N: usize> Lined<N> {
    pub const ZERO: Lined<N> = Lined([0.0; N]);
}

impl<const N: usize> std::ops::Deref for Lined<N> {
    type Target = [f32; N];
    #[inline(always)]
    fn deref(&self) -> &[f32; N] {
        &self.0
    }
}

impl<const N: usize> std::ops::DerefMut for Lined<N> {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut [f32; N] {
        &mut self.0
    }
}

/// While this lives, a float on this thread too small to be a normal one comes out of an SSE
/// instruction as nothing: a denormal takes a Pentium III 35 times as long. (That is
/// flush-to-zero, bit 15 of `MXCSR`. Denormals coming *in* are another bit, which a Pentium III
/// does not have and faults over.) What the register held before is put back at the end.
pub struct FlushToZero {
    before: u32,
    /// The register is the thread's.
    _here: std::marker::PhantomData<*const ()>,
}

const FTZ: u32 = 0x8000;

impl FlushToZero {
    pub fn on() -> FlushToZero {
        let before = mxcsr();
        set_mxcsr(before | FTZ);
        FlushToZero {
            before,
            _here: std::marker::PhantomData,
        }
    }
}

impl Drop for FlushToZero {
    fn drop(&mut self) {
        // Only that bit: the flags of what happened meanwhile are not ours to take back.
        set_mxcsr((mxcsr() & !FTZ) | (self.before & FTZ));
    }
}

/// The SSE control register, or 0 on something without one.
pub fn mxcsr() -> u32 {
    #[allow(unused_mut)]
    let mut x = 0u32;
    #[cfg(any(
        target_arch = "x86_64",
        all(target_arch = "x86", target_feature = "sse")
    ))]
    // SAFETY: the build has SSE, and the instruction writes the four bytes it is given.
    unsafe {
        std::arch::asm!("stmxcsr [{p}]", p = in(reg) &raw mut x, options(nostack, preserves_flags));
    }
    x
}

#[allow(unused_variables)]
fn set_mxcsr(x: u32) {
    #[cfg(any(
        target_arch = "x86_64",
        all(target_arch = "x86", target_feature = "sse")
    ))]
    // SAFETY: `x` is what `mxcsr` read with a bit changed that every SSE has.
    unsafe {
        std::arch::asm!("ldmxcsr [{p}]", p = in(reg) &raw const x, options(nostack, preserves_flags));
    }
}

/// One float, or four.
pub trait Lane:
    Copy
    + Add<Output = Self>
    + Sub<Output = Self>
    + Mul<Output = Self>
    + AddAssign
    + SubAssign
    + MulAssign
{
    const N: usize;
    fn splat(x: f32) -> Self;
    /// Reads `N` floats from the front of `s`.
    fn load(s: &[f32]) -> Self;
    /// Writes `N` floats to the front of `s`.
    fn store(self, s: &mut [f32]);
    fn max(self, o: Self) -> Self;
    fn min(self, o: Self) -> Self;
    fn abs(self) -> Self;
    /// Takes one whole turn off a phase in [0, 2).
    fn wrap(self) -> Self;
    /// The lanes, added.
    fn sum(self) -> f32;
    /// Two registers' lanes each added, for two samples: `[a0, b0, a1, b1]`.
    fn sums(a0: Self, b0: Self, a1: Self, b1: Self) -> F32x4;
    /// Reads a table of `2^k` entries and a guard at phase `p` in [0, 1), linearly.
    fn read(t: &Table, p: Self) -> Self;
}

/// A wavetable's length and its guard.
pub type Table = [f32; crate::dsp::TABLE_LEN + 1];
const LEN: f32 = crate::dsp::TABLE_LEN as f32;
const MASK: u32 = crate::dsp::TABLE_LEN as u32 - 1;

impl Lane for f32 {
    const N: usize = 1;
    #[inline(always)]
    fn splat(x: f32) -> f32 {
        x
    }
    #[inline(always)]
    fn load(s: &[f32]) -> f32 {
        s[0]
    }
    #[inline(always)]
    fn store(self, s: &mut [f32]) {
        s[0] = self;
    }
    #[inline(always)]
    fn max(self, o: f32) -> f32 {
        if self > o { self } else { o }
    }
    #[inline(always)]
    fn min(self, o: f32) -> f32 {
        if self < o { self } else { o }
    }
    #[inline(always)]
    fn abs(self) -> f32 {
        f32::abs(self)
    }
    #[inline(always)]
    fn wrap(self) -> f32 {
        self - if self >= 1.0 { 1.0 } else { 0.0 }
    }
    #[inline(always)]
    fn sum(self) -> f32 {
        self
    }
    #[inline(always)]
    fn sums(a0: f32, b0: f32, a1: f32, b1: f32) -> F32x4 {
        F32x4::new(a0, b0, a1, b1)
    }
    #[inline(always)]
    fn read(t: &Table, p: f32) -> f32 {
        let x = p * LEN;
        // Rounded half a step down: the floor, or one under a whole number with a fraction of
        // one, which reads the same entry.
        let m = (x - 0.5) + MAGIC;
        let f = x - (m - MAGIC);
        let i = (m.to_bits() & MASK) as usize;
        let a = t[i];
        a + (t[i + 1] - a) * f
    }
}

pub use imp::F32x4;

#[cfg(all(
    any(target_arch = "x86", target_arch = "x86_64"),
    target_feature = "sse"
))]
mod imp {
    #[cfg(target_arch = "x86")]
    use std::arch::x86::*;
    #[cfg(target_arch = "x86_64")]
    use std::arch::x86_64::*;

    use super::*;

    /// Four floats in an SSE1 register.
    #[derive(Clone, Copy)]
    #[repr(transparent)]
    pub struct F32x4(__m128);

    /// The first two floats of `a`, then of `b`. (`std` has no way to say SSE1's `movlps`: its
    /// type for eight bytes went with MMX.)
    #[inline(always)]
    fn pairs(a: &[f32], b: &[f32]) -> __m128 {
        let (a, b) = (&a[..2], &b[..2]);
        let mut x: __m128;
        // SAFETY: both reads are of eight bytes just checked to be there, and neither
        // instruction asks for alignment.
        unsafe {
            std::arch::asm!(
                "xorps {x}, {x}",
                "movlps {x}, qword ptr [{a}]",
                "movhps {x}, qword ptr [{b}]",
                x = out(xmm_reg) x,
                a = in(reg) a.as_ptr(),
                b = in(reg) b.as_ptr(),
                options(pure, readonly, nostack, preserves_flags),
            );
        }
        x
    }

    // SAFETY (all of this module): SSE is a compile-time feature of the target here, the loads
    // and stores are unaligned ones, and every pointer comes from a slice whose length was
    // checked just before.
    #[allow(unused_unsafe)]
    impl F32x4 {
        #[inline(always)]
        pub fn new(a: f32, b: f32, c: f32, d: f32) -> F32x4 {
            F32x4(unsafe { _mm_setr_ps(a, b, c, d) })
        }

        /// Swaps rows and columns.
        #[inline(always)]
        pub fn transpose(m: [F32x4; 4]) -> [F32x4; 4] {
            unsafe {
                let (a, b, c, d) = (m[0].0, m[1].0, m[2].0, m[3].0);
                let (ab0, ab1) = (_mm_unpacklo_ps(a, b), _mm_unpackhi_ps(a, b));
                let (cd0, cd1) = (_mm_unpacklo_ps(c, d), _mm_unpackhi_ps(c, d));
                [
                    F32x4(_mm_movelh_ps(ab0, cd0)),
                    F32x4(_mm_movehl_ps(cd0, ab0)),
                    F32x4(_mm_movelh_ps(ab1, cd1)),
                    F32x4(_mm_movehl_ps(cd1, ab1)),
                ]
            }
        }
    }

    impl Add for F32x4 {
        type Output = F32x4;
        #[inline(always)]
        #[allow(unused_unsafe)]
        fn add(self, o: F32x4) -> F32x4 {
            F32x4(unsafe { _mm_add_ps(self.0, o.0) })
        }
    }
    impl Sub for F32x4 {
        type Output = F32x4;
        #[inline(always)]
        #[allow(unused_unsafe)]
        fn sub(self, o: F32x4) -> F32x4 {
            F32x4(unsafe { _mm_sub_ps(self.0, o.0) })
        }
    }
    impl Mul for F32x4 {
        type Output = F32x4;
        #[inline(always)]
        #[allow(unused_unsafe)]
        fn mul(self, o: F32x4) -> F32x4 {
            F32x4(unsafe { _mm_mul_ps(self.0, o.0) })
        }
    }

    #[allow(unused_unsafe)]
    impl Lane for F32x4 {
        const N: usize = 4;
        #[inline(always)]
        fn splat(x: f32) -> F32x4 {
            F32x4(unsafe { _mm_set1_ps(x) })
        }
        #[inline(always)]
        fn load(s: &[f32]) -> F32x4 {
            let s = &s[..4];
            F32x4(unsafe { _mm_loadu_ps(s.as_ptr()) })
        }
        #[inline(always)]
        fn store(self, s: &mut [f32]) {
            let s = &mut s[..4];
            unsafe { _mm_storeu_ps(s.as_mut_ptr(), self.0) }
        }
        #[inline(always)]
        fn max(self, o: F32x4) -> F32x4 {
            F32x4(unsafe { _mm_max_ps(self.0, o.0) })
        }
        #[inline(always)]
        fn min(self, o: F32x4) -> F32x4 {
            F32x4(unsafe { _mm_min_ps(self.0, o.0) })
        }
        #[inline(always)]
        fn abs(self) -> F32x4 {
            self.max(F32x4::splat(0.0) - self)
        }
        #[inline(always)]
        fn wrap(self) -> F32x4 {
            let one = F32x4::splat(1.0);
            let mut turn = one.0;
            // Written out: given `_mm_and_ps` and no SSE2, LLVM takes the mask apart and ands
            // it a lane at a time through the integer registers, twenty instructions for two.
            // SAFETY: registers only.
            unsafe {
                std::arch::asm!(
                    "cmpleps {t}, {p}",
                    "andps {t}, {one}",
                    t = inout(xmm_reg) turn,
                    p = in(xmm_reg) self.0,
                    one = in(xmm_reg) one.0,
                    options(pure, nomem, nostack, preserves_flags),
                );
            }
            self - F32x4(turn)
        }
        #[inline(always)]
        fn sum(self) -> f32 {
            unsafe {
                let h = _mm_add_ps(self.0, _mm_movehl_ps(self.0, self.0));
                _mm_cvtss_f32(_mm_add_ss(h, _mm_shuffle_ps(h, h, 1)))
            }
        }
        #[inline(always)]
        fn sums(a0: F32x4, b0: F32x4, a1: F32x4, b1: F32x4) -> F32x4 {
            unsafe {
                let x = _mm_add_ps(_mm_unpacklo_ps(a0.0, b0.0), _mm_unpackhi_ps(a0.0, b0.0));
                let y = _mm_add_ps(_mm_unpacklo_ps(a1.0, b1.0), _mm_unpackhi_ps(a1.0, b1.0));
                F32x4(_mm_add_ps(_mm_movelh_ps(x, y), _mm_movehl_ps(y, x)))
            }
        }
        #[inline(always)]
        fn read(t: &Table, p: F32x4) -> F32x4 {
            unsafe {
                let magic = _mm_set1_ps(MAGIC);
                let x = _mm_mul_ps(p.0, _mm_set1_ps(LEN));
                let m = _mm_add_ps(_mm_sub_ps(x, _mm_set1_ps(0.5)), magic);
                let f = _mm_sub_ps(x, _mm_sub_ps(m, magic));
                let i: [u32; 4] = std::mem::transmute(m);
                let i = i.map(|i| (i & MASK) as usize);
                // Each entry comes with the one after it in one load.
                let lo = pairs(&t[i[0]..i[0] + 2], &t[i[1]..i[1] + 2]);
                let hi = pairs(&t[i[2]..i[2] + 2], &t[i[3]..i[3] + 2]);
                let a = _mm_shuffle_ps(lo, hi, 0b10_00_10_00);
                let b = _mm_shuffle_ps(lo, hi, 0b11_01_11_01);
                F32x4(_mm_add_ps(a, _mm_mul_ps(_mm_sub_ps(b, a), f)))
            }
        }
    }
}

#[cfg(not(all(
    any(target_arch = "x86", target_arch = "x86_64"),
    target_feature = "sse"
)))]
mod imp {
    use super::*;

    /// Four floats, one after another.
    #[derive(Clone, Copy)]
    pub struct F32x4([f32; 4]);

    impl F32x4 {
        #[inline(always)]
        pub fn new(a: f32, b: f32, c: f32, d: f32) -> F32x4 {
            F32x4([a, b, c, d])
        }

        /// Swaps rows and columns.
        #[inline(always)]
        pub fn transpose(m: [F32x4; 4]) -> [F32x4; 4] {
            std::array::from_fn(|i| F32x4(std::array::from_fn(|j| m[j].0[i])))
        }

        #[inline(always)]
        fn zip(self, o: F32x4, f: impl Fn(f32, f32) -> f32) -> F32x4 {
            F32x4(std::array::from_fn(|i| f(self.0[i], o.0[i])))
        }
    }

    impl Add for F32x4 {
        type Output = F32x4;
        #[inline(always)]
        fn add(self, o: F32x4) -> F32x4 {
            self.zip(o, |a, b| a + b)
        }
    }
    impl Sub for F32x4 {
        type Output = F32x4;
        #[inline(always)]
        fn sub(self, o: F32x4) -> F32x4 {
            self.zip(o, |a, b| a - b)
        }
    }
    impl Mul for F32x4 {
        type Output = F32x4;
        #[inline(always)]
        fn mul(self, o: F32x4) -> F32x4 {
            self.zip(o, |a, b| a * b)
        }
    }

    impl Lane for F32x4 {
        const N: usize = 4;
        #[inline(always)]
        fn splat(x: f32) -> F32x4 {
            F32x4([x; 4])
        }
        #[inline(always)]
        fn load(s: &[f32]) -> F32x4 {
            F32x4([s[0], s[1], s[2], s[3]])
        }
        #[inline(always)]
        fn store(self, s: &mut [f32]) {
            s[..4].copy_from_slice(&self.0);
        }
        #[inline(always)]
        fn max(self, o: F32x4) -> F32x4 {
            self.zip(o, Lane::max)
        }
        #[inline(always)]
        fn min(self, o: F32x4) -> F32x4 {
            self.zip(o, Lane::min)
        }
        #[inline(always)]
        fn abs(self) -> F32x4 {
            F32x4(self.0.map(f32::abs))
        }
        #[inline(always)]
        fn wrap(self) -> F32x4 {
            F32x4(self.0.map(Lane::wrap))
        }
        #[inline(always)]
        fn sum(self) -> f32 {
            (self.0[0] + self.0[2]) + (self.0[1] + self.0[3])
        }
        #[inline(always)]
        fn sums(a0: F32x4, b0: F32x4, a1: F32x4, b1: F32x4) -> F32x4 {
            F32x4([a0.sum(), b0.sum(), a1.sum(), b1.sum()])
        }
        #[inline(always)]
        fn read(t: &Table, p: F32x4) -> F32x4 {
            F32x4(p.0.map(|p| Lane::read(t, p)))
        }
    }
}

impl AddAssign for F32x4 {
    #[inline(always)]
    fn add_assign(&mut self, o: F32x4) {
        *self = *self + o;
    }
}
impl SubAssign for F32x4 {
    #[inline(always)]
    fn sub_assign(&mut self, o: F32x4) {
        *self = *self - o;
    }
}
impl MulAssign for F32x4 {
    #[inline(always)]
    fn mul_assign(&mut self, o: F32x4) {
        *self = *self * o;
    }
}

/// Left and right out of pairs.
#[inline]
pub fn part(pairs: &[f32], l: &mut [f32], r: &mut [f32]) {
    let n = l.len().min(r.len()).min(pairs.len() / 2);
    for i in 0..n {
        l[i] = pairs[2 * i];
        r[i] = pairs[2 * i + 1];
    }
}

/// `y[i] += x[i] * g`.
#[inline]
pub fn mix(y: &mut [f32], x: &[f32], g: f32) {
    let n = y.len().min(x.len());
    let (y, x) = (&mut y[..n], &x[..n]);
    let v = F32x4::splat(g);
    let mut yc = y.chunks_exact_mut(4);
    let mut xc = x.chunks_exact(4);
    for (y, x) in (&mut yc).zip(&mut xc) {
        (F32x4::load(y) + F32x4::load(x) * v).store(y);
    }
    for (y, x) in yc.into_remainder().iter_mut().zip(xc.remainder()) {
        *y += x * g;
    }
}

/// `y[i] += x[i] * g[i]`.
#[inline]
pub fn mix_by(y: &mut [f32], x: &[f32], g: &[f32]) {
    let n = y.len().min(x.len()).min(g.len());
    let (y, x, g) = (&mut y[..n], &x[..n], &g[..n]);
    let whole = n & !3;
    let mut i = 0;
    while i < whole {
        (F32x4::load(&y[i..]) + F32x4::load(&x[i..]) * F32x4::load(&g[i..])).store(&mut y[i..]);
        i += 4;
    }
    while i < n {
        y[i] += x[i] * g[i];
        i += 1;
    }
}

/// The largest |x|.
#[inline]
pub fn peak(x: &[f32]) -> f32 {
    let mut c = x.chunks_exact(4);
    let mut m = F32x4::splat(0.0);
    for x in &mut c {
        m = m.max(F32x4::load(x).abs());
    }
    let mut a = [0.0; 4];
    m.store(&mut a);
    a.iter()
        .chain(c.remainder())
        .fold(0.0f32, |m, x| Lane::max(m, x.abs()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn denormals_are_flushed_while_asked_and_no_longer() {
        // Halving what is nearly the smallest normal float.
        let half = || std::hint::black_box(f32::MIN_POSITIVE) * std::hint::black_box(0.5);
        let was = mxcsr();
        assert!(half() > 0.0);
        {
            let _ftz = FlushToZero::on();
            assert_eq!(half(), 0.0);
            // Nothing else is touched, least of all the bit a Pentium III faults over.
            assert_eq!(mxcsr() & !0x3f, (was | 0x8000) & !0x3f);
            // Nested, the outer one still holds.
            drop(FlushToZero::on());
            assert_eq!(half(), 0.0);
        }
        assert!(half() > 0.0);
        assert_eq!(mxcsr() & !0x3f, was & !0x3f);
    }

    #[test]
    fn four_at_once_is_four_times_one() {
        let mut t = Box::new([0.0f32; crate::dsp::TABLE_LEN + 1]);
        for (i, x) in t.iter_mut().enumerate() {
            *x = ((i % 2048) as f32 * 0.37).sin();
        }
        let p = [0.0f32, 0.25, 0.999_999_9, 0.123_456];
        let mut four = [0.0; 4];
        F32x4::read(&t, F32x4::load(&p)).store(&mut four);
        for (p, x) in p.iter().zip(four) {
            assert_eq!(<f32 as Lane>::read(&t, *p), x);
            let want = crate::dsp::read_table(&t[..], *p);
            assert!((x - want).abs() < 1e-6, "{p}: {x} {want}");
        }
        let v = F32x4::new(-1.5, 0.5, 1.0, 1.75);
        let mut w = [0.0; 4];
        v.wrap().store(&mut w);
        assert_eq!(w, [-1.5, 0.5, 0.0, 0.75]);
        assert_eq!(v.sum(), 1.75);
        assert_eq!(peak(&[0.1, -3.0, 2.0, 0.0, 1.0]), 3.0);
        let m = F32x4::transpose([
            F32x4::new(0., 1., 2., 3.),
            F32x4::new(4., 5., 6., 7.),
            F32x4::new(8., 9., 10., 11.),
            F32x4::new(12., 13., 14., 15.),
        ]);
        m[1].store(&mut w);
        assert_eq!(w, [1., 5., 9., 13.]);
        let mut y = [1.0; 7];
        mix(&mut y, &[2.0; 7], 0.5);
        assert_eq!(y, [2.0; 7]);
        mix_by(&mut y, &[2.0; 7], &[1.0; 7]);
        assert_eq!(y, [4.0; 7]);
    }
}
