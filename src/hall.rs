//! A stereo concert hall reverb: stereo pre-delay, six lateral early reflections per side,
//! two stereo diffusers, and an eight-line modulated Householder FDN that takes left and right
//! separately so stage placement survives into the room.

use crate::dsp::{AllPass, DcBlock, Delay, OnePole, one_pole_coef, sin_cycles};
use crate::model::Stage;

const FDN_MS: [f32; 8] = [31.1, 37.3, 41.9, 47.3, 53.1, 59.9, 67.3, 73.1];
const EARLY_L_MS: [f32; 6] = [9.7, 14.9, 23.3, 31.9, 43.7, 58.1];
const EARLY_R_MS: [f32; 6] = [11.3, 17.3, 21.1, 35.3, 47.9, 61.3];
const EARLY_GAINS: [f32; 6] = [0.84, 0.71, 0.63, 0.52, 0.44, 0.35];
/// Attenuation on crossed (opposite-wall) early taps so early localization stays clear.
const CROSS_GAIN: f32 = 0.6;

/// The concert hall used by songs with a `[stage]` section.
#[derive(Clone, Debug)]
pub struct Hall {
    sr: f32,
    stage: Stage,
    pre: [Delay; 2],
    pre_samples: f32,
    early_buf: [Delay; 2],
    early_l: [f32; 6],
    early_r: [f32; 6],
    early_tone: [OnePole; 2],
    diff_l: [AllPass; 2],
    diff_r: [AllPass; 2],
    lines: Vec<Delay>,
    line_len: [f32; 8],
    gains: [f32; 8],
    damp: [OnePole; 8],
    hp: [DcBlock; 2],
    tone: [OnePole; 2],
    mod_depth: f32,
    mod_phase: f32,
    mod_step: f32,
}

impl Hall {
    pub fn new(sr: f32) -> Hall {
        let mod_depth = 0.0008 * sr;
        let extra = mod_depth.ceil() as usize + 6;
        // Pre-allocate for max stage values (predelay 120 ms, size 2.0) so `set` never allocates.
        let pre = [
            Delay::new((0.125 * sr) as usize + 4),
            Delay::new((0.125 * sr) as usize + 4),
        ];
        let early_buf = [
            Delay::new((0.130 * sr) as usize + 4),
            Delay::new((0.130 * sr) as usize + 4),
        ];
        let lines: Vec<Delay> = FDN_MS
            .iter()
            .map(|m| Delay::new((m * 4.0 * 0.001 * sr) as usize + extra))
            .collect();
        let stage = Stage::default();
        let mut hall = Hall {
            sr,
            stage: Stage {
                reverb_s: -1.0,
                ..stage
            },
            pre,
            pre_samples: 0.0,
            early_buf,
            early_l: [0.0; 6],
            early_r: [0.0; 6],
            early_tone: [OnePole::new(6500.0, sr), OnePole::new(6500.0, sr)],
            diff_l: [
                AllPass::new((0.0047 * sr) as usize, 0.62),
                AllPass::new((0.0079 * sr) as usize, 0.58),
            ],
            diff_r: [
                AllPass::new((0.0053 * sr) as usize, 0.62),
                AllPass::new((0.0089 * sr) as usize, 0.58),
            ],
            lines,
            line_len: [0.0; 8],
            gains: [0.0; 8],
            damp: [OnePole::new(stage.damp_hz, sr); 8],
            hp: [DcBlock::new(sr), DcBlock::new(sr)],
            tone: [OnePole::new(9000.0, sr), OnePole::new(9000.0, sr)],
            mod_depth,
            mod_phase: 0.0,
            mod_step: 0.11 / sr,
        };
        hall.set(&stage);
        hall
    }

    /// Updates hall parameters without reallocating or clearing delay lines.
    pub fn set(&mut self, stage: &Stage) {
        if *stage == self.stage {
            return;
        }
        let size = stage.size.clamp(0.5, 2.0);
        let t60 = stage.reverb_s.clamp(0.3, 12.0);
        let predelay_ms = stage.predelay_ms.clamp(0.0, 120.0);
        let damp_hz = stage.damp_hz.clamp(400.0, self.sr * 0.45);
        self.stage = Stage {
            reverb_s: t60,
            size,
            predelay_ms,
            early: stage.early.clamp(0.0, 2.0),
            wet: stage.wet.clamp(0.0, 2.0),
            damp_hz,
            width: stage.width.clamp(0.0, 1.5),
        };
        self.pre_samples = predelay_ms * 0.001 * self.sr;
        for k in 0..6 {
            self.early_l[k] = (EARLY_L_MS[k] * size * 0.001 * self.sr).max(1.0);
            self.early_r[k] = (EARLY_R_MS[k] * size * 0.001 * self.sr).max(1.0);
        }
        let a = one_pole_coef(damp_hz, self.sr);
        for (i, &ms) in FDN_MS.iter().enumerate() {
            let max_len = (self.lines[i].len() as f32 - self.mod_depth - 3.0).max(16.0);
            let len = (ms * 2.0 * size * 0.001 * self.sr).clamp(16.0, max_len);
            self.line_len[i] = len;
            self.gains[i] = 0.001f32.powf(len / (t60 * self.sr));
            self.damp[i].a = a;
        }
    }

    /// One stereo sample in, the wet hall signal out.
    #[inline]
    pub fn run(&mut self, l: f32, r: f32) -> (f32, f32) {
        // 1. Stereo pre-delay.
        let (pl, pr) = if self.pre_samples < 1.0 {
            self.pre[0].write(l);
            self.pre[1].write(r);
            (l, r)
        } else {
            let ol = self.pre[0].read_back(self.pre_samples);
            let or = self.pre[1].read_back(self.pre_samples);
            self.pre[0].write(l);
            self.pre[1].write(r);
            (ol, or)
        };

        // 2. Lateral early reflections (even taps ipsilateral, odd taps cross-wall).
        self.early_buf[0].write(pl);
        self.early_buf[1].write(pr);
        let (mut raw_el, mut raw_er) = (0.0f32, 0.0f32);
        for (k, &g) in EARLY_GAINS.iter().enumerate() {
            if k % 2 == 0 {
                raw_el += self.early_buf[0].read_back(self.early_l[k]) * g;
                raw_er += self.early_buf[1].read_back(self.early_r[k]) * g;
            } else {
                raw_el += self.early_buf[1].read_back(self.early_l[k]) * (g * CROSS_GAIN);
                raw_er += self.early_buf[0].read_back(self.early_r[k]) * (g * CROSS_GAIN);
            }
        }
        let el = self.early_tone[0].lp(raw_el) * (0.5 * self.stage.early);
        let er = self.early_tone[1].lp(raw_er) * (0.5 * self.stage.early);

        // 3. Tail diffusers per side.
        let xl = self.diff_l[0].run(pl + 0.5 * raw_el);
        let xl = self.diff_l[1].run(xl);
        let xr = self.diff_r[0].run(pr + 0.5 * raw_er);
        let xr = self.diff_r[1].run(xr);

        // 4. Modulated 8-line Householder FDN.
        self.mod_phase += self.mod_step;
        if self.mod_phase >= 1.0 {
            self.mod_phase -= 1.0;
        }
        let s = sin_cycles(self.mod_phase);
        let c = sin_cycles(self.mod_phase + 0.25);
        let sway = [s, c, -s, -c];

        let mut outs = [0.0f32; 8];
        let mut sum = 0.0f32;
        for (i, o) in outs.iter_mut().enumerate() {
            let back = if i % 2 == 1 {
                self.line_len[i] - self.mod_depth * (0.5 + 0.5 * sway[i / 2])
            } else {
                self.line_len[i]
            };
            let raw = self.lines[i].read_back(back);
            *o = self.damp[i].lp(raw) * self.gains[i];
            sum += *o;
        }
        let k = sum * (2.0 / 8.0);
        // Left feeds lines 0 (+), 3 (+), 4 (-), 7 (-); right feeds 1 (+), 2 (+), 5 (-), 6 (-).
        let feeds = [
            xl * 0.35,
            xr * 0.35,
            xr * 0.35,
            xl * 0.35,
            -xl * 0.35,
            -xr * 0.35,
            -xr * 0.35,
            -xl * 0.35,
        ];
        for (i, o) in outs.iter().enumerate() {
            self.lines[i].write(o - k + feeds[i]);
        }

        // 5. Stereo output, width control, DC block, tone damping, + early reflections.
        let raw_wl = outs[0] - outs[2] + outs[4] - outs[6];
        let raw_wr = outs[1] - outs[3] + outs[5] - outs[7];
        let mid = 0.5 * (raw_wl + raw_wr);
        let side = 0.5 * (raw_wl - raw_wr) * self.stage.width;
        let wl = self.tone[0].lp(self.hp[0].run(mid + side)) * (0.42 * self.stage.wet);
        let wr = self.tone[1].lp(self.hp[1].run(mid - side)) * (0.42 * self.stage.wet);
        (wl + el, wr + er)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hall_dies_away_and_keeps_left_from_right() {
        let sr = 48_000.0f32;
        let stage = Stage {
            reverb_s: 2.4,
            size: 1.0,
            predelay_ms: 20.0,
            early: 0.6,
            wet: 1.0,
            damp_hz: 5200.0,
            width: 1.0,
        };
        let mut hall = Hall::new(sr);
        hall.set(&stage);

        let total = (3.2 * stage.reverb_s * sr) as usize;
        let mut out_l = Vec::with_capacity(total);
        let mut out_r = Vec::with_capacity(total);
        for i in 0..total {
            let (il, ir) = if i == 0 { (1.0, 0.0) } else { (0.0, 0.0) };
            let (wl, wr) = hall.run(il, ir);
            assert!(wl.is_finite() && wr.is_finite(), "non-finite at {i}");
            out_l.push(wl);
            out_r.push(wr);
        }

        // First 80 ms: energy at least 3 dB to the left.
        let n80 = (0.08 * sr) as usize;
        let el80: f64 = out_l[..n80].iter().map(|&x| f64::from(x) * f64::from(x)).sum();
        let er80: f64 = out_r[..n80].iter().map(|&x| f64::from(x) * f64::from(x)).sum();
        let early_db = 10.0 * (el80 / er80.max(1e-30)).log10();
        assert!(early_db >= 3.0, "expected >=3 dB left early bias, got {early_db:.2} dB");

        // After 1 s: sides balanced within 1.5 dB.
        let s1 = sr as usize;
        let s2 = (2.0 * sr) as usize;
        let el_tail: f64 = out_l[s1..s2].iter().map(|&x| f64::from(x) * f64::from(x)).sum();
        let er_tail: f64 = out_r[s1..s2].iter().map(|&x| f64::from(x) * f64::from(x)).sum();
        let tail_diff_db = (10.0 * (el_tail / er_tail.max(1e-30)).log10()).abs();
        assert!(
            tail_diff_db <= 1.5,
            "expected tail L/R within 1.5 dB, got {tail_diff_db:.2} dB"
        );

        // Measured T60 via Schroeder decay slope between 0.3 s and 1.8 s within 25% of reverb_s.
        let a = (0.3 * sr) as usize;
        let b = (1.8 * sr) as usize;
        let win = (0.2 * sr) as usize;
        let rms = |start: usize| -> f64 {
            let e: f64 = (start..start + win)
                .map(|k| f64::from(out_l[k]).powi(2) + f64::from(out_r[k]).powi(2))
                .sum();
            10.0 * (e / win as f64).max(1e-30).log10()
        };
        let drop_db = rms(a) - rms(b);
        let t60_est = 60.0 * 1.5 / drop_db.max(1.0);
        let err = ((t60_est - f64::from(stage.reverb_s)) / f64::from(stage.reverb_s)).abs();
        assert!(
            err <= 0.25,
            "expected T60 within 25% of {}, got {t60_est:.2} s (drop {drop_db:.1} dB)",
            stage.reverb_s
        );

        // Silence (< 1e-4) by 3 * reverb_s.
        let s_end = (3.0 * stage.reverb_s * sr) as usize;
        let end_peak = out_l[s_end..]
            .iter()
            .chain(&out_r[s_end..])
            .fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(end_peak < 1e-4, "tail not silent at 3*reverb_s: peak {end_peak}");
    }
}
