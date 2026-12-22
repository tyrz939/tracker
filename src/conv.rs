//! Mono send to a stereo return. The direct FIR head has no latency.
//! Later partitions get a full block of slack to distribute spectral products.
use crate::{dsp::Rng, model::HallSpec, pack};
use std::f32::consts::TAU;
type C = [f32; 2];
fn mul([a, b]: C, [c, d]: C) -> C {
    [a * c - b * d, a * d + b * c]
}
// Stage 0 permutes, then each pass doubles the butterfly span. Separating
// passes lets the long transforms share their deadline across callbacks.
fn pass(x: &mut [C], roots: &[C], inverse: bool, stage: usize) {
    let n = x.len();
    if stage == 0 {
        for i in 0..n {
            let j = i.reverse_bits() >> (usize::BITS - n.trailing_zeros());
            if i < j {
                x.swap(i, j)
            }
        }
        return;
    }
    let h = 1 << (stage - 1);
    for block in x.chunks_exact_mut(2 * h) {
        for i in 0..h {
            let mut w = roots[i * (n / (2 * h))];
            if inverse {
                w[1] = -w[1]
            }
            let b = mul(block[h + i], w);
            let a = block[i];
            block[i] = [a[0] + b[0], a[1] + b[1]];
            block[h + i] = [a[0] - b[0], a[1] - b[1]];
        }
    }
}
fn fft(x: &mut [C], roots: &[C]) {
    for stage in 0..=x.len().ilog2() as usize {
        pass(x, roots, false, stage)
    }
}
struct Tier {
    b: usize,
    roots: Vec<C>,
    ir: Vec<Vec<C>>,
    history: Vec<Vec<C>>,
    sum: Vec<C>,
    input: Vec<C>,
    index: usize,
    pos: usize,
}
impl Tier {
    fn new(b: usize, ir: &[C]) -> Self {
        let roots: Vec<_> = (0..b)
            .map(|i| {
                let t = -TAU * i as f32 / (2 * b) as f32;
                [t.cos(), t.sin()]
            })
            .collect();
        // Pack the L and R responses as real and imaginary components.
        let ir: Vec<_> = ir
            .chunks(b)
            .map(|c| {
                let mut x = vec![[0.; 2]; 2 * b];
                x[..c.len()].copy_from_slice(c);
                fft(&mut x, &roots);
                x
            })
            .collect();
        let history = vec![vec![[0.; 2]; 2 * b]; ir.len()];
        Self {
            b,
            roots,
            ir,
            history,
            sum: vec![[0.; 2]; 2 * b],
            input: vec![[0.; 2]; 2 * b],
            index: 0,
            pos: 0,
        }
    }
    fn tick(&mut self, x: f32, out: &mut [C], at: usize) {
        let count = self.ir.len();
        self.input[self.pos][0] = x;
        let passes = (2 * self.b).ilog2() as usize + 1;
        let jobs = passes * 2 + count;
        // Work on the preceding input block while this one fills. At the end
        // of this interval its first output is due (IR offset is exactly 2B).
        for job in self.pos * jobs / self.b..(self.pos + 1) * jobs / self.b {
            if job < passes {
                pass(&mut self.history[self.index], &self.roots, false, job);
            } else if job < passes + count {
                let j = job - passes;
                let prev = &self.history[(self.index + count - j) % count];
                for ((s, &a), &h) in self.sum.iter_mut().zip(prev).zip(&self.ir[j]) {
                    let v = mul(a, h);
                    s[0] += v[0];
                    s[1] += v[1];
                }
            } else {
                pass(&mut self.sum, &self.roots, true, job - passes - count);
            }
        }
        self.pos += 1;
        if self.pos == self.b {
            self.pos = 0;
            let scale = 1. / (2 * self.b) as f32;
            for (i, s) in self.sum.iter_mut().enumerate() {
                let dst = &mut out[(at + 1 + i) & 8191];
                dst[0] += scale * s[0];
                dst[1] += scale * s[1];
                *s = [0.; 2]
            }
            self.index = (self.index + 1) % count;
            std::mem::swap(&mut self.input, &mut self.history[self.index]);
            self.input.fill([0.; 2]);
        }
    }
}
pub struct Conv {
    tiers: Vec<Tier>,
    head: Vec<C>,
    out: Vec<C>,
    at: usize,
    wet: f32,
    width: f32,
    pub measured: bool,
}
impl Conv {
    fn new(ir: &[C]) -> Self {
        let mut tiers = vec![];
        for (b, end) in [(64, 1024), (512, 8192), (4096, usize::MAX)] {
            if ir.len() > 2 * b {
                tiers.push(Tier::new(b, &ir[2 * b..end.min(ir.len())]))
            }
        }
        Self {
            tiers,
            head: ir[..128.min(ir.len())].to_vec(),
            out: vec![[0.; 2]; 8192],
            at: 0,
            wet: 1.,
            width: 1.,
            measured: false,
        }
    }
    pub fn hall(h: &HallSpec, sr: f32) -> Self {
        let s = h.stage;
        let source =
            h.ir.as_deref()
                .and_then(pack::locate)
                .and_then(|p| pack::read(&p).ok());
        let mut rng = Rng::new(127189);
        let mut ir = vec![[0.; 2]; (s.predelay_ms * sr * 0.001) as usize];
        let mut lp = [0.; 2];
        let mut bass = [0.; 2];
        let len = source
            .as_ref()
            .map_or((sr * s.reverb_s * 1.3) as usize, |p| {
                (p.frames.len() as f32 * sr / p.rate as f32) as usize
            });
        let mut energy = 0.;
        for i in 0..len {
            let t = i as f32 / sr;
            let mut v = [0.; 2];
            for c in 0..2 {
                let raw = if let Some(p) = &source {
                    let pos = i as f64 * p.rate as f64 / sr as f64;
                    let j = (pos as usize).min(p.frames.len() - 1);
                    let a = p.frames[j][c];
                    let b = p.frames[(j + 1).min(p.frames.len() - 1)][c];
                    a + (b - a) * pos.fract() as f32
                } else {
                    rng.f() * 2. - 1.
                };
                lp[c] += (raw - lp[c]) * (1. - (-TAU * s.damp_hz / sr).exp());
                bass[c] += (lp[c] - bass[c]) * 0.025;
                v[c] = if source.is_some() {
                    lp[c]
                } else {
                    let d = -6.91 * t / s.reverb_s;
                    ((lp[c] - bass[c]) * d.exp()
                        + bass[c] * (d * 0.75).exp()
                        + (raw - lp[c]) * (d * 1.8).exp() * 0.4)
                        * (t * 40.).min(1.)
                };
                energy += v[c] * v[c];
            }
            ir.push(v)
        }
        let mut result = Self::new(&ir);
        result.wet = s.wet * (2. / energy.max(1e-9)).sqrt();
        result.width = s.width;
        result.measured = source.is_some();
        result
    }
    pub fn run(&mut self, x: f32) -> C {
        for t in &mut self.tiers {
            t.tick(x, &mut self.out, self.at)
        }
        for (i, h) in self.head.iter().enumerate() {
            let dst = &mut self.out[(self.at + i) & 8191];
            dst[0] += x * h[0];
            dst[1] += x * h[1]
        }
        let [l, r] = std::mem::take(&mut self.out[self.at]);
        self.at = (self.at + 1) & 8191;
        let side = (l - r) * 0.5 * (self.width - 1.);
        [(l + side) * self.wet, (r - side) * self.wet]
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn arbitrary_chunks_match_fir() {
        let mut rng = Rng::new(42);
        let ir: Vec<_> = (0..11000).map(|_| [rng.f() - 0.5, rng.f() - 0.5]).collect();
        let x: Vec<_> = (0..567).map(|_| rng.f() - 0.5).collect();
        for block in [17, 64, 480] {
            let mut c = Conv::new(&ir);
            for chunk in (0..12000).collect::<Vec<usize>>().chunks(block) {
                for &i in chunk {
                    let y = c.run(*x.get(i).unwrap_or(&0.));
                    for side in 0..2 {
                        let refy: f32 = x
                            .iter()
                            .enumerate()
                            .take(i + 1)
                            .filter_map(|(j, a)| ir.get(i - j).map(|h| a * h[side]))
                            .sum();
                        assert!((y[side] - refy).abs() < 1e-4, "{i} {refy} {y:?}")
                    }
                }
            }
        }
    }
}
