//! What a player does with a line that the score does not spell out: phrases swell and settle, high
//! notes carry a little more, strong beats are leaned on, and a long note is never held flat.
//! The figures follow the performance rules of the KTH school (phrase arch, high loud, metrical
//! accent, final softening), scaled by `[perform] phrase`.
use crate::pattern::Step;

/// How loud one note is over its life: decibels at its start, its fullest point and its end.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shape {
    pub db: [f32; 3],
    /// Samples to the fullest point and to the end.
    pub peak: u32,
    pub len: u32,
}
impl Shape {
    /// Decibels after `t` samples.
    pub fn at(&self, t: u32) -> f32 {
        let ease = |a: f32, b: f32, u: f32| a + (b - a) * u * u * (3. - 2. * u);
        if t < self.peak {
            ease(self.db[0], self.db[1], t as f32 / self.peak as f32)
        } else if t < self.len {
            let u = (t - self.peak) as f32 / (self.len - self.peak) as f32;
            ease(self.db[1], self.db[2], u)
        } else {
            self.db[2]
        }
    }
}

/// Where a note stands in its line.
#[derive(Clone, Copy, Debug)]
pub struct Note<'a> {
    pub pat: &'a [Step],
    /// Its step, and how many holds follow it.
    pub step: usize,
    pub holds: usize,
    /// Steps in a bar and in a beat.
    pub bar: usize,
    pub beat: usize,
    /// Whether its degrees are the pitches heard, so that a rising line can be told.
    pub melodic: bool,
}

/// How a note will sound.
#[derive(Clone, Copy, Debug)]
pub struct Sound {
    /// Its written length in samples and in seconds.
    pub len: u32,
    pub seconds: f32,
    /// Whether it is sustained, so that it can swell.
    pub held: bool,
    /// Whether the score already gives it a hairpin.
    pub marked: bool,
    /// Whether the next note is slurred to it.
    pub joined: bool,
}

/// Steps `[from, to)` of the phrase around a step. A beat of rest ends a phrase; a shorter gap is only
/// detached playing. A line that never rests is taken four bars at a time.
pub fn phrase(n: &Note) -> (usize, usize) {
    let rest = |k: usize| n.pat[k] == Step::Rest;
    let gap = n.beat.max(1);
    let (mut from, mut quiet) = (n.step, 0);
    for k in (0..n.step).rev() {
        quiet = if rest(k) { quiet + 1 } else { 0 };
        if quiet >= gap {
            break;
        }
        if !rest(k) {
            from = k;
        }
    }
    let (mut to, mut quiet) = (n.step + 1, 0);
    for k in n.step + 1..n.pat.len() {
        quiet = if rest(k) { quiet + 1 } else { 0 };
        if quiet >= gap {
            break;
        }
        if !rest(k) {
            to = k + 1;
        }
    }
    let long = 4 * n.bar.max(1);
    while to - from > long + n.bar {
        let cut = (from / n.bar.max(1)) * n.bar.max(1) + long;
        if n.step < cut {
            to = cut;
            break;
        }
        from = cut;
    }
    (from, to.max(n.step + 1))
}

fn pitch(s: Step) -> Option<f32> {
    match s {
        Step::Note { deg, acc, oct, .. } => Some(deg as f32 * 12. / 7. + (acc + 12 * oct) as f32),
        _ => None,
    }
}

/// Shapes a note. `chance` is a draw in [-1, 1].
pub fn shape(n: &Note, amount: f32, sound: Sound, chance: f32) -> Shape {
    let Sound {
        len,
        seconds,
        held,
        marked,
        joined,
    } = sound;
    let (from, to) = phrase(n);
    let span = (to - from) as f32;
    let depth = 3.2 * (span / (2 * n.bar.max(1)) as f32).min(1.);
    let end = n.step + n.holds + 1;
    // Whole notes under a tune breathe less than the tune.
    let part = if n.holds + 1 >= n.bar { 0.6 } else { 1. };
    let arc = |step: f32| {
        let u = ((step - from as f32) / span).clamp(0., 1.);
        depth * part * ((std::f32::consts::PI * u.powf(1.4)).sin() - 0.6)
    };
    let mut base = chance * 0.6;
    if n.melodic && let Some(p) = pitch(n.pat[n.step]) {
        let (sum, count) = n.pat[from..to]
            .iter()
            .filter_map(|&s| pitch(s))
            .fold((0., 0.), |(a, c), p| (a + p, c + 1.));
        base += ((p - sum / count) * 0.15).clamp(-1.2, 1.2);
    }
    if n.holds + 1 < n.beat {
        base += if n.step.is_multiple_of(n.bar.max(1)) {
            0.9
        } else if n.step.is_multiple_of(n.beat) {
            0.4
        } else {
            -0.5
        };
    }
    let start = base + arc(n.step as f32);
    if !held {
        return Shape {
            db: [amount * start; 3],
            peak: 0,
            len: 0,
        };
    }
    let swell = if marked {
        0.
    } else {
        ((seconds - 0.5) / 1.5).clamp(0., 1.) * 1.6
    };
    // A phrase settles as it ends, and a little before every breath on the way.
    let breath = n.pat.get(end) == Some(&Step::Rest);
    let close = match (marked || joined, end >= to) {
        (true, _) => 0.,
        (_, true) => 2.5,
        _ if breath => 1.8,
        _ => 0.,
    } * (seconds / 1.2).min(1.);
    let db = [
        start - 0.5 * swell,
        base + arc((n.step + end) as f32 * 0.5) + 0.6 * swell,
        base + arc(end as f32) - if joined { 0.2 } else { 0.8 } * swell - close,
    ];
    Shape {
        db: db.map(|x| amount * x),
        peak: (len as f32 * 0.4) as u32,
        len,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn line(s: &str) -> Vec<Step> {
        crate::pattern::parse(s, crate::model::TrackKind::Melody).unwrap()
    }
    fn at(pat: &[Step], step: usize) -> Note<'_> {
        let holds = pat[step + 1..].iter().take_while(|s| **s == Step::Hold).count();
        Note { pat, step, holds, bar: 8, beat: 2, melodic: true }
    }
    #[test]
    fn rests_part_phrases_and_gaps_do_not() {
        let p = line("1 . 2 . 3 - - - | . . . . 4 - 5 -");
        assert_eq!(phrase(&at(&p, 2)), (0, 8));
        assert_eq!(phrase(&at(&p, 12)), (12, 16));
        // Ten bars without a rest: four, four and the two left over.
        let p = line(&["1 - 2 - 3 - 4 -"; 10].join(" | "));
        assert_eq!(phrase(&at(&p, 0)), (0, 32));
        assert_eq!(phrase(&at(&p, 34)), (32, 64));
        assert_eq!(phrase(&at(&p, 78)), (64, 80));
    }
    #[test]
    fn a_phrase_swells_and_closes() {
        let p = line("1 - 2 - 3 - 4 - | 5 - 4 - 3 - - - | . . . . . . . .");
        let sound = Sound {
            len: 48000,
            seconds: 1.,
            held: true,
            marked: false,
            joined: false,
        };
        let of = |s: usize| shape(&at(&p, s), 1., sound, 0.);
        assert!(of(8).db[0] > of(0).db[0] + 1.5);
        let last = of(12);
        assert!(last.db[2] < last.db[1] - 2.);
        assert!(last.at(0) == last.db[0] && last.at(90000) == last.db[2]);
        // Nothing is moved by more than a few decibels, and no amount means no change.
        for s in (0..14).step_by(2) {
            assert!(of(s).db.iter().all(|d| d.abs() < 7.));
        }
        assert_eq!(shape(&at(&p, 0), 0., sound, 1.).db, [0.; 3]);
    }

    #[test]
    fn a_breath_lets_the_note_settle() {
        let sound = Sound {
            len: 48000,
            seconds: 1.,
            held: true,
            marked: false,
            joined: false,
        };
        let fall = |line_: &str, sound: Sound| {
            let p = line(line_);
            let s = shape(&at(&p, 4), 1., sound, 0.);
            s.db[1] - s.db[2]
        };
        // The same note going on, breathing, and ending the phrase.
        let on = fall("1 - 2 - 3 - - - | 4 - 3 - 2 - 1 -", sound);
        let breath = fall("1 - 2 - 3 - - . | 4 - 3 - 2 - 1 -", sound);
        let end = fall("1 - 2 - 3 - - - | . . 3 - 2 - 1 -", sound);
        assert!(breath > on + 1. && end > breath, "{on} {breath} {end}");
        // A hairpin in the score is left alone.
        let marked = Sound { marked: true, ..sound };
        assert!(fall("1 - 2 - 3 - - . | 4 - 3 - 2 - 1 -", marked) < 0.5);
    }
}
