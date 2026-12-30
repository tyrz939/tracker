//! What a stretch of audio measures (peak, loudness by BS.1770, DC, spectrum, what has folded
//! back) and the WAV writer. Shared by the desktop's command line and the Pentium III build.

use std::io::Write;
use std::path::Path;

use crate::dsp::Rng;
use crate::model::{Instrument, VoiceKind};
use crate::voice::{Prepared, Voice};

/// The rate files are written at.
pub const RATE: u32 = 48_000;

/// What a rendered file measures.
#[derive(Clone, Copy, Debug)]
pub struct Stats {
    pub seconds: f64,
    /// The largest sample, dBFS.
    pub peak_db: f64,
    /// Integrated loudness, LUFS (BS.1770-4, gated).
    pub lufs: f64,
    /// The mean of each side, as a fraction of full scale.
    pub dc: [f64; 2],
    /// The energy over 16 kHz against all of it, dB.
    pub top_db: f64,
    /// The side's energy against the middle's, dB (-inf mono).
    pub side_db: f64,
}

pub(crate) fn db(x: f64) -> f64 {
    20.0 * x.max(1e-12).log10()
}

/// One biquad, direct form 1, in doubles.
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
}

impl Biquad {
    fn new(b: [f64; 3], a: [f64; 2]) -> Biquad {
        Biquad {
            b,
            a,
            x: [0.0; 2],
            y: [0.0; 2],
        }
    }

    fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// Integrated loudness of interleaved stereo at 48 kHz: K-weighting, 400 ms blocks a quarter
/// apart, the absolute gate at -70 and the relative one 10 under.
pub(crate) fn weighted_power(x: &[f32]) -> Vec<f64> {
    let n = x.len() / 2;
    let mut weighted = vec![0.0f64; n];
    for side in 0..2 {
        // The head's shelf, then the 38 Hz high-pass (the standard's 48 kHz coefficients).
        let mut shelf = Biquad::new(
            [
                1.535_124_859_586_97,
                -2.691_696_189_406_38,
                1.198_392_810_852_85,
            ],
            [-1.690_659_293_182_41, 0.732_480_774_215_85],
        );
        let mut hp = Biquad::new(
            [1.0, -2.0, 1.0],
            [-1.990_047_454_833_98, 0.990_072_250_366_21],
        );
        for (i, w) in weighted.iter_mut().enumerate() {
            let y = hp.run(shelf.run(f64::from(x[2 * i + side])));
            *w += y * y;
        }
    }
    weighted
}
pub fn lufs(x: &[f32]) -> f64 {
    let weighted = weighted_power(x);
    let n = weighted.len();
    let block = (0.4 * f64::from(RATE)) as usize;
    let hop = block / 4;
    if n < block {
        return -70.0;
    }
    let mut sums = vec![0.0f64; n + 1];
    for i in 0..n {
        sums[i + 1] = sums[i] + weighted[i];
    }
    let blocks: Vec<f64> = (0..=(n - block) / hop)
        .map(|k| (sums[k * hop + block] - sums[k * hop]) / block as f64)
        .collect();
    let loud = |ms: f64| -0.691 + 10.0 * ms.max(1e-12).log10();
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
    let over: Vec<f64> = blocks
        .iter()
        .copied()
        .filter(|b| loud(*b) > -70.0)
        .collect();
    if over.is_empty() {
        return -70.0;
    }
    let gate = loud(mean(&over)) - 10.0;
    let kept: Vec<f64> = over.into_iter().filter(|b| loud(*b) > gate).collect();
    loud(mean(&kept))
}

/// The loudness of each of `n` equal stretches of interleaved stereo, ungated: the shape of a
/// piece, quiet to loud and back.
pub fn arc(x: &[f32], n: usize) -> Vec<f64> {
    let frames = x.len() / 2;
    (0..n)
        .map(|k| {
            let (a, b) = (frames * k / n, frames * (k + 1) / n);
            let ms = x[2 * a..2 * b]
                .iter()
                .map(|v| f64::from(*v).powi(2))
                .sum::<f64>()
                / (b - a).max(1) as f64;
            10.0 * ms.max(1e-12).log10()
        })
        .collect()
}

/// An in-place radix-2 FFT (the length a power of two).
pub fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -std::f64::consts::TAU / len as f64;
        let (wr, wi) = (ang.cos(), ang.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0, 0.0);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let (tr, ti) = (re[b] * cr - im[b] * ci, re[b] * ci + im[b] * cr);
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                (cr, ci) = (cr * wr - ci * wi, cr * wi + ci * wr);
            }
        }
        len <<= 1;
    }
}

/// The power spectrum of `x` (a power of two long) under a Blackman-Harris window.
pub(crate) fn spectrum(x: &[f32]) -> Vec<f64> {
    let n = x.len();
    let mut re: Vec<f64> = x
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let t = std::f64::consts::TAU * i as f64 / n as f64;
            let w =
                0.35875 - 0.48829 * t.cos() + 0.14128 * (2.0 * t).cos() - 0.01168 * (3.0 * t).cos();
            f64::from(*v) * w
        })
        .collect();
    let mut im = vec![0.0; n];
    fft(&mut re, &mut im);
    (0..n / 2).map(|k| re[k] * re[k] + im[k] * im[k]).collect()
}

/// Measures interleaved stereo.
pub fn stats(x: &[f32]) -> Stats {
    let n = (x.len() / 2).max(1);
    let mut peak = 0.0f64;
    let mut dc = [0.0f64; 2];
    let (mut mid, mut side) = (0.0f64, 0.0f64);
    for f in x.as_chunks::<2>().0 {
        let (l, r) = (f64::from(f[0]), f64::from(f[1]));
        peak = peak.max(l.abs()).max(r.abs());
        dc[0] += l;
        dc[1] += r;
        mid += (l + r) * (l + r);
        side += (l - r) * (l - r);
    }
    // The top of the spectrum, over the whole file in windows of 8192.
    let (mut top, mut all) = (0.0f64, 0.0f64);
    let mono: Vec<f32> = x
        .as_chunks::<2>()
        .0
        .iter()
        .map(|f| 0.5 * (f[0] + f[1]))
        .collect();
    let cut = 16_000 * 8192 / RATE as usize;
    for w in mono.as_chunks::<8192>().0 {
        let p = spectrum(w);
        top += p[cut..].iter().sum::<f64>();
        all += p.iter().sum::<f64>();
    }
    Stats {
        seconds: n as f64 / f64::from(RATE),
        peak_db: db(peak),
        lufs: lufs(x),
        dc: [dc[0] / n as f64, dc[1] / n as f64],
        top_db: 10.0 * (top / all.max(1e-30)).max(1e-12).log10(),
        side_db: 10.0 * (side / mid.max(1e-30)).max(1e-12).log10(),
    }
}

/// Scales `x` toward `target_lufs`, but never so the peak passes `peak_db`. Returns the gain
/// in dB.
pub fn level(x: &mut [f32], target_lufs: f64, peak_db: f64) -> f64 {
    let s = stats(x);
    let gain = (target_lufs - s.lufs).min(peak_db - s.peak_db);
    let g = 10f64.powf(gain / 20.0) as f32;
    for v in x.iter_mut() {
        *v *= g;
    }
    gain
}

/// Writes interleaved stereo as 16-bit PCM, dithered (a triangular hiss a bit deep, so a fade
/// does not grind into the last bit). Returns the samples as written.
pub fn write_wav(path: &Path, x: &[f32]) -> Result<Vec<f32>, String> {
    let mut rng = Rng::new(0x5eed);
    let mut pcm: Vec<i16> = Vec::with_capacity(x.len());
    for v in x {
        let d = rng.f() - rng.f();
        let s = (f64::from(*v) * 32767.0 + f64::from(d)).round();
        pcm.push(s.clamp(-32768.0, 32767.0) as i16);
    }
    let data = pcm.len() as u32 * 2;
    let mut b: Vec<u8> = Vec::with_capacity(44 + data as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&RATE.to_le_bytes());
    b.extend_from_slice(&(RATE * 4).to_le_bytes());
    b.extend_from_slice(&4u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    for s in &pcm {
        b.extend_from_slice(&s.to_le_bytes());
    }
    if let Some(dir) = path.parent()
        && !dir.as_os_str().is_empty()
    {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::File::create(path)
        .and_then(|mut f| f.write_all(&b))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(pcm.iter().map(|s| f32::from(*s) / 32768.0).collect())
}

/// An instrument held still for measuring: one voice, no detune, no sweeps, no vibrato.
fn still(inst: &Instrument) -> Instrument {
    let mut i = inst.clone();
    i.unison = 1;
    i.detune = 0.0;
    i.vibrato = [0.0; 3];
    i.pwm = [0.0; 2];
    i.trem = [0.0; 2];
    i.va.sync_lfo = [0.0; 2];
    i.va.sync_env = 0.0;
    i.va.osc2[1] = 0.0;
    i.va.noise = 0.0;
    i.breath = 0.0;
    if i.voice == VoiceKind::Ens {
        i.ens.players = 1;
        i.ens.drift = 0.0;
        i.ens.stagger_ms = 0.0;
        i.ens.bright = 0.0;
        i.ens.attack = [0.0; 4];
        // Measure steady-state oscillator aliasing past the attack, without the attack-to-decay
        // corner ringing the resonant body filters inside the FFT window.
        i.env = crate::model::Env {
            a: 2.0,
            d: 100.0,
            s: 1.0,
            r: 100.0,
        };
    }
    if let Some(f) = &mut i.filter {
        f.lfo = [0.0; 2];
    }
    for op in &mut i.ops {
        op.detune = 0.0;
    }
    i
}

/// Whether a still note of the instrument is periodic at its own pitch (whole-number ratios).
#[cfg(feature = "orch")]
pub(crate) fn periodic(i: &Instrument) -> bool {
    let whole = |x: f32| (x - x.round()).abs() < 1e-3;
    match i.voice {
        VoiceKind::Dx => i.ops.iter().all(|o| o.fixed <= 0.0 && whole(o.ratio * 2.0)),
        VoiceKind::Va => whole(i.va.osc2[0]) || i.va.osc2[2] <= 0.0,
        VoiceKind::Ens => true,
        VoiceKind::Sample => false,
        _ => false,
    }
}

/// The energy between the harmonics of a held note at `midi`, against the energy on them, in
/// dB, under 16 kHz: what has folded back.
pub fn fold_db(inst: &Instrument, midi: f32) -> f64 {
    let sr = RATE as f32;
    let i = still(inst);
    // A half-ratio operator makes the wave periodic an octave down.
    let half = i
        .ops
        .iter()
        .any(|o| (o.ratio - o.ratio.round()).abs() > 1e-3)
        || (i.va.osc2[2] > 0.0 && i.va.osc2[0] < 0.0);
    let hz = crate::dsp::midi_hz(midi);
    let base = if half { hz * 0.5 } else { hz };
    let base = if i.va.sub > 0.0 && i.voice == VoiceKind::Va {
        base * 0.5
    } else {
        base
    };
    let prep = Prepared::new(i);
    let mut v = Voice::new(&prep, 0, 0, hz, 1.0, 0.0, 0, None, sr, 11, 0.0);
    const N: usize = 16_384;
    // Past the attack, while the note still rings.
    let lead = (0.04 * sr) as usize;
    let mut bufs = vec![vec![0.0f32; lead + N]; 8];
    {
        let [a, b, c, d, e, f, g, h] = &mut bufs[..] else {
            unreachable!()
        };
        v.render(&prep, sr, [a, b, c, d, e, f, g, h]);
    }
    let p = spectrum(&bufs[0][lead..]);
    let bin = f64::from(sr) / N as f64;
    let (mut on, mut off) = (0.0f64, 0.0f64);
    for (k, e) in p.iter().enumerate() {
        let f = k as f64 * bin;
        if !(40.0..16_000.0).contains(&f) {
            continue;
        }
        let h = (f / f64::from(base)).round().max(1.0);
        if (f - h * f64::from(base)).abs() < 6.0 * bin {
            on += e;
        } else {
            off += e;
        }
    }
    10.0 * (off / on.max(1e-30)).max(1e-14).log10()
}

/// How far `b` is from `a`, both interleaved stereo of one length.
#[cfg(feature = "p3")]
#[derive(Clone, Copy, Debug)]
pub struct Difference {
    /// The energy of `a` over that of what is left when `b` is taken from it, dB.
    pub snr_db: f64,
    /// The same for the worst second that is not all but silent.
    pub worst_db: f64,
    /// The same over the size of the spectrum alone, 8192 samples at a time: what is left when
    /// a phase that has crept apart is forgiven, as an ear does.
    pub spectral_db: f64,
    /// Full scale over the difference's own level: how far down the error lies.
    pub floor_db: f64,
    /// `b`'s level and peak over `a`'s, dB.
    pub rms_db: f64,
    pub peak_db: f64,
    /// Samples of `b` at or over full scale.
    pub clipped: usize,
}

#[cfg(feature = "p3")]
pub fn difference(a: &[f32], b: &[f32]) -> Difference {
    let n = a.len().min(b.len());
    let (a, b) = (&a[..n], &b[..n]);
    let power = |x: &mut dyn Iterator<Item = f64>| x.map(|x| x * x).sum::<f64>();
    let of = |x: &[f32]| power(&mut x.iter().map(|&x| f64::from(x)));
    let apart = |a: &[f32], b: &[f32]| {
        power(&mut a.iter().zip(b).map(|(&a, &b)| f64::from(a) - f64::from(b)))
    };
    let ratio = |s: f64, e: f64| 10.0 * (s.max(1e-30) / e.max(1e-30)).log10();
    let second = 2 * RATE as usize;
    let worst_db = a
        .chunks(second)
        .zip(b.chunks(second))
        .filter(|(a, _)| of(a) / a.len() as f64 > 1e-6)
        .map(|(a, b)| ratio(of(a), apart(a, b)))
        .fold(f64::INFINITY, f64::min);
    const N: usize = 8192;
    let (mut s, mut e) = (0.0, 0.0);
    let bins = |x: &[f32]| {
        let mut re: Vec<f64> = x
            .chunks_exact(2)
            .enumerate()
            .map(|(i, x)| {
                let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / N as f64).cos();
                w * 0.5 * (f64::from(x[0]) + f64::from(x[1]))
            })
            .collect();
        let mut im = vec![0.0; N];
        fft(&mut re, &mut im);
        (0..N / 2).map(|i| re[i].hypot(im[i])).collect::<Vec<f64>>()
    };
    for (a, b) in a.chunks_exact(2 * N).zip(b.chunks_exact(2 * N)) {
        for (a, b) in bins(a).iter().zip(bins(b)) {
            s += a * a;
            e += (a - b) * (a - b);
        }
    }
    let top = |x: &[f32]| x.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    Difference {
        snr_db: ratio(of(a), apart(a, b)),
        worst_db,
        spectral_db: ratio(s, e),
        floor_db: ratio(n as f64, apart(a, b)),
        rms_db: ratio(of(b), of(a)),
        peak_db: db(f64::from(top(b))) - db(f64::from(top(a))),
        clipped: b.iter().filter(|x| x.abs() >= 1.0).count(),
    }
}
