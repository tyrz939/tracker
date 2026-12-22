use crate::{model::Stage, seq::TrackData, stage::Seat};
pub const NAMES: [&str; 6] = ["strings", "winds", "brass", "choir", "perc", "aux"];
pub fn index(bus: Option<&str>, seat: Option<&str>) -> usize {
    bus.and_then(|v| NAMES.iter().position(|&s| s == v))
        .unwrap_or_else(|| match seat.unwrap_or("") {
            "vln1" | "vln2" | "vla" | "vc" | "cb" => 0,
            "fl" | "ob" | "cl" | "bn" => 1,
            "hn" | "tpt" | "tbn" => 2,
            "choir" => 3,
            "timp" | "perc" => 4,
            _ => 5,
        })
}
#[derive(Clone, Debug, Default)]
struct Bus {
    dc: [f32; 2],
    low: [f32; 2],
    high: [f32; 2],
    power: f32,
}
impl Bus {
    fn run(&mut self, mut v: [f32; 2], hp: f32, sr: f32) -> [f32; 2] {
        for (c, x) in v.iter_mut().enumerate() {
            self.dc[c] += (*x - self.dc[c]) * (std::f32::consts::TAU * hp / sr);
            if self.dc[c].abs() < 1e-20 {
                self.dc[c] = 0.
            }
            *x -= self.dc[c];
            self.low[c] += (*x - self.low[c]) * (2000. / sr);
            self.high[c] += (*x - self.high[c]) * (1. - (-32000. / sr).exp());
            if self.high[c].abs() < 1e-20 {
                self.high[c] = 0.
            }
            if self.low[c].abs() < 1e-20 {
                self.low[c] = 0.
            }
            *x += 0.06 * (*x - self.high[c]) - 0.09 * self.low[c];
        }
        let power = (v[0] * v[0] + v[1] * v[1]) * 0.5;
        self.power += (power - self.power) / (sr * if power > self.power { 0.035 } else { 0.25 });
        let g = (self.power / 0.016).max(1.).powf(-1. / 7.).max(0.80);
        [v[0] * g, v[1] * g]
    }
}
#[derive(Clone, Debug)]
pub struct Mix {
    pub tracks: Vec<[Vec<f32>; 2]>,
    seats: Vec<Seat>,
    buses: [Bus; 6],
    send_dc: f32,
}
impl Mix {
    pub fn new(tracks: &[TrackData], s: Stage, sr: f32) -> Self {
        Self {
            tracks: tracks
                .iter()
                .map(|_| [vec![0.; 64], vec![0.; 64]])
                .collect(),
            seats: tracks
                .iter()
                .map(|t| Seat::new(t.pan, t.depth, s, sr))
                .collect(),
            buses: Default::default(),
            send_dc: 0.,
        }
    }
    pub fn pending(&self) -> bool {
        self.seats.iter().any(Seat::pending)
    }
    pub fn run(&mut self, tracks: &[TrackData], k: usize, sr: f32) -> [f32; 3] {
        let mut sum = [[0.; 2]; 6];
        let mut send = 0.;
        for ((t, seat), [l, r]) in tracks.iter().zip(&mut self.seats).zip(&self.tracks) {
            let [a, b] = seat.run([l[k], r[k]]);
            sum[t.bus][0] += a;
            sum[t.bus][1] += b;
            send += (a + b) * (0.18 + t.depth * 0.32);
        }
        self.send_dc += (send - self.send_dc) * (691. / sr);
        if self.send_dc.abs() < 1e-20 {
            self.send_dc = 0.
        }
        let mut y = [0., 0., send - self.send_dc];
        for (i, b) in self.buses.iter_mut().enumerate() {
            let [l, r] = b.run(sum[i], [30., 85., 45., 100., 25., 35.][i], sr);
            y[0] += l;
            y[1] += r;
        }
        y
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_dc() {
        let mut b = Bus::default();
        for _ in 0..10000 {
            b.run([1.; 2], 30., 48000.);
        }
        assert!(b.run([1.; 2], 30., 48000.)[0].abs() < 0.001);
        assert_eq!(index(None, Some("hn")), 2)
    }
}
