//! Songs to files, and what a file measures: `tracker render SONG OUT.wav` plays a song through
//! once, offline, and writes 48 kHz 16-bit stereo; it prints the peak, the loudness (BS.1770),
//! the DC and how much of the energy sits at the very top. `tracker alias` plays the `dx` and
//! `va` instruments high and reports what lands between their harmonics (a fold). `tracker
//! list` and `tracker check` name the songs and whatever is wrong with them.

use std::io::Write;
use std::path::Path;

use crate::dsp::Rng;
use crate::engine::{self, Engine};
use crate::model::{Instrument, Library, VoiceKind, check};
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

fn db(x: f64) -> f64 {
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
fn weighted_power(x: &[f32]) -> Vec<f64> {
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
fn spectrum(x: &[f32]) -> Vec<f64> {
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

/// Plays `song` of `lib` through once and lets it ring out: interleaved stereo at [`RATE`].
pub fn play_once(lib: &Library, song: usize, seed: u32) -> Vec<f32> {
    run_once(lib, song, seed, true).unwrap().0
}
fn run_once(lib: &Library, song: usize, seed: u32, allow: bool) -> Result<(Vec<f32>, f32), String> {
    let mut lib = lib.clone();
    lib.songs[song].looped = false;
    let mut e = Engine::new(&lib, RATE as f32, seed);
    run_with_engine(&mut e, &lib, song, None, allow, true)
}

fn run_with_engine(
    e: &mut Engine,
    lib: &Library,
    song: usize,
    solo: Option<usize>,
    allow: bool,
    announce_hall: bool,
) -> Result<(Vec<f32>, f32), String> {
    // The master as loud as it goes: the file's level is set afterwards.
    e.set_master(1.0);
    e.play(song);
    if let Some(track) = solo {
        e.toggle_solo(track);
    }
    if !e.asset_errors.is_empty() {
        let msg = e.asset_errors.join("\n");
        if !allow {
            return Err(format!(
                "{msg}\nRun python tools/bake_orch2.py or use --allow-fallback"
            ));
        }
        eprintln!("{msg}");
    }
    if announce_hall && let Some(h) = &lib.songs[song].hall {
        let measured = h.ir.as_deref().filter(|_| {
            !e.asset_errors
                .iter()
                .any(|msg| msg.contains("procedural hall"))
        });
        println!("Hall IR {}", measured.unwrap_or("seeded concert hall"));
    }
    let mut out: Vec<f32> = Vec::new();
    let mut quiet = 0;
    // Ten minutes at most, and until the tail has been under -80 dB for a second.
    while out.len() < 600 * 2 * RATE as usize {
        let chunk = e.render_secs(0.25);
        if let Some((i, midi, art)) = e.missing.take() {
            let msg = format!(
                "{}: no recorded @{art} for MIDI {midi}",
                lib.instruments[i].name
            );
            if !allow {
                return Err(msg);
            }
            eprintln!("{msg}");
        }
        let peak = chunk.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        out.extend_from_slice(&chunk);
        if e.playing() || peak > 1e-4 {
            quiet = 0;
        } else {
            quiet += 1;
            if quiet >= 4 {
                break;
            }
        }
    }
    // The quiet second goes, but for a tenth; the end fades over it.
    let keep = out.len().saturating_sub(2 * (RATE as usize * 9 / 10));
    out.truncate(keep.max(2));
    let fade = (RATE as usize / 10).min(out.len() / 2);
    let frames = out.len() / 2;
    for k in 0..fade {
        let g = k as f32 / fade as f32;
        let f = frames - 1 - k;
        out[2 * f] *= g;
        out[2 * f + 1] *= g;
    }
    Ok((out, e.reduction))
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
fn periodic(i: &Instrument) -> bool {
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

/// EBU-style 3 s short-term loudness, absolute and relative gates, 10th to 95th percentile.
fn range(x: &[f32]) -> f64 {
    let power = weighted_power(x);
    let hop = RATE as usize;
    let mut windows: Vec<_> = power
        .windows(3 * hop)
        .step_by(hop)
        .map(|v| v.iter().sum::<f64>() / v.len() as f64)
        .filter(|&p| p > 10f64.powf((-70. + 0.691) / 10.))
        .collect();
    let gate = windows.iter().sum::<f64>() / windows.len().max(1) as f64 * 0.01;
    windows.retain(|&p| p >= gate);
    windows.sort_by(f64::total_cmp);
    if windows.is_empty() {
        return 0.;
    }
    let q = |percent| windows[(windows.len() - 1) * percent / 100usize];
    10. * (q(95usize) / q(10usize)).log10()
}
fn report(x: &[f32], reduction: f32) {
    let s = stats(x);
    let mut energy = [0.; 2];
    let mut cross = 0.;
    for lr in x.as_chunks::<2>().0 {
        for i in 0..2 {
            energy[i] += f64::from(lr[i]).powi(2)
        }
        cross += f64::from(lr[0]) * f64::from(lr[1]);
    }
    let rms = (energy.iter().sum::<f64>() / x.len() as f64).sqrt();
    let correlation = cross / (energy[0] * energy[1]).sqrt().max(1e-20);
    let mut peak = x.iter().fold(0f32, |p, v| p.max(v.abs()));
    // Fourfold windowed-sinc interpolation, including the original sample peaks.
    for phase in 1..4 {
        let mut taps = [0f32; 24];
        for (i, v) in taps.iter_mut().enumerate() {
            let t = std::f32::consts::PI * (i as f32 - 11. - phase as f32 / 4.);
            *v = t.sin() / t * (0.5 + 0.5 * (t / 12.).cos())
        }
        for w in x.windows(47) {
            let mut v = 0.;
            for (i, k) in taps.iter().enumerate() {
                v += k * w[i * 2]
            }
            peak = peak.max(v.abs());
        }
    }
    let mut bands = [0.; 4];
    for chunk in x.as_chunks::<16384>().0 {
        let mono: Vec<_> = chunk
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| p[0] + p[1])
            .collect();
        for (k, p) in spectrum(&mono).iter().enumerate() {
            bands[match k * 48000 / 8192 {
                0..120 => 0,
                120..500 => 1,
                500..4000 => 2,
                _ => 3,
            }] += p
        }
    }
    let total = bands.iter().sum::<f64>().max(1e-30);
    println!(
        "{:.2} s, {:.2} LUFS, LRA {:.2} LU, crest {:.2} dB, sample {:.2} dBFS, estimated 4x true peak {:.2} dBTP, max limiter GR {:.2} dB",
        s.seconds,
        s.lufs,
        range(x),
        s.peak_db - db(rms),
        s.peak_db,
        db(peak.into()),
        -db((1. - reduction).into())
    );
    println!(
        "DC {:.7} {:.7}, side {:.2} dB, correlation {:.3}, above 16 kHz {:.2} dB",
        s.dc[0], s.dc[1], s.side_db, correlation, s.top_db
    );
    println!(
        "Power below 120 / 500 / 4000 / 24000 Hz by band (%) {:.2?}",
        bands.map(|p| 100. * p / total)
    );
    println!("Twelfths dB RMS {:.1?}", arc(x, 12));
}

fn flag(args: &mut Vec<String>, name: &str) -> bool {
    let at = args.iter().position(|a| a == name);
    if let Some(k) = at {
        args.remove(k);
    }
    at.is_some()
}

fn value(args: &mut Vec<String>, name: &str) -> Result<Option<f64>, String> {
    let Some(k) = args.iter().position(|a| a == name) else {
        return Ok(None);
    };
    if k + 1 >= args.len() {
        return Err(format!("{name} needs a number"));
    }
    let v = args[k + 1]
        .parse::<f64>()
        .map_err(|_| format!("{name} {}: not a number", args[k + 1]))?;
    args.drain(k..=k + 1);
    Ok(Some(v))
}

fn check_assets(lib: &Library, strict: bool) -> Result<(), String> {
    let mut seen = std::collections::BTreeSet::new();
    if strict {
        for h in lib.songs.iter().filter_map(|s| s.hall.as_ref()) {
            if let Some(ir) = &h.ir {
                let path = crate::pack::locate(ir).ok_or_else(|| format!("missing IR {ir}"))?;
                crate::pack::read(&path)?;
            }
        }
    }
    for p in lib.instruments.iter().filter_map(|i| i.sample.as_ref()) {
        if !seen.insert(&p.pack) {
            continue;
        }
        match crate::pack::Manifest::open(&p.pack) {
            Ok((dir, m)) => {
                println!("{}: {} recordings", dir.display(), m.zone.len());
                if strict {
                    let mut loaded = std::collections::BTreeSet::new();
                    for spec in lib
                        .instruments
                        .iter()
                        .filter_map(|i| i.sample.as_ref())
                        .filter(|s| s.pack == p.pack)
                    {
                        if loaded.insert(&spec.id) {
                            m.load(&dir, spec)?;
                        }
                    }
                }
                let mut coverage = std::collections::BTreeMap::new();
                for z in &m.zone {
                    let r = coverage.entry((&z.id, &z.art)).or_insert((127, 0, 0));
                    r.0 = r.0.min(z.lo);
                    r.1 = r.1.max(z.hi);
                    r.2 += 1;
                }
                for ((name, art), (lo, hi, n)) in coverage {
                    println!("{name} @{art} MIDI {lo}-{hi} ({n} WAVs)")
                }
            }
            Err(e) if strict => return Err(e),
            Err(e) => println!("{e}, using procedural fallbacks"),
        }
    }

    Ok(())
}

fn str_value(args: &mut Vec<String>, name: &str) -> Result<Option<String>, String> {
    let Some(k) = args.iter().position(|a| a == name) else {
        return Ok(None);
    };
    if k + 1 >= args.len() {
        return Err(format!("{name} needs a value"));
    }
    let v = args[k + 1].clone();
    args.drain(k..=k + 1);
    Ok(Some(v))
}

fn parse_bar_range(s: &str) -> Result<(u32, u32), String> {
    if let Some((a, b)) = s.split_once('-').or_else(|| s.split_once(':')) {
        let lo: u32 = a
            .trim()
            .parse()
            .map_err(|_| format!("--bars {s:?}: expected A-B"))?;
        let hi: u32 = b
            .trim()
            .parse()
            .map_err(|_| format!("--bars {s:?}: expected A-B"))?;
        if lo == 0 || hi < lo {
            return Err(format!("--bars {s:?}: bars are 1-indexed with start <= end"));
        }
        Ok((lo, hi))
    } else {
        let b: u32 = s
            .trim()
            .parse()
            .map_err(|_| format!("--bars {s:?}: expected N or A-B"))?;
        if b == 0 {
            return Err("--bars: bars are 1-indexed".into());
        }
        Ok((b, b))
    }
}

fn find_source_toml(song_name: &str) -> Option<String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
    for sub in ["orch2", "boot2", "orch", "sketch", "music"] {
        let dir = root.join(sub);
        let direct = dir.join(format!("{song_name}.toml"));
        if let Ok(text) = std::fs::read_to_string(&direct) {
            return Some(text);
        }
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for e in entries.flatten() {
                let p = e.path();
                if p.extension().is_some_and(|x| x == "toml")
                    && p.file_name().is_some_and(|n| n != "instruments.toml")
                    && let Ok(text) = std::fs::read_to_string(&p)
                    && text.lines().any(|l| {
                        let t = l.trim();
                        t == format!("name = \"{song_name}\"")
                    })
                {
                    return Some(text);
                }
            }
        }
    }
    None
}

fn load_target(
    lib: &mut Library,
    file: Option<&str>,
    name: Option<&str>,
) -> Result<(usize, Option<String>), String> {
    if let Some(path) = file {
        let raw = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        let song = engine::read_song(&raw).map_err(|e| format!("{path}: {e}"))?;
        let probe = Library {
            instruments: lib.instruments.clone(),
            songs: vec![song.clone()],
        };
        let errs = check(&probe);
        if !errs.is_empty() {
            return Err(errs.join("\n"));
        }
        let idx = lib.songs.len();
        lib.songs.push(song);
        Ok((idx, Some(raw)))
    } else {
        let name = name.ok_or("missing song name (or pass --file PATH)")?;
        let idx = lib
            .songs
            .iter()
            .position(|s| s.name == name)
            .ok_or_else(|| format!("no song {name} (try `list`)"))?;
        let raw = find_source_toml(name);
        Ok((idx, raw))
    }
}

struct SectionSpan {
    form_pos: usize,
    name: String,
    start_frame: usize,
    end_frame: usize,
    /// `(bar_1_indexed, start_frame)` in order.
    bars: Vec<(u32, usize)>,
    max_reduction: f32,
    track_energy: Vec<f64>,
    track_active_frames: Vec<usize>,
}

struct SectionedRender {
    audio: Vec<f32>,
    reduction: f32,
    sections: Vec<SectionSpan>,
    tail_start_frame: usize,
}

fn band_percents(x: &[f32]) -> [f64; 4] {
    let mut bands = [0.0f64; 4];
    for chunk in x.as_chunks::<16384>().0 {
        let mono: Vec<_> = chunk
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| p[0] + p[1])
            .collect();
        for (k, p) in spectrum(&mono).iter().enumerate() {
            bands[match k * 48000 / 8192 {
                0..120 => 0,
                120..500 => 1,
                500..4000 => 2,
                _ => 3,
            }] += p;
        }
    }
    let total = bands.iter().sum::<f64>();
    if total <= 1e-30 && x.len() >= 256 {
        // Fallback for very short sections (< 0.17s).
        let mono: Vec<f32> = x.as_chunks::<2>().0.iter().map(|p| p[0] + p[1]).collect();
        let n = mono.len().next_power_of_two() / 2;
        if n >= 64 {
            let mut pad = mono[..n].to_vec();
            pad.resize(8192, 0.0);
            for (k, p) in spectrum(&pad).iter().enumerate() {
                bands[match k * 48000 / 8192 {
                    0..120 => 0,
                    120..500 => 1,
                    500..4000 => 2,
                    _ => 3,
                }] += p;
            }
        }
    }
    let total = bands.iter().sum::<f64>().max(1e-30);
    bands.map(|p| 100.0 * p / total)
}

fn stereo_corr(x: &[f32]) -> f64 {
    let mut energy = [0.0f64; 2];
    let mut cross = 0.0f64;
    for lr in x.as_chunks::<2>().0 {
        energy[0] += f64::from(lr[0]).powi(2);
        energy[1] += f64::from(lr[1]).powi(2);
        cross += f64::from(lr[0]) * f64::from(lr[1]);
    }
    cross / (energy[0] * energy[1]).sqrt().max(1e-20)
}

/// Renders `song` through once while recording exact section/bar frame boundaries and
/// simultaneous pre-master track energy per section.
fn run_sectioned(
    lib: &Library,
    song: usize,
    seed: u32,
    allow: bool,
    solo_names: &[String],
    mute_names: &[String],
) -> Result<SectionedRender, String> {
    let mut lib = lib.clone();
    lib.songs[song].looped = false;
    let ntr = lib.songs[song].tracks.len();
    let track_names: Vec<String> = lib.songs[song].tracks.iter().map(|t| t.name.clone()).collect();
    let mut e = Engine::new(&lib, RATE as f32, seed);
    e.set_master(1.0);
    e.play(song);
    e.enable_track_meters();

    for name in solo_names {
        let ti = track_names
            .iter()
            .position(|t| t == name)
            .ok_or_else(|| format!("--solo: no track {name:?}"))?;
        e.toggle_solo(ti);
    }
    for name in mute_names {
        let ti = track_names
            .iter()
            .position(|t| t == name)
            .ok_or_else(|| format!("--mute: no track {name:?}"))?;
        e.toggle_mute(ti);
    }

    if !e.asset_errors.is_empty() {
        let msg = e.asset_errors.join("\n");
        if !allow {
            return Err(format!(
                "{msg}\nRun python tools/bake_orch2.py or use --allow-fallback"
            ));
        }
        eprintln!("{msg}");
    }
    if let Some(h) = &lib.songs[song].hall {
        let measured = h.ir.as_deref().filter(|_| {
            !e.asset_errors
                .iter()
                .any(|msg| msg.contains("procedural hall"))
        });
        println!("Hall IR {}", measured.unwrap_or("seeded concert hall"));
    }

    let sec_names: Vec<String> = lib.songs[song].sections.keys().cloned().collect();
    let sec_bars: Vec<u32> = lib.songs[song]
        .sections
        .values()
        .map(|s| lib.songs[song].sec_bar(s))
        .collect();

    // 768 frames = 12 * BLOCK (16 ms) — exact multiple of BLOCK so audio is bit-identical.
    const CHUNK_FRAMES: usize = engine::BLOCK * 12;
    let mut chunk = vec![0.0f32; CHUNK_FRAMES * 2];
    let mut out: Vec<f32> = Vec::new();
    let mut sections: Vec<SectionSpan> = Vec::new();
    let mut max_red_all = 0.0f32;
    let mut quiet_frames = 0usize;
    let mut tail_start_frame = None;
    let max_samples = 600 * 2 * RATE as usize;

    while out.len() < max_samples {
        let frame_before = out.len() / 2;
        if let Some(snap) = e.playhead() {
            let sname = sec_names
                .get(snap.section)
                .cloned()
                .unwrap_or_else(|| format!("S{}", snap.section));
            let bar_steps = sec_bars.get(snap.section).copied().unwrap_or(16).max(1);
            let bar_num = snap.step / bar_steps + 1;
            let new_sec = sections
                .last()
                .is_none_or(|last| last.form_pos != snap.form_pos || last.name != sname);
            if new_sec {
                if let Some(prev) = sections.last_mut() {
                    prev.end_frame = frame_before;
                }
                sections.push(SectionSpan {
                    form_pos: snap.form_pos,
                    name: sname,
                    start_frame: frame_before,
                    end_frame: frame_before,
                    bars: vec![(bar_num, frame_before)],
                    max_reduction: 0.0,
                    track_energy: vec![0.0; ntr],
                    track_active_frames: vec![0; ntr],
                });
            } else if let Some(cur) = sections.last_mut()
                && cur.bars.last().is_none_or(|&(b, _)| b != bar_num)
            {
                cur.bars.push((bar_num, frame_before));
            }
        } else if tail_start_frame.is_none() {
            tail_start_frame = Some(frame_before);
            if let Some(prev) = sections.last_mut() {
                prev.end_frame = frame_before;
            }
        }

        e.render(&mut chunk);
        if let Some((i, midi, art)) = e.missing.take() {
            let msg = format!(
                "{}: no recorded @{art} for MIDI {midi}",
                lib.instruments[i].name
            );
            if !allow {
                return Err(msg);
            }
            eprintln!("{msg}");
        }

        let red = e.take_reduction();
        max_red_all = max_red_all.max(red);
        let energy = e.take_track_energy();
        if tail_start_frame.is_none()
            && let Some(cur) = sections.last_mut()
        {
            cur.max_reduction = cur.max_reduction.max(red);
            for ((dst, act), &src) in cur
                .track_energy
                .iter_mut()
                .zip(&mut cur.track_active_frames)
                .zip(&energy)
            {
                *dst += src;
                if src / CHUNK_FRAMES as f64 > 1e-8 {
                    *act += CHUNK_FRAMES;
                }
            }
        }

        let peak = chunk.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        out.extend_from_slice(&chunk);
        if e.playing() || peak > 1e-4 {
            quiet_frames = 0;
        } else {
            quiet_frames += CHUNK_FRAMES;
            if quiet_frames >= RATE as usize {
                break;
            }
        }
    }

    let keep = out.len().saturating_sub(2 * (RATE as usize * 9 / 10));
    out.truncate(keep.max(2));
    let frames = out.len() / 2;
    let fade = (RATE as usize / 10).min(frames);
    for k in 0..fade {
        let g = k as f32 / fade as f32;
        let f = frames - 1 - k;
        out[2 * f] *= g;
        out[2 * f + 1] *= g;
    }

    let tail_start = tail_start_frame.unwrap_or(frames).min(frames);
    if let Some(last) = sections.last_mut()
        && last.end_frame <= last.start_frame
    {
        last.end_frame = tail_start;
    }

    Ok(SectionedRender {
        audio: out,
        reduction: max_red_all,
        sections,
        tail_start_frame: tail_start,
    })
}

fn print_sections_qa(
    sr: &SectionedRender,
    gain_db: f64,
    track_names: &[String],
    resolved: &crate::score::ResolvedSong,
    raw_toml: Option<&str>,
) {
    let g_lin = 10f64.powf(gain_db / 20.0);
    let g2 = g_lin * g_lin;
    println!(
        "\n{:<14} {:>6} {:>5} {:>7} {:>7} {:>6} {:>17} {:>6}  Top-3 tracks (dB RMS)",
        "Section", "Start", "Dur", "LUFS", "Peak", "LimGR", "Low/Mid/Hi/Air%", "Corr"
    );
    let mut metrics = Vec::new();
    for sec in &sr.sections {
        let a = (sec.start_frame * 2).min(sr.audio.len());
        let b = (sec.end_frame * 2).min(sr.audio.len());
        if b <= a {
            continue;
        }
        let slice = &sr.audio[a..b];
        let st = stats(slice);
        let bands = band_percents(slice);
        let corr = stereo_corr(slice);
        let frames = (sec.end_frame - sec.start_frame).max(1) as f64;
        let mut tracks: Vec<(String, f64)> = track_names
            .iter()
            .zip(&sec.track_energy)
            .filter_map(|(n, &e)| {
                let rms = ((e * g2) / frames).sqrt();
                if rms > 1e-6 {
                    Some((n.clone(), db(rms)))
                } else {
                    None
                }
            })
            .collect();
        tracks.sort_by(|x, y| y.1.total_cmp(&x.1));
        let mut track_active_db = std::collections::BTreeMap::new();
        for ((n, &e), &af) in track_names
            .iter()
            .zip(&sec.track_energy)
            .zip(&sec.track_active_frames)
        {
            if af > 0 {
                let rms = ((e * g2) / af as f64).sqrt();
                if rms > 1e-6 {
                    track_active_db.insert(n.clone(), db(rms));
                }
            }
        }
        let mut score_active = std::collections::BTreeSet::new();
        if let Some(rsec) = resolved.sections.get(sec.form_pos) {
            for (ti, n) in track_names.iter().enumerate() {
                if rsec.grid.get(ti).is_some_and(|r| r.iter().any(|s| s.active)) {
                    score_active.insert(n.clone());
                }
            }
        }
        let top3 = tracks
            .iter()
            .take(3)
            .map(|(n, d)| format!("{n}({d:.0})"))
            .collect::<Vec<_>>()
            .join(" ");
        let start_s = sec.start_frame as f64 / f64::from(RATE);
        println!(
            "{:<14} {:>2}:{:04.1} {:>4.1}s {:>7.1} {:>7.1} {:>6.2} {:>3.0}/{:>3.0}/{:>3.0}/{:>3.1}   {:>6.2}  {}",
            sec.name,
            (start_s / 60.0).floor() as u32,
            start_s % 60.0,
            st.seconds,
            st.lufs,
            st.peak_db,
            -db(f64::from(1.0 - sec.max_reduction)),
            bands[0],
            bands[1],
            bands[2],
            bands[3],
            corr,
            top3
        );
        metrics.push(crate::score::SectionMetric {
            name: sec.name.clone(),
            lufs: st.lufs,
            track_rms_db: tracks,
            track_active_db,
            score_active,
        });
    }
    let tail_a = (sr.tail_start_frame * 2).min(sr.audio.len());
    if tail_a + 2 < sr.audio.len() {
        let slice = &sr.audio[tail_a..];
        let st = stats(slice);
        let start_s = sr.tail_start_frame as f64 / f64::from(RATE);
        println!(
            "{:<14} {:>2}:{:04.1} {:>4.1}s {:>7.1} {:>7.1}",
            "(tail)",
            (start_s / 60.0).floor() as u32,
            start_s % 60.0,
            st.seconds,
            st.lufs,
            st.peak_db
        );
    }

    if let Some(raw) = raw_toml {
        let intents = crate::score::parse_intents(raw);
        let notes = crate::score::check_intents(&intents, &metrics);
        if !notes.is_empty() {
            println!("\nIntent arc check:");
            for n in notes {
                println!("{n}");
            }
        }
    }
}

/// Where the whole mix falls away faster than a hall lets it: (seconds, decibels lost in 0.2 s).
/// A phrase end in a real room keeps its reverberation, so 8 dB is already a chopped note.
fn abrupt_endings(x: &[f32]) -> Vec<(f64, f64)> {
    let win = RATE as usize / 50;
    let level: Vec<f64> = x
        .chunks_exact(2 * win)
        .map(|c| c.iter().map(|&v| f64::from(v).powi(2)).sum::<f64>() / c.len() as f64)
        .collect();
    let mean = |a: usize, b: usize| level[a..b].iter().sum::<f64>() / (b - a) as f64;
    let mut drops: Vec<(usize, f64)> = (5..level.len().saturating_sub(10))
        .filter_map(|i| {
            let before = 10. * mean(i - 5, i).max(1e-12).log10();
            let after = 10. * mean(i + 5, i + 10).max(1e-12).log10();
            (before > -48. && before - after >= 8.).then_some((i, before - after))
        })
        .collect();
    drops.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut kept: Vec<(usize, f64)> = vec![];
    for (i, d) in drops {
        if kept.iter().all(|k| k.0.abs_diff(i) > 25) {
            kept.push((i, d))
        }
    }
    kept.into_iter().map(|(i, d)| (i as f64 / 50., d)).collect()
}

fn print_endings(sr: &SectionedRender, gain_db: f64) {
    let g = 10f64.powf(gain_db / 20.) as f32;
    let audio: Vec<f32> = sr.audio.iter().map(|v| v * g).collect();
    let drops = abrupt_endings(&audio);
    if drops.is_empty() {
        println!("\nEndings: none falls 8 dB or more in 0.2 s");
        return;
    }
    println!("\nEndings that fall 8 dB or more in 0.2 s (a dry hall, or every part stopping at once):");
    for (at, d) in drops.iter().take(8) {
        let frame = (at * f64::from(RATE)) as usize;
        let name = sr
            .sections
            .iter()
            .find(|s| (s.start_frame..s.end_frame).contains(&frame))
            .map_or("(tail)", |s| s.name.as_str());
        println!("  {:>2}:{:04.1} {name:<14} -{d:.1} dB", (at / 60.) as u32, at % 60.);
    }
}

fn print_balance(sr: &SectionedRender, gain_db: f64, track_names: &[String]) {
    let g_lin = 10f64.powf(gain_db / 20.0);
    let g2 = g_lin * g_lin;
    print!("\n{:<12}", "Track \\ Sec");
    for sec in &sr.sections {
        let lbl: String = sec.name.chars().take(7).collect();
        print!(" {:>7}", lbl);
    }
    println!(" {:>7}", "TOTAL");

    let total_frames = sr.tail_start_frame.max(1) as f64;
    for (ti, name) in track_names.iter().enumerate() {
        print!("{:<12}", name);
        let mut sum_e = 0.0f64;
        for sec in &sr.sections {
            let e = sec.track_energy.get(ti).copied().unwrap_or(0.0);
            sum_e += e;
            let frames = (sec.end_frame.saturating_sub(sec.start_frame)).max(1) as f64;
            let rms = ((e * g2) / frames).sqrt();
            if rms > 1e-5 {
                print!(" {:>7.1}", db(rms));
            } else {
                print!(" {:>7}", ".");
            }
        }
        let tot_rms = ((sum_e * g2) / total_frames).sqrt();
        if tot_rms > 1e-5 {
            println!(" {:>7.1}", db(tot_rms));
        } else {
            println!(" {:>7}", "SILENT");
        }
    }
}

/// The command line: `list`, `check`, `score`, `roll`, `lint`, `qa`, `balance`, `review`,
/// `render`, `stems`, `alias`, `levels`. `--live` reads files from the source tree;
/// `--file PATH` loads a standalone draft `.toml` against the library's instruments.
pub fn main(mut args: Vec<String>) -> Result<(), String> {
    let allow = flag(&mut args, "--allow-fallback");
    let strict = flag(&mut args, "--strict");
    let live = flag(&mut args, "--live");
    let file_opt = str_value(&mut args, "--file")?;
    let mut lib = if live {
        engine::library_live(Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/data/sketch"
        )))?
    } else {
        engine::library()
    };
    let errs = check(&lib);
    match args.first().map(String::as_str) {
        Some("list") => {
            for s in &lib.songs {
                println!("{:<24} {}", s.name, s.mood);
            }
            Ok(())
        }
        Some("check") => {
            if let Some(path) = file_opt.as_deref() {
                let (idx, _) = load_target(&mut lib, Some(path), None)?;
                println!("{} ({path}): sound", lib.songs[idx].name);
                return Ok(());
            }
            check_assets(&lib, strict && !allow)?;
            for e in &errs {
                println!("{e}");
            }
            if errs.is_empty() {
                println!(
                    "{} songs, {} instruments: sound",
                    lib.songs.len(),
                    lib.instruments.len()
                );
                Ok(())
            } else {
                Err(format!("{} things wrong", errs.len()))
            }
        }
        Some("score") => {
            let seed = value(&mut args, "--seed")?.unwrap_or(1.0) as u32;
            let bars = str_value(&mut args, "--bars")?
                .as_deref()
                .map(parse_bar_range)
                .transpose()?;
            let (name, sec) = if file_opt.is_some() {
                (None, args.get(1).map(String::as_str))
            } else {
                (args.get(1).map(String::as_str), args.get(2).map(String::as_str))
            };
            let (song, _) = load_target(&mut lib, file_opt.as_deref(), name)?;
            let resolved = crate::score::resolve_song(&lib, song, seed);
            print!("{}", crate::score::format_score(&resolved, sec, bars));
            Ok(())
        }
        Some("roll") => {
            let seed = value(&mut args, "--seed")?.unwrap_or(1.0) as u32;
            let (name, sec) = if file_opt.is_some() {
                (None, args.get(1).map(String::as_str))
            } else {
                (args.get(1).map(String::as_str), args.get(2).map(String::as_str))
            };
            let (song, _) = load_target(&mut lib, file_opt.as_deref(), name)?;
            let resolved = crate::score::resolve_song(&lib, song, seed);
            print!("{}", crate::score::format_roll(&resolved, sec));
            Ok(())
        }
        Some("lint") => {
            let seeds: Vec<u32> = if let Some(s) = str_value(&mut args, "--seeds")? {
                s.split(',')
                    .map(|p| p.trim().parse::<u32>().map_err(|_| format!("bad seed {p:?}")))
                    .collect::<Result<Vec<_>, _>>()?
            } else {
                vec![value(&mut args, "--seed")?.unwrap_or(1.0) as u32]
            };
            let name = if file_opt.is_some() {
                None
            } else {
                args.get(1).map(String::as_str)
            };
            let (song, raw) = load_target(&mut lib, file_opt.as_deref(), name)?;
            let mut total_errors = 0usize;
            for seed in seeds {
                let resolved = crate::score::resolve_song(&lib, song, seed);
                let rep = crate::score::lint_song(&lib, song, &resolved, raw.as_deref());
                total_errors += rep.errors();
                print!("{}", rep.format(&format!("{} (seed {seed})", lib.songs[song].name)));
            }
            if total_errors > 0 {
                Err(format!("{total_errors} lint error(s)"))
            } else {
                Ok(())
            }
        }
        Some("balance") => {
            if file_opt.is_none() && !errs.is_empty() {
                return Err(errs.join("\n"));
            }
            let seed = value(&mut args, "--seed")?.unwrap_or(1.0) as u32;
            let target = value(&mut args, "--lufs")?.unwrap_or(-15.0);
            let ceiling = value(&mut args, "--peak")?.unwrap_or(-1.5);
            let name = if file_opt.is_some() {
                None
            } else {
                args.get(1).map(String::as_str)
            };
            let (song, _) = load_target(&mut lib, file_opt.as_deref(), name)?;
            let mut sr = run_sectioned(&lib, song, seed, allow, &[], &[])?;
            let gain = level(&mut sr.audio, target, ceiling);
            let names: Vec<String> = lib.songs[song]
                .tracks
                .iter()
                .map(|t| t.name.clone())
                .collect();
            print_balance(&sr, gain, &names);
            Ok(())
        }
        Some("review") => {
            if file_opt.is_none() && !errs.is_empty() {
                return Err(errs.join("\n"));
            }
            let seed = value(&mut args, "--seed")?.unwrap_or(1.0) as u32;
            let target = value(&mut args, "--lufs")?.unwrap_or(-15.0);
            let ceiling = value(&mut args, "--peak")?.unwrap_or(-1.5);
            let name = if file_opt.is_some() {
                None
            } else {
                args.get(1).map(String::as_str)
            };
            let (song, raw) = load_target(&mut lib, file_opt.as_deref(), name)?;
            let resolved = crate::score::resolve_song(&lib, song, seed);
            let rep = crate::score::lint_song(&lib, song, &resolved, raw.as_deref());
            print!("{}", rep.format(&lib.songs[song].name));
            println!();
            print!("{}", crate::score::format_roll(&resolved, None));
            println!();
            let mut sr = run_sectioned(&lib, song, seed, allow, &[], &[])?;
            let gain = level(&mut sr.audio, target, ceiling);
            report(&sr.audio, sr.reduction);
            let names: Vec<String> = lib.songs[song]
                .tracks
                .iter()
                .map(|t| t.name.clone())
                .collect();
            print_sections_qa(&sr, gain, &names, &resolved, raw.as_deref());
            print_endings(&sr, gain);
            print_balance(&sr, gain, &names);
            // For dx/va synth tracks, append a compact foldback/alias check.
            let mut seen_synth = std::collections::BTreeSet::new();
            let mut alias_rows = Vec::new();
            for &ii in &resolved.track_insts {
                let inst = &lib.instruments[ii];
                if matches!(inst.voice, VoiceKind::Dx | VoiceKind::Va)
                    && periodic(inst)
                    && seen_synth.insert(inst.name.clone())
                {
                    let worst = [72.0, 84.0, 92.0, 96.0]
                        .iter()
                        .map(|&m| fold_db(inst, m))
                        .fold(f64::NEG_INFINITY, f64::max);
                    alias_rows.push(format!("{}({worst:.1} dB)", inst.name));
                }
            }
            if !alias_rows.is_empty() {
                println!("\nAlias check (worst C5..C7): {}", alias_rows.join("  "));
            }
            Ok(())
        }
        Some("qa") | Some("render") => {
            let qa = args[0] == "qa";
            let sections_mode = flag(&mut args, "--sections");
            let clip_sec = str_value(&mut args, "--section")?;
            let clip_bars = str_value(&mut args, "--bars")?
                .as_deref()
                .map(parse_bar_range)
                .transpose()?;
            let solo_names: Vec<String> = str_value(&mut args, "--solo")?
                .map(|s| s.split(',').filter(|x| !x.is_empty()).map(str::to_string).collect())
                .unwrap_or_default();
            let mute_names: Vec<String> = str_value(&mut args, "--mute")?
                .map(|s| s.split(',').filter(|x| !x.is_empty()).map(str::to_string).collect())
                .unwrap_or_default();

            if file_opt.is_none() && !errs.is_empty() {
                return Err(errs.join("\n"));
            }
            let seed = value(&mut args, "--seed")?.unwrap_or(1.0) as u32;
            let target = value(&mut args, "--lufs")?.unwrap_or(-15.0);
            let ceiling = value(&mut args, "--peak")?.unwrap_or(-1.5);
            let (name, out) = if file_opt.is_some() {
                match args.as_slice() {
                    [_] if qa => (None, None),
                    [_, path] if !qa => (None, Some(path.as_str())),
                    _ => {
                        return Err(
                            "qa --file PATH [--sections] | render --file PATH OUT.wav [--section SEC] [--bars A-B]"
                                .into(),
                        );
                    }
                }
            } else {
                match args.as_slice() {
                    [_, name] if qa => (Some(name.as_str()), None),
                    [_, name, path] if !qa => (Some(name.as_str()), Some(path.as_str())),
                    _ => return Err("qa SONG [--sections] | render SONG OUT.wav [--section SEC] [--bars A-B] [--solo a,b] [--mute c] [--seed N] [--lufs -15] [--peak -1.5] [--live] [--file PATH] [--allow-fallback]".into()),
                }
            };
            let (song, raw_toml) = load_target(&mut lib, file_opt.as_deref(), name)?;
            let needs_sectioned = sections_mode
                || clip_sec.is_some()
                || clip_bars.is_some()
                || !solo_names.is_empty()
                || !mute_names.is_empty();

            if needs_sectioned {
                let mut sr = run_sectioned(&lib, song, seed, allow, &solo_names, &mute_names)?;
                if sr.audio.iter().any(|v| !v.is_finite()) {
                    return Err(format!(
                        "song {}: non-finite sample in rendered output",
                        lib.songs[song].name
                    ));
                }
                let raw = stats(&sr.audio);
                let held = sr
                    .audio
                    .iter()
                    .filter(|v| v.abs() > engine::CEILING * 0.985)
                    .count() as f64
                    / sr.audio.len().max(1) as f64;
                let gain = level(&mut sr.audio, target, ceiling);
                let names: Vec<String> = lib.songs[song]
                    .tracks
                    .iter()
                    .map(|t| t.name.clone())
                    .collect();
                let Some(out_path) = out else {
                    let resolved = crate::score::resolve_song(&lib, song, seed);
                    report(&sr.audio, sr.reduction);
                    print_sections_qa(&sr, gain, &names, &resolved, raw_toml.as_deref());
                    print_endings(&sr, gain);
                    return Ok(());
                };
                // Slice requested section / bar window at full-song gain so dynamics stay faithful.
                let (mut f0, mut f1) = (0usize, sr.audio.len() / 2);
                if let Some(sec_name) = clip_sec.as_deref() {
                    let span = sr
                        .sections
                        .iter()
                        .find(|s| s.name.eq_ignore_ascii_case(sec_name))
                        .ok_or_else(|| format!("--section: no section {sec_name:?}"))?;
                    f0 = span.start_frame;
                    f1 = span.end_frame;
                    if let Some((b0, b1)) = clip_bars {
                        f0 = span
                            .bars
                            .iter()
                            .find(|&&(b, _)| b >= b0)
                            .map(|&(_, f)| f)
                            .unwrap_or(span.start_frame);
                        f1 = span
                            .bars
                            .iter()
                            .find(|&&(b, _)| b > b1)
                            .map(|&(_, f)| f)
                            .unwrap_or(span.end_frame);
                    }
                    // Include 0.35s tail fade after a mid-song slice so notes don't hard-click.
                    f1 = (f1 + (RATE as usize * 35 / 100)).min(sr.audio.len() / 2);
                } else if let Some((b0, b1)) = clip_bars {
                    // Song-wide 1-indexed bar slice across all sections.
                    let mut all_bars: Vec<usize> = Vec::new();
                    for span in &sr.sections {
                        for &(_, f) in &span.bars {
                            all_bars.push(f);
                        }
                    }
                    f0 = all_bars
                        .get(b0.saturating_sub(1) as usize)
                        .copied()
                        .unwrap_or(0);
                    f1 = all_bars
                        .get(b1 as usize)
                        .copied()
                        .unwrap_or(sr.audio.len() / 2);
                    f1 = (f1 + (RATE as usize * 35 / 100)).min(sr.audio.len() / 2);
                }
                let mut slice = sr.audio[f0 * 2..f1 * 2].to_vec();
                let fade = (RATE as usize / 20).min(slice.len() / 2);
                let frames = slice.len() / 2;
                for k in 0..fade {
                    let g = k as f32 / fade as f32;
                    let f = frames - 1 - k;
                    slice[2 * f] *= g;
                    slice[2 * f + 1] *= g;
                }
                let written = write_wav(Path::new(out_path), &slice)?;
                let s = stats(&written);
                println!(
                    "{:<34} {:6.1} s  peak {:6.2} dBFS  {:6.2} LUFS  dc {:+.5} {:+.5}  over16k {:6.1} dB  side {:6.1} dB  (engine {:.1} LUFS, peak {:.2}, at ceiling {:.3}%, gain {:+.1} dB)",
                    Path::new(out_path)
                        .file_name()
                        .map(|f| f.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    s.seconds,
                    s.peak_db,
                    s.lufs,
                    s.dc[0],
                    s.dc[1],
                    s.top_db,
                    s.side_db,
                    raw.lufs,
                    raw.peak_db,
                    held * 100.0,
                    gain,
                );
                return Ok(());
            }

            let (mut x, reduction) = run_once(&lib, song, seed, allow)?;
            if x.iter().any(|v| !v.is_finite()) {
                return Err(format!(
                    "song {}: non-finite sample in rendered output",
                    lib.songs[song].name
                ));
            }
            let raw = stats(&x);
            // How much of it leaned on the engine's limiter.
            let held = x.iter().filter(|v| v.abs() > engine::CEILING * 0.985).count() as f64
                / x.len().max(1) as f64;
            let gain = level(&mut x, target, ceiling);
            let Some(out) = out else {
                report(&x, reduction);
                return Ok(());
            };
            let written = write_wav(Path::new(out), &x)?;
            let s = stats(&written);
            println!(
                "{:<34} {:6.1} s  peak {:6.2} dBFS  {:6.2} LUFS  dc {:+.5} {:+.5}  over16k {:6.1} dB  side {:6.1} dB  (engine {:.1} LUFS, peak {:.2}, at ceiling {:.3}%, gain {:+.1} dB)",
                Path::new(out)
                    .file_name()
                    .map(|f| f.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                s.seconds,
                s.peak_db,
                s.lufs,
                s.dc[0],
                s.dc[1],
                s.top_db,
                s.side_db,
                raw.lufs,
                raw.peak_db,
                held * 100.0,
                gain,
            );
            let shape: Vec<String> = arc(&written, 12).iter().map(|d| format!("{d:.0}")).collect();
            println!("    twelfths, dB RMS: {}", shape.join(" "));
            Ok(())
        }
        Some("alias") => {
            let names = &args[1..];
            println!("energy between the harmonics against the energy on them, under 16 kHz (dB)");
            println!("{:<20} {:>8} {:>8} {:>8} {:>8}", "", "C5", "C6", "G#6", "C7");
            for i in &lib.instruments {
                // A drum has its own pitch and is gone before it could be measured.
                let ours =
                    matches!(i.voice, VoiceKind::Dx | VoiceKind::Va | VoiceKind::Ens)
                        && i.hz == 60.0;
                if !(names.is_empty() && ours || names.contains(&i.name)) {
                    continue;
                }
                if !periodic(i) {
                    println!("{:<20} inharmonic by design: not measured this way", i.name);
                    continue;
                }
                let row: Vec<String> = [72.0, 84.0, 92.0, 96.0]
                    .iter()
                    .map(|m| format!("{:8.1}", fold_db(i, *m)))
                    .collect();
                println!("{:<20} {}", i.name, row.join(" "));
            }
            Ok(())
        }
        Some("stems") => {
            // Each track alone, as the whole song has it: a mixer's meters on paper.
            if !errs.is_empty() {
                return Err(errs.join("\n"));
            }
            let seed = value(&mut args, "--seed")?.unwrap_or(1.0) as u32;
            let [_, name] = &args[..] else {
                return Err("stems SONG [--seed N] [--live]".into());
            };
            let song = lib
                .songs
                .iter()
                .position(|s| &s.name == name)
                .ok_or_else(|| format!("no song {name} (try `list`)"))?;
            let mut single = lib.clone();
            single.songs[song].looped = false;
            let mut e = Engine::new(&single, RATE as f32, seed);
            let all = stats(&run_with_engine(&mut e, &single, song, None, allow, true)?.0);
            println!(
                "{:<12} {:7.1} LUFS  peak {:6.1} dBFS  {:5.1} s",
                "(all)", all.lufs, all.peak_db, all.seconds
            );
            for t in 0..single.songs[song].tracks.len() {
                e.reset_for_render();
                let s = stats(&run_with_engine(&mut e, &single, song, Some(t), allow, false)?.0);
                println!(
                    "{:<12} {:7.1} LUFS  peak {:6.1} dBFS  side {:6.1} dB  over16k {:6.1} dB  ({})",
                    single.songs[song].tracks[t].name,
                    s.lufs,
                    s.peak_db,
                    s.side_db,
                    s.top_db,
                    single.songs[song].tracks[t].inst
                );
            }
            Ok(())
        }
        Some("levels") => {
            // One note of each instrument, a second long and as hard as a pattern's plain
            // step: how loud it is beside the others, for balancing a mix on paper.
            let names = &args[1..];
            let sr = RATE as f32;
            println!("{:<20} {:>8} {:>8} {:>8}   (peak, the first second's RMS, the next half second's, dBFS)", "", "peak", "rms", "tail");
            for i in &lib.instruments {
                if !(names.is_empty() || names.contains(&i.name)) {
                    continue;
                }
                let drum = matches!(i.voice, VoiceKind::Drum | VoiceKind::Noise) || i.hz != 60.0;
                let hz = if let Some(spec)=&i.sample{
                    crate::dsp::midi_hz(60.clamp(spec.range[0],spec.range[1]) as f32)
                }else if drum { i.hz } else { 261.63 };
                let mut prep=Prepared::new(i.clone());
                if let Some(spec)=&i.sample{
                    let (dir,m)=crate::pack::Manifest::open(&spec.pack)?;
                    prep.zones=Some(m.load(&dir,spec)?);
                }
                let mut v = Voice::new(&prep, 0, 0, hz, 0.8, 0.0, 0, Some(RATE), sr, 11, 0.0);
                let n = RATE as usize * 3 / 2;
                let mut bufs = vec![vec![0.0f32; n]; 8];
                {
                    let [a, b, c, d, e, f, g, h] = &mut bufs[..] else {
                        unreachable!()
                    };
                    v.render(&prep, sr, [a, b, c, d, e, f, g, h]);
                }
                let mono: Vec<f64> = (0..n)
                    .map(|k| f64::from(bufs[0][k]).hypot(f64::from(bufs[1][k])))
                    .collect();
                let rms = |x: &[f64]| (x.iter().map(|v| v * v).sum::<f64>() / x.len() as f64).sqrt();
                let peak = mono.iter().copied().fold(0.0, f64::max);
                let cut = RATE as usize;
                println!(
                    "{:<20} {:8.1} {:8.1} {:8.1}",
                    i.name,
                    db(peak),
                    db(rms(&mono[..cut])),
                    db(rms(&mono[cut..]))
                );
            }
            Ok(())
        }
        _ => Err("list | check [--strict] | score SONG [SEC] | roll SONG [SEC] | lint SONG | qa SONG [--sections] | balance SONG | review SONG | render SONG OUT.wav [--section SEC] [--bars A-B] [--solo a,b] [--mute c] | stems SONG | alias | levels   (--live, --file PATH, --allow-fallback)".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_steady_decay_is_measured_over_a_fifth_of_a_second() {
        let decay = |per_second: f64| -> Vec<f32> {
            (0..RATE as usize * 2)
                .flat_map(|i| {
                    let t = i as f64 / f64::from(RATE);
                    let level = 0.5 * 10f64.powf(-per_second * (t - 0.5).max(0.) / 20.);
                    let s = (std::f64::consts::TAU * 1000. * t).sin() * level;
                    [s as f32; 2]
                })
                .collect()
        };
        // 30 dB a second is 6 dB in 0.2 s, and 60 dB a second is 12.
        assert!(abrupt_endings(&decay(30.)).is_empty());
        let steep = abrupt_endings(&decay(60.));
        assert!((steep[0].1 - 12.).abs() < 0.2, "{steep:?}");
    }

    #[test]
    fn a_full_scale_sine_measures_as_the_standard_says() {
        // 997 Hz at full scale on both sides reads -3.01 LKFS + 3.01 for two sides: about 0.
        let x: Vec<f32> = (0..RATE as usize * 4)
            .flat_map(|i| {
                let s = (std::f64::consts::TAU * 997.0 * i as f64 / f64::from(RATE)).sin() as f32;
                [s, s]
            })
            .collect();
        let s = stats(&x);
        assert!((s.lufs - 0.0).abs() < 0.2, "{}", s.lufs);
        assert!(s.peak_db.abs() < 0.01);
        assert!(s.dc[0].abs() < 1e-3);
        assert!(s.top_db < -80.0, "{}", s.top_db);
        assert!(s.side_db < -100.0);
    }

    #[test]
    fn a_sketch_plays_through_bounded_and_ends() {
        let lib = engine::library();
        let song = lib
            .songs
            .iter()
            .position(|s| s.name == "demo-02-chip-arpeggio")
            .expect("the sketchbook is built in");
        let mut x = play_once(&lib, song, 1);
        assert!(x.iter().all(|v| v.is_finite()));
        let s = stats(&x);
        // Twenty-eight bars at 2.13 s and a short tail.
        assert!((55.0..75.0).contains(&s.seconds), "{}", s.seconds);
        assert!(
            s.peak_db <= db(f64::from(engine::CEILING)) + 0.01,
            "{}",
            s.peak_db
        );
        assert!(s.dc[0].abs() < 1e-3 && s.dc[1].abs() < 1e-3);
        let gain = level(&mut x, -15.0, -1.5);
        let s = stats(&x);
        assert!(s.peak_db <= -1.49, "{} after {gain}", s.peak_db);
        assert!(s.lufs <= -14.9 && s.lufs > -24.0, "{}", s.lufs);
    }

    #[test]
    fn a_spectrum_finds_its_sine() {
        let x: Vec<f32> = (0..4096)
            .map(|i| (std::f32::consts::TAU * 100.0 * i as f32 / 4096.0).sin())
            .collect();
        let p = spectrum(&x);
        let top = p
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(k, _)| k);
        assert_eq!(top, Some(100));
    }
}
