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
pub fn lufs(x: &[f32]) -> f64 {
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
    let mut lib = lib.clone();
    lib.songs[song].looped = false;
    let mut e = Engine::new(&lib, RATE as f32, seed);
    // The master as loud as it goes: the file's level is set afterwards.
    e.set_master(1.0);
    e.play(song);
    let mut out: Vec<f32> = Vec::new();
    let mut quiet = 0;
    // Ten minutes at most, and until the tail has been under -80 dB for a second.
    while out.len() < 600 * 2 * RATE as usize {
        let chunk = e.render_secs(0.25);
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
    out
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

/// The command line: `list`, `check`, `render`, `alias`. `--live` reads the sketchbook's files
/// from the source tree as they are now, not as they were built in.
pub fn main(mut args: Vec<String>) -> Result<(), String> {
    let live = flag(&mut args, "--live");
    let lib = if live {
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
        Some("render") => {
            if !errs.is_empty() {
                return Err(errs.join("\n"));
            }
            let seed = value(&mut args, "--seed")?.unwrap_or(1.0) as u32;
            let target = value(&mut args, "--lufs")?.unwrap_or(-15.0);
            let ceiling = value(&mut args, "--peak")?.unwrap_or(-1.5);
            let [_, name, out] = &args[..] else {
                return Err(
                    "render SONG OUT.wav [--seed N] [--lufs -15] [--peak -1.5] [--live]".into(),
                );
            };
            let song = lib
                .songs
                .iter()
                .position(|s| &s.name == name)
                .ok_or_else(|| format!("no song {name} (try `list`)"))?;
            let mut x = play_once(&lib, song, seed);
            let raw = stats(&x);
            // How much of it leaned on the engine's limiter.
            let held = x.iter().filter(|v| v.abs() > engine::CEILING * 0.985).count() as f64
                / x.len().max(1) as f64;
            let gain = level(&mut x, target, ceiling);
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
                let ours = matches!(i.voice, VoiceKind::Dx | VoiceKind::Va) && i.hz == 60.0;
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
                return Err(errs.join("
"));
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
            let all = stats(&play_once(&lib, song, seed));
            println!(
                "{:<12} {:7.1} LUFS  peak {:6.1} dBFS  {:5.1} s",
                "(all)", all.lufs, all.peak_db, all.seconds
            );
            for t in 0..lib.songs[song].tracks.len() {
                let mut solo = lib.clone();
                for (k, track) in solo.songs[song].tracks.iter_mut().enumerate() {
                    if k != t {
                        track.vel = 0.0;
                    }
                }
                let s = stats(&play_once(&solo, song, seed));
                println!(
                    "{:<12} {:7.1} LUFS  peak {:6.1} dBFS  side {:6.1} dB  over16k {:6.1} dB  ({})",
                    lib.songs[song].tracks[t].name,
                    s.lufs,
                    s.peak_db,
                    s.side_db,
                    s.top_db,
                    lib.songs[song].tracks[t].inst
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
                let hz = if drum { i.hz } else { 261.63 };
                let prep = Prepared::new(i.clone());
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
        _ => Err("list | check | render SONG OUT.wav | stems SONG | alias [INSTRUMENT ...] | levels [INSTRUMENT ...]   (--live: the sketchbook from the source tree)".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
