//! Image sources in a 25 x 40 x 18 m room. Ear spacing supplies path differences.
use crate::model::Stage;
#[derive(Clone, Debug)]
pub struct Seat {
    taps: Vec<[(usize, f32); 2]>,
    buf: Vec<[f32; 2]>,
    pos: usize,
    active: usize,
    air: [f32; 2],
    coef: f32,
}
impl Seat {
    pub fn new(pan: f32, depth: f32, s: Stage, sr: f32) -> Self {
        let x = pan * 8.;
        let y = 5. + depth * 10.;
        let mut taps = Vec::new();
        let mut len = 0;
        for (a, b, c) in [
            (0i32, 0i32, 0i32),
            (-1, 0, 0),
            (1, 0, 0),
            (0, -1, 0),
            (0, 1, 0),
            (0, 0, -1),
            (0, 0, 1),
            (-1, -1, 0),
            (1, -1, 0),
            (-1, 1, 0),
            (1, 1, 0),
            (-1, 0, 1),
            (1, 0, 1),
            (0, -1, 1),
            (0, 1, 1),
        ] {
            let image = |v: f32, k: i32, w: f32| if k == 0 { v } else { k as f32 * w - v };
            let dx = image(x, a, 25.);
            let dy = image(y - 2., b, 40.) + 2.;
            let dz = image(-7.5, c, 18.) + 7.5;
            let order = a.abs() + b.abs() + c.abs();
            taps.push(std::array::from_fn(|ear| {
                let sign = ear as f32 * 2. - 1.;
                let d = ((dx - sign * 0.095).powi(2) + dy * dy + dz * dz).sqrt();
                let delay = (d * s.size * sr / 343.).round() as usize;
                len = len.max(delay + 1);
                let g = if order == 0 {
                    (5. / d).sqrt()
                } else {
                    s.early * 0.67f32.powi(order) * 6. / d * (1. + 0.45 * sign * dx / d)
                };
                (delay, g)
            }))
        }
        Self {
            taps,
            buf: vec![[0.; 2]; len.next_power_of_two()],
            pos: 0,
            active: 0,
            air: [0.; 2],
            coef: 1. - (-std::f32::consts::TAU * (18000. - 12000. * depth) / sr).exp(),
        }
    }
    pub fn pending(&self) -> bool {
        self.active > 0
    }
    pub fn run(&mut self, v: [f32; 2]) -> [f32; 2] {
        if v != [0.; 2] {
            self.active = self.buf.len() + 128
        }
        if self.active == 0 {
            return [0.; 2];
        }
        self.active -= 1;
        for (a, x) in self.air.iter_mut().zip(v) {
            *a += (x - *a) * self.coef;
            if a.abs() < 1e-20 {
                *a = 0.
            }
        }
        self.buf[self.pos] = self.air;
        let mut y = [0.; 2];
        for (i, t) in self.taps.iter().enumerate() {
            for c in 0..2 {
                let (d, g) = t[c];
                let z = self.buf[self.pos.wrapping_sub(d) & (self.buf.len() - 1)];
                y[c] += g * if i == 0 { z[c] } else { (z[0] + z[1]) * 0.5 };
            }
        }
        self.pos = (self.pos + 1) & (self.buf.len() - 1);
        y
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn arrivals() {
        let near = Seat::new(-0.7, 0., Stage::default(), 48000.);
        let far = Seat::new(-0.7, 1., Stage::default(), 48000.);
        assert!(near.taps[0][0].0 < near.taps[0][1].0);
        assert!(near.taps[0][0].0 < far.taps[0][0].0);
        assert!(near.taps[0][0].1 > far.taps[0][0].1)
    }
}
