//! Early-90s Demoscene visual engine: Amiga copper raster bars, 3D warp starfield, rotating 3D
//! perspective wireframe polyhedra, Mode-13h trigonometric plasma, 3D vector tunnel, classic
//! sine-wave text scroller, zero-crossing triggered oscilloscope, and 32-band FFT spectrum.

use std::f32::consts::TAU;

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Stroke, pos2, vec2};

use crate::theme::{self, AMBER, AMBER_HOT, CYAN, MAGENTA, PHOSPHOR, WELL};

/// Selectable demoscene background mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DemoScene {
    #[default]
    Cracktro,
    Plasma,
    Tunnel,
    Clean,
}

impl DemoScene {
    pub fn label(self) -> &'static str {
        match self {
            DemoScene::Cracktro => "CRACKTRO",
            DemoScene::Plasma => "PLASMA",
            DemoScene::Tunnel => "TUNNEL",
            DemoScene::Clean => "CRT",
        }
    }

    pub fn next(self) -> DemoScene {
        match self {
            DemoScene::Cracktro => DemoScene::Plasma,
            DemoScene::Plasma => DemoScene::Tunnel,
            DemoScene::Tunnel => DemoScene::Clean,
            DemoScene::Clean => DemoScene::Cracktro,
        }
    }
}

/// Real-time audio-reactive visual state updated at 60 FPS on the UI thread.
pub struct DemoState {
    pub time: f32,
    pub scroll_px: f32,
    pub scene: DemoScene,
    pub scanlines: bool,
    pub bass: f32,
    pub mid: f32,
    pub energy: f32,
    pub beat_kick: f32,
    stars: Vec<Star>,
    /// 32-band smoothed FFT bars and falling peak-hold caps.
    pub bands: [f32; 32],
    pub band_peaks: [f32; 32],
}

#[derive(Clone, Copy)]
struct Star {
    x: f32,
    y: f32,
    z: f32,
    prev_z: f32,
    tint: u8,
}

impl Default for DemoState {
    fn default() -> Self {
        Self::new()
    }
}

impl DemoState {
    pub fn new() -> DemoState {
        let mut seed: u32 = 0x1993_a500;
        let mut next = || -> f32 {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed >> 8) as f32 / 16_777_216.0
        };
        let mut stars = Vec::with_capacity(170);
        for i in 0..170 {
            let z = 0.08 + next() * 0.92;
            stars.push(Star {
                x: next() * 2.0 - 1.0,
                y: next() * 2.0 - 1.0,
                z,
                prev_z: z,
                tint: (i % 4) as u8,
            });
        }
        DemoState {
            time: 0.0,
            scroll_px: 0.0,
            scene: DemoScene::Cracktro,
            scanlines: true,
            bass: 0.0,
            mid: 0.0,
            energy: 0.0,
            beat_kick: 0.0,
            stars,
            bands: [0.0; 32],
            band_peaks: [0.0; 32],
        }
    }

    /// Advances animation clock, starfield, and 32-band FFT spectrum from the stereo ring capture.
    pub fn update(&mut self, dt: f32, scope_l: &[f32], scope_r: &[f32], vu_l: f32, vu_r: f32, sr: f32) {
        let dt = dt.clamp(0.001, 0.05);
        self.time += dt;
        self.scroll_px += dt * 74.0;

        let raw_energy = ((vu_l + vu_r) * 0.5).clamp(0.0, 1.0);
        self.energy = self.energy * 0.82 + raw_energy * 0.18;

        // Compute 512-point FFT spectrum for analyzer + bass/mid audio reactivity.
        self.update_spectrum(dt, scope_l, scope_r, sr);

        let bass_now = (self.bands[0] + self.bands[1] + self.bands[2] + self.bands[3]) * 0.25;
        let mid_now = self.bands[6..16].iter().sum::<f32>() / 10.0;
        let kick_delta = (bass_now - self.bass).max(0.0);
        self.bass = self.bass * 0.78 + bass_now * 0.22;
        self.mid = self.mid * 0.80 + mid_now * 0.20;
        self.beat_kick = (self.beat_kick * (-dt * 7.5).exp()).max((kick_delta * 3.8).min(1.0));

        // Advance 3D starfield speed with subtle warp boost on bass hits.
        let speed = dt * (0.24 + 0.55 * self.bass + 0.45 * self.beat_kick);
        let mut reseed = (self.time * 1000.0) as u32 ^ 0x9e37_79b9;
        for s in &mut self.stars {
            s.prev_z = s.z;
            s.z -= speed;
            if s.z <= 0.03 {
                reseed = reseed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let rx = ((reseed >> 8) as f32 / 16_777_216.0) * 2.0 - 1.0;
                reseed = reseed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let ry = ((reseed >> 8) as f32 / 16_777_216.0) * 2.0 - 1.0;
                s.x = rx;
                s.y = ry;
                s.z = 1.0;
                s.prev_z = 1.0;
            }
        }
    }

    fn update_spectrum(&mut self, dt: f32, scope_l: &[f32], scope_r: &[f32], sr: f32) {
        const N: usize = 512;
        let fall = (-dt * 8.5).exp();
        let peak_fall = dt * 0.55;
        if scope_l.len() < N || scope_r.len() < N {
            for i in 0..32 {
                self.bands[i] *= fall;
                self.band_peaks[i] = (self.band_peaks[i] - peak_fall).max(self.bands[i]);
            }
            return;
        }
        let start = scope_l.len() - N;
        let mut re = [0.0f64; N];
        let mut im = [0.0f64; N];
        for i in 0..N {
            let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / N as f64).cos();
            let mono = 0.5 * f64::from(scope_l[start + i] + scope_r[start + i]);
            re[i] = mono * w;
        }
        crate::measure::fft(&mut re, &mut im);
        let sr = sr.max(8000.0) as f64;
        let f_min = 42.0f64;
        let f_max = (sr * 0.42).min(16_500.0);
        let ratio = (f_max / f_min).powf(1.0 / 32.0);
        for b in 0..32 {
            let f0 = f_min * ratio.powi(b as i32);
            let f1 = f0 * ratio;
            let k0 = ((f0 * N as f64 / sr).floor() as usize).clamp(1, N / 2 - 1);
            let k1 = ((f1 * N as f64 / sr).ceil() as usize).clamp(k0 + 1, N / 2);
            let mut sum = 0.0f64;
            for k in k0..k1 {
                sum += re[k] * re[k] + im[k] * im[k];
            }
            let rms = (sum / (k1 - k0).max(1) as f64).sqrt() / (N as f64 * 0.22);
            // Convert to perceptual 0..1 bar height (~ -52 dB floor to 0 dB ceiling).
            let db = 20.0 * rms.max(1e-6).log10();
            let val = ((db + 52.0) / 50.0).clamp(0.0, 1.0) as f32;
            if val > self.bands[b] {
                self.bands[b] = self.bands[b] * 0.3 + val * 0.7;
            } else {
                self.bands[b] = (self.bands[b] * fall).max(val);
            }
            if self.bands[b] >= self.band_peaks[b] {
                self.band_peaks[b] = self.bands[b];
            } else {
                self.band_peaks[b] = (self.band_peaks[b] - peak_fall).max(self.bands[b]);
            }
        }
    }

    /// Renders the full-window demoscene backdrop behind the tracker UI (or full-screen in Stage Mode).
    pub fn paint_backdrop(&self, p: &egui::Painter, rect: Rect, stage_mode: bool) {
        p.rect_filled(rect, 0.0, theme::VOID);
        let intensity = if stage_mode { 1.0 } else { 0.85 };
        match self.scene {
            DemoScene::Cracktro => self.paint_cracktro(p, rect, intensity, stage_mode),
            DemoScene::Plasma => self.paint_plasma(p, rect, intensity),
            DemoScene::Tunnel => self.paint_tunnel(p, rect, intensity),
            DemoScene::Clean => self.paint_clean_crt(p, rect),
        }
    }

    fn paint_cracktro(&self, p: &egui::Painter, rect: Rect, intensity: f32, stage_mode: bool) {
        let t = self.time;
        // 1. Subtle deep indigo vertical twilight bands.
        let steps = 16;
        let sh = rect.height() / steps as f32;
        for i in 0..steps {
            let f = i as f32 / (steps - 1) as f32;
            let glow = (1.0 - (f - 0.55).abs() * 2.0).max(0.0);
            let r = (5.0 + glow * (14.0 + 18.0 * self.bass)) as u8;
            let g = (7.0 + glow * (16.0 + 10.0 * self.mid)) as u8;
            let b = (18.0 + glow * (38.0 + 20.0 * self.energy)) as u8;
            p.rect_filled(
                Rect::from_min_size(pos2(rect.left(), rect.top() + i as f32 * sh), vec2(rect.width(), sh + 1.0)),
                0.0,
                Color32::from_rgb(r, g, b),
            );
        }

        // 2. 3D Warp Starfield.
        let cx = rect.center().x + (t * 0.37).sin() * rect.width() * 0.06;
        let cy = rect.center().y + (t * 0.29).cos() * rect.height() * 0.05;
        let scale = rect.width().min(rect.height()) * 0.58;
        for s in &self.stars {
            let sx = cx + (s.x / s.z) * scale;
            let sy = cy + (s.y / s.z) * scale;
            if !rect.contains(pos2(sx, sy)) {
                continue;
            }
            let depth = (1.0 - s.z).clamp(0.0, 1.0);
            let a = ((45.0 + 210.0 * depth) * intensity).min(255.0) as u8;
            let col = match s.tint {
                0 => Color32::from_rgba_unmultiplied(120, 245, 255, a),
                1 => Color32::from_rgba_unmultiplied(255, 215, 130, a),
                2 => Color32::from_rgba_unmultiplied(255, 120, 215, a),
                _ => Color32::from_rgba_unmultiplied(215, 232, 255, a),
            };
            let px = cx + (s.x / s.prev_z.max(0.04)) * scale;
            let py = cy + (s.y / s.prev_z.max(0.04)) * scale;
            if self.beat_kick > 0.15 || depth > 0.45 {
                p.line_segment(
                    [pos2(px, py), pos2(sx, sy)],
                    Stroke::new((1.0 + depth * 1.4).min(2.4), col),
                );
            }
            let sz = if depth > 0.7 { 3.0 } else if depth > 0.35 { 2.0 } else { 1.5 };
            p.rect_filled(Rect::from_center_size(pos2(sx, sy), vec2(sz, sz)), 0.0, col);
        }

        // 3. Classic Amiga Copper Raster Bars (depth-sorted sine wave ribbons).
        let bar_palettes: [[u8; 3]; 5] = [
            [40, 185, 255],  // Amiga cyan
            [255, 64, 178],  // Hot magenta
            [255, 178, 52],  // Molten copper/gold
            [62, 255, 148],  // Phosphor emerald
            [128, 92, 255],  // Electric indigo
        ];
        let mut order: Vec<(f32, usize)> = (0..5)
            .map(|i| {
                let phase = t * 1.15 + i as f32 * 0.85;
                (phase.cos(), i)
            })
            .collect();
        order.sort_by(|a, b| a.0.total_cmp(&b.0));

        let bar_h = 26.0 + self.bass * 14.0;
        let slices = 7;
        for (depth_z, i) in order {
            let phase = t * 1.15 + i as f32 * 0.85;
            let y_center = rect.center().y
                + phase.sin() * rect.height() * 0.34
                + (t * 0.45 + i as f32).cos() * 24.0;
            let rgb = bar_palettes[i];
            let z_bright = 0.55 + 0.45 * (depth_z * 0.5 + 0.5);
            let slice_h = bar_h / slices as f32;
            for k in 0..slices {
                let d = (k as f32 - (slices - 1) as f32 * 0.5).abs() / ((slices - 1) as f32 * 0.5);
                let sheen = (1.0 - d * d).max(0.0);
                let alpha = (sheen * (if stage_mode { 115.0 } else { 78.0 }) * z_bright * intensity)
                    .min(255.0) as u8;
                let mix_white = if sheen > 0.85 { 0.48 } else { 0.0 };
                let r = (rgb[0] as f32 * (1.0 - mix_white) + 255.0 * mix_white) as u8;
                let g = (rgb[1] as f32 * (1.0 - mix_white) + 255.0 * mix_white) as u8;
                let b = (rgb[2] as f32 * (1.0 - mix_white) + 255.0 * mix_white) as u8;
                let y = y_center - bar_h * 0.5 + k as f32 * slice_h;
                p.rect_filled(
                    Rect::from_min_size(pos2(rect.left(), y), vec2(rect.width(), slice_h + 0.5)),
                    0.0,
                    Color32::from_rgba_unmultiplied(r, g, b, alpha),
                );
            }
        }

        // 4. Perspective Scrolling Horizon Cyber-Grid (bottom 34%).
        self.paint_horizon_grid(p, rect, intensity);

        // 5. Rotating 3D Perspective Wireframe Icosahedron + Nested Octahedron.
        self.paint_3d_polyhedron(p, rect, intensity, stage_mode);
    }

    fn paint_horizon_grid(&self, p: &egui::Painter, rect: Rect, intensity: f32) {
        let horizon_y = rect.top() + rect.height() * 0.66;
        let bottom_y = rect.bottom();
        let h = (bottom_y - horizon_y).max(1.0);
        let cx = rect.center().x;

        // Horizon glow line.
        let glow_a = ((80.0 + 90.0 * self.bass) * intensity).min(255.0) as u8;
        p.line_segment(
            [pos2(rect.left(), horizon_y), pos2(rect.right(), horizon_y)],
            Stroke::new(1.5, Color32::from_rgba_unmultiplied(255, 76, 184, glow_a)),
        );

        // Horizontal perspective lines rushing forward.
        let scroll = (self.time * (0.65 + self.bass * 0.6)).fract();
        let rows = 10;
        for i in 0..rows {
            let z = ((i as f32 + scroll) / rows as f32).clamp(0.01, 1.0);
            let persp = z * z;
            let y = horizon_y + persp * h;
            let a = ((22.0 + 70.0 * persp) * intensity).min(255.0) as u8;
            p.line_segment(
                [pos2(rect.left(), y), pos2(rect.right(), y)],
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(64, 212, 255, a)),
            );
        }

        // Radial vanishing-point floor lines.
        let cols = 16;
        let spread = rect.width() * 1.45;
        let sway = (self.time * 0.4).sin() * 40.0;
        for i in -cols / 2..=cols / 2 {
            let frac = i as f32 / (cols / 2) as f32;
            let x_top = cx + frac * rect.width() * 0.08 + sway * 0.15;
            let x_bot = cx + frac * spread + sway;
            let a = (58.0 * intensity).min(255.0) as u8;
            p.line_segment(
                [pos2(x_top, horizon_y), pos2(x_bot, bottom_y)],
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(110, 140, 255, a)),
            );
        }
    }

    fn paint_3d_polyhedron(&self, p: &egui::Painter, rect: Rect, intensity: f32, stage_mode: bool) {
        let t = self.time;
        let phi = 1.618_034f32;
        let verts: [[f32; 3]; 12] = [
            [-1.0, phi, 0.0],
            [1.0, phi, 0.0],
            [-1.0, -phi, 0.0],
            [1.0, -phi, 0.0],
            [0.0, -1.0, phi],
            [0.0, 1.0, phi],
            [0.0, -1.0, -phi],
            [0.0, 1.0, -phi],
            [phi, 0.0, -1.0],
            [phi, 0.0, 1.0],
            [-phi, 0.0, -1.0],
            [-phi, 0.0, 1.0],
        ];
        const EDGES: [(usize, usize); 30] = [
            (0, 11), (0, 5), (0, 1), (0, 7), (0, 10),
            (1, 5), (5, 11), (11, 10), (10, 7), (7, 1),
            (3, 9), (3, 4), (3, 2), (3, 6), (3, 8),
            (4, 9), (2, 4), (6, 2), (8, 6), (9, 8),
            (4, 5), (9, 5), (9, 1), (8, 1), (8, 7),
            (6, 7), (6, 10), (2, 10), (2, 11), (4, 11),
        ];

        let ax = t * 0.55;
        let ay = t * 0.78;
        let az = t * 0.31;
        let (sx, cx) = ax.sin_cos();
        let (sy, cy) = ay.sin_cos();
        let (sz, cz) = az.sin_cos();

        let center = pos2(
            rect.center().x + (t * 0.35).sin() * rect.width() * 0.07,
            rect.center().y - rect.height() * 0.04 + (t * 0.5).cos() * 16.0,
        );
        let pulse = 1.0 + self.bass * 0.24 + self.beat_kick * 0.16;
        let radius = rect.width().min(rect.height()) * (if stage_mode { 0.26 } else { 0.22 }) * pulse;

        let project = |v: [f32; 3], sc: f32| -> (Pos2, f32) {
            let (mut x, mut y, mut z) = (v[0] * sc, v[1] * sc, v[2] * sc);
            // Rotate X
            let y1 = y * cx - z * sx;
            let z1 = y * sx + z * cx;
            y = y1;
            z = z1;
            // Rotate Y
            let x2 = x * cy + z * sy;
            let z2 = -x * sy + z * cy;
            x = x2;
            z = z2;
            // Rotate Z
            let x3 = x * cz - y * sz;
            let y3 = x * sz + y * cz;
            let d = 5.2 / (5.2 - z).max(1.2);
            (pos2(center.x + x3 * radius * d * 0.55, center.y + y3 * radius * d * 0.55), z)
        };

        let proj: Vec<(Pos2, f32)> = verts.iter().map(|&v| project(v, 1.0)).collect();
        for &(a, b) in &EDGES {
            let (pa, za) = proj[a];
            let (pb, zb) = proj[b];
            let zf = (((za + zb) * 0.5 + 2.0) / 4.0).clamp(0.0, 1.0);
            let alpha = ((30.0 + 135.0 * zf) * intensity).min(255.0) as u8;
            let col = Color32::from_rgba_unmultiplied(
                (66.0 + 150.0 * self.mid * zf).min(255.0) as u8,
                (225.0 + 30.0 * zf).min(255.0) as u8,
                255,
                alpha,
            );
            p.line_segment([pa, pb], Stroke::new(1.0 + zf * 1.1, col));
        }
        // Glowing vertex nodes.
        for &(pt, z) in &proj {
            let zf = ((z + 2.0) / 4.0).clamp(0.0, 1.0);
            let a = ((55.0 + 185.0 * zf) * intensity).min(255.0) as u8;
            let sz = 2.0 + zf * 2.5;
            p.rect_filled(
                Rect::from_center_size(pt, vec2(sz, sz)),
                0.0,
                Color32::from_rgba_unmultiplied(255, 224, 128, a),
            );
        }

        // Inner counter-rotating octahedron in hot magenta/amber!
        let oct_verts: [[f32; 3]; 6] = [
            [1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, -1.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.0, 0.0, -1.0],
        ];
        const OCT_EDGES: [(usize, usize); 12] = [
            (0, 2), (0, 3), (0, 4), (0, 5),
            (1, 2), (1, 3), (1, 4), (1, 5),
            (2, 4), (4, 3), (3, 5), (5, 2),
        ];
        let (isx, icx) = (-t * 1.1).sin_cos();
        let (isy, icy) = (t * 1.35).sin_cos();
        let inner: Vec<(Pos2, f32)> = oct_verts
            .iter()
            .map(|&v| {
                let (x, y, z) = (v[0], v[1], v[2]);
                let y1 = y * icx - z * isx;
                let z1 = y * isx + z * icx;
                let x2 = x * icy + z1 * isy;
                let z2 = -x * isy + z1 * icy;
                let d = 4.6 / (4.6 - z2).max(1.2);
                let s = radius * 0.42 * (1.0 + self.mid * 0.25);
                (pos2(center.x + x2 * s * d, center.y + y1 * s * d), z2)
            })
            .collect();
        for &(a, b) in &OCT_EDGES {
            let (pa, za) = inner[a];
            let (pb, zb) = inner[b];
            let zf = (((za + zb) * 0.5 + 1.2) / 2.4).clamp(0.0, 1.0);
            let alpha = ((35.0 + 135.0 * zf) * intensity).min(255.0) as u8;
            p.line_segment(
                [pa, pb],
                Stroke::new(1.2, Color32::from_rgba_unmultiplied(255, 86, 196, alpha)),
            );
        }
    }

    fn paint_plasma(&self, p: &egui::Painter, rect: Rect, intensity: f32) {
        // Classic 1993 Mode-13h chunky-pixel trigonometric plasma interference.
        let cols = 44usize;
        let rows = 24usize;
        let cw = rect.width() / cols as f32;
        let ch = rect.height() / rows as f32;
        let t = self.time * 1.25;
        let beat = self.bass * 1.6 + self.beat_kick * 0.9;
        for gy in 0..rows {
            let ny = gy as f32 / rows as f32;
            let y = rect.top() + gy as f32 * ch;
            for gx in 0..cols {
                let nx = gx as f32 / cols as f32;
                let v1 = (nx * 6.5 + t).sin();
                let v2 = (ny * 5.2 - t * 0.8).sin();
                let v3 = ((nx * 4.5 + ny * 4.5) + t * 0.65).sin();
                let dx = nx - 0.5 + 0.25 * (t * 0.5).sin();
                let dy = ny - 0.5 + 0.25 * (t * 0.37).cos();
                let v4 = ((dx * dx + dy * dy).sqrt() * (11.0 + beat * 3.0) - t * 1.8).sin();
                let v = (v1 + v2 + v3 + v4) * 0.25; // -1..1
                let phase = (v * 0.5 + 0.5) * TAU + t * 0.4;
                let r = ((0.5 + 0.5 * (phase + 0.0).sin()) * 115.0 * intensity) as u8;
                let g = ((0.5 + 0.5 * (phase + 2.1).sin()) * 92.0 * intensity) as u8;
                let b = ((0.5 + 0.5 * (phase + 4.2).sin()) * 168.0 * intensity + 14.0) as u8;
                p.rect_filled(
                    Rect::from_min_size(pos2(rect.left() + gx as f32 * cw, y), vec2(cw + 0.75, ch + 0.75)),
                    0.0,
                    Color32::from_rgb(r, g, b),
                );
            }
        }
        self.paint_horizon_grid(p, rect, intensity * 0.9);
    }

    fn paint_tunnel(&self, p: &egui::Painter, rect: Rect, intensity: f32) {
        let t = self.time;
        let rings = 18usize;
        let sides = 10usize;
        let max_r = rect.width().hypot(rect.height()) * 0.62;
        let mut prev_ring: Vec<Pos2> = Vec::with_capacity(sides);
        for r_idx in 0..rings {
            let z = ((r_idx as f32 - (t * (2.6 + self.bass * 2.2)).fract()).rem_euclid(rings as f32)
                + 0.25)
                / rings as f32;
            let persp = z * z;
            let rad = persp * max_r * (1.0 + self.beat_kick * 0.14);
            let twist = t * 0.8 + (1.0 - z) * 2.4;
            let ox = (t * 0.7 + (1.0 - z) * 3.0).sin() * rect.width() * 0.14 * (1.0 - persp);
            let oy = (t * 0.53 + (1.0 - z) * 2.6).cos() * rect.height() * 0.12 * (1.0 - persp);
            let cx = rect.center().x + ox;
            let cy = rect.center().y + oy;

            let band_boost = self.bands[(r_idx * 32 / rings).min(31)];
            let a = ((20.0 + 185.0 * persp + 60.0 * band_boost) * intensity).min(255.0) as u8;
            let hue = r_idx % 3;
            let col = match hue {
                0 => Color32::from_rgba_unmultiplied(64, 240, 255, a),
                1 => Color32::from_rgba_unmultiplied(255, 76, 188, a),
                _ => Color32::from_rgba_unmultiplied(255, 198, 74, a),
            };
            let mut ring_pts = Vec::with_capacity(sides);
            for s in 0..sides {
                let ang = twist + s as f32 * TAU / sides as f32;
                ring_pts.push(pos2(cx + ang.cos() * rad, cy + ang.sin() * rad));
            }
            for s in 0..sides {
                let next = (s + 1) % sides;
                p.line_segment([ring_pts[s], ring_pts[next]], Stroke::new(1.0 + persp * 1.4, col));
                if !prev_ring.is_empty() && r_idx > 0 {
                    let strut_a = (a as f32 * 0.42) as u8;
                    p.line_segment(
                        [prev_ring[s], ring_pts[s]],
                        Stroke::new(1.0, Color32::from_rgba_unmultiplied(90, 140, 255, strut_a)),
                    );
                }
            }
            prev_ring = ring_pts;
        }
    }

    fn paint_clean_crt(&self, p: &egui::Painter, rect: Rect) {
        let step = 48.0;
        let col = Color32::from_rgba_unmultiplied(36, 52, 92, 42);
        let mut x = rect.left();
        while x < rect.right() {
            p.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], Stroke::new(1.0, col));
            x += step;
        }
        let mut y = rect.top();
        while y < rect.bottom() {
            p.line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], Stroke::new(1.0, col));
            y += step;
        }
    }

    /// Classic Amiga/PC cracktro sine-wave scrolling marquee inside `rect`.
    pub fn paint_sine_scroller(&self, p: &egui::Painter, rect: Rect, text: &str) {
        theme::draw_bevel(p, rect, WELL, false);
        let clip = rect.shrink(2.0);
        let cp = p.with_clip_rect(clip);
        // Subtle copper horizon line inside the scroller well.
        cp.line_segment(
            [pos2(clip.left(), clip.center().y), pos2(clip.right(), clip.center().y)],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(46, 68, 120, 90)),
        );
        if text.is_empty() {
            return;
        }
        let chars: Vec<char> = text.chars().collect();
        let char_w = 10.0;
        let msg_w = (chars.len() as f32 * char_w).max(clip.width());
        let total_span = msg_w + clip.width() * 0.6;
        let offset = self.scroll_px % total_span;
        let base_x = clip.right() - offset;
        let amp = (clip.height() * 0.22).min(5.5) * (1.0 + self.mid * 0.35);

        for repeat in 0..2 {
            let start_x = base_x + repeat as f32 * total_span;
            for (i, &ch) in chars.iter().enumerate() {
                if ch == ' ' {
                    continue;
                }
                let x = start_x + i as f32 * char_w;
                if x < clip.left() - char_w || x > clip.right() + char_w {
                    continue;
                }
                let wave = (x * 0.032 - self.time * 4.2).sin();
                let y = clip.center().y + wave * amp;
                // Copper-cycle color per character.
                let col = if wave > 0.45 {
                    AMBER_HOT
                } else if wave > 0.0 {
                    CYAN
                } else if wave > -0.5 {
                    PHOSPHOR
                } else {
                    MAGENTA
                };
                cp.text(
                    pos2(x, y),
                    Align2::LEFT_CENTER,
                    ch.to_string(),
                    FontId::monospace(theme::FONT),
                    col,
                );
            }
        }
    }

    /// Subtle CRT scanlines across the whole viewport.
    pub fn paint_scanlines(&self, p: &egui::Painter, rect: Rect) {
        if !self.scanlines {
            return;
        }
        let col = Color32::from_rgba_unmultiplied(0, 2, 8, 36);
        let mut y = rect.top().floor();
        while y < rect.bottom() {
            p.line_segment(
                [pos2(rect.left(), y), pos2(rect.right(), y)],
                Stroke::new(1.0, col),
            );
            y += 3.0;
        }
    }
}

/// Zero-crossing triggered stereo oscilloscope (ProTracker / FT2 style).
pub fn paint_scope(p: &egui::Painter, rect: Rect, left: &[f32], right: &[f32]) {
    theme::draw_bevel(p, rect, WELL, false);
    let inner = rect.shrink(3.0);
    // CRT graticule grid.
    let mid = inner.center().y.round();
    p.line_segment(
        [pos2(inner.left(), mid), pos2(inner.right(), mid)],
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(46, 86, 98, 120)),
    );
    for q in [0.25f32, 0.5, 0.75] {
        let gx = inner.left() + inner.width() * q;
        p.line_segment(
            [pos2(gx, inner.top()), pos2(gx, inner.bottom())],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(36, 56, 86, 80)),
        );
    }

    let n = left.len().min(right.len());
    if n < 64 {
        return;
    }
    // Find rising-edge zero-crossing trigger in the first half so the wave locks steady.
    let window = (n / 2).min(384);
    let mut trig = 0usize;
    let search_end = n - window;
    for i in 1..search_end {
        let a = 0.5 * (left[i - 1] + right[i - 1]);
        let b = 0.5 * (left[i] + right[i]);
        if a <= 0.0 && b > 0.0 {
            trig = i;
            break;
        }
    }
    let slice_l = &left[trig..trig + window];
    let slice_r = &right[trig..trig + window];
    let cols = ((inner.width() / 2.0).floor() as usize).max(2);
    let amp = inner.height() * 0.44;

    let mut pts_l = Vec::with_capacity(cols);
    let mut pts_r = Vec::with_capacity(cols);
    for i in 0..cols {
        let idx = i * (window - 1) / (cols - 1);
        let x = inner.left() + i as f32 * (inner.width() / (cols - 1) as f32);
        let yl = (mid - slice_l[idx].clamp(-1.0, 1.0) * amp).clamp(inner.top(), inner.bottom());
        let yr = (mid - slice_r[idx].clamp(-1.0, 1.0) * amp).clamp(inner.top(), inner.bottom());
        pts_l.push(pos2(x, yl));
        pts_r.push(pos2(x, yr));
    }
    // Phosphor glow under-stroke + crisp bright dual stereo traces.
    p.add(egui::Shape::line(
        pts_r.clone(),
        Stroke::new(3.0, Color32::from_rgba_unmultiplied(68, 255, 138, 52)),
    ));
    p.add(egui::Shape::line(pts_r, Stroke::new(1.2, PHOSPHOR)));
    p.add(egui::Shape::line(
        pts_l.clone(),
        Stroke::new(3.0, Color32::from_rgba_unmultiplied(66, 244, 255, 58)),
    ));
    p.add(egui::Shape::line(pts_l, Stroke::new(1.3, CYAN)));
}

/// 32-band segmented FFT spectrum analyzer with falling peak caps (FastTracker II / ScreamTracker style).
pub fn paint_spectrum(p: &egui::Painter, rect: Rect, bands: &[f32; 32], peaks: &[f32; 32]) {
    theme::draw_bevel(p, rect, WELL, false);
    let inner = rect.shrink(3.0);
    let gap = 2.0;
    let bw = ((inner.width() - gap * 31.0) / 32.0).max(2.0);
    let seg_h = 3.0;
    let seg_gap = 1.0;
    let n_segs = ((inner.height() + seg_gap) / (seg_h + seg_gap))
        .floor()
        .max(1.0) as i32;

    for b in 0..32 {
        let x = inner.left() + b as f32 * (bw + gap);
        let lit = (bands[b].clamp(0.0, 1.0) * n_segs as f32).round() as i32;
        let pk = (peaks[b].clamp(0.0, 1.0) * n_segs as f32).round() as i32 - 1;
        for s in 0..n_segs {
            let y = inner.bottom() - (s as f32 + 1.0) * (seg_h + seg_gap) + seg_gap;
            let frac = s as f32 / n_segs.max(1) as f32;
            let is_pk = peaks[b] > 0.03 && s == pk.clamp(0, n_segs - 1);
            let col = if is_pk {
                AMBER_HOT
            } else if s < lit {
                if frac >= 0.82 {
                    MAGENTA
                } else if frac >= 0.56 {
                    AMBER
                } else if frac >= 0.28 {
                    CYAN
                } else {
                    PHOSPHOR
                }
            } else {
                Color32::from_rgb(13, 18, 34)
            };
            p.rect_filled(Rect::from_min_size(pos2(x, y), vec2(bw, seg_h)), 0.0, col);
        }
    }
}
