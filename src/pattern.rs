//! The pattern language: one token a step, like a
//! tracker's column, so a bar of melody reads as a bar.
//!
//! ```text
//! 5 - - 4 3 - 2 .   a degree sounds, `-` holds it, `.` lets it go
//! 1' 7, #4 b7       `'` an octave up, `,` down; `#` and `b` alter it by a semitone
//! 5! 3? 2~          `!` accented, `?` soft, `~` played on some counties and loops, not others
//! x X o             a chord (chord tracks), a hit, an accent, a ghost (drums), a place to drift
//! |                 a bar line, for the eye only
//! %                 the bar before, again
//! { 1 . 5 . }*4     what is in the braces, four times
//! ```
//!
//! A note can carry a tracker's effect column after a colon, and several one after another
//! (`5:p:v46`):
//!
//! ```text
//! 1:a47    arpeggio: the note, 4 and 7 semitones over it, a tick each (hex; `A47` two ticks)
//! 1:k24    the same by degrees: the note, the third and the fifth over it (`K24` two ticks)
//! 5:p      portamento: glides from the track's last note (`p8`: over 8 tenths of a step)
//! 5:u3     scoops up into the note from 3 semitones under (`d3`: falls into it from over)
//! 5:v46    vibrato: 2 + 4 Hz, 6 twentieths of a semitone deep
//! 5:s4     swells from nothing over 4 steps (`f4`: fades to nothing over 4)
//! x:r3     struck 3 times a step for as long as it is held
//! 5:e3     dynamic mark (0 niente .. 8 fff; 5 mf is neutral); on `-` holds, ramps as a hairpin
//! 6:l      slur into this pitch with no new attack (`l4`: over 4 tenths of a step; `l0` instant)
//! 5:g3     per-note gate in tenths of a step (1 to 10)
//! ```
//!
//! Melody digits are degrees of the key; bass and arp digits are degrees above the chord's root
//! (1 the root, 3 its third, 5 its fifth, 7 its seventh, 8 the root an octave up), so an
//! arpeggio follows the chords without being written out again.

use crate::model::{Mode, TrackKind};

/// One step of a pattern.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Rest,
    Hold,
    /// A degree (0-based: `1` is 0), a semitone alteration and an octave shift.
    Note {
        deg: i32,
        acc: i32,
        oct: i32,
        vel: f32,
        maybe: bool,
    },
    /// A chord, a drum hit, or a place a drift may sound.
    Hit {
        vel: f32,
        maybe: bool,
    },
}

/// Dynamic mark multipliers: 0 niente, 1 ppp, 2 pp, 3 p, 4 mp, 5 mf (neutral), 6 f, 7 ff, 8 fff.
pub const DYNAMICS: [f32; 9] = [0.0, 0.25, 0.38, 0.55, 0.75, 1.0, 1.3, 1.65, 2.0];

/// A chord as the progression names it, for half a bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chord {
    /// The root's degree, 0-based, and its alteration (`b7` is 6 and -1).
    pub deg: i32,
    pub acc: i32,
    /// A forced third in semitones (3 minor, 4 major).
    pub third: Option<i32>,
    /// A forced fifth in semitones (6 diminished, 8 augmented).
    pub fifth: Option<i32>,
    pub seventh: bool,
    /// A forced seventh in semitones (9 dim7, 10 minor 7, 11 major 7).
    pub sev: Option<i32>,
    /// Adds the ninth (`tone(mode, 8)`).
    pub ninth: bool,
    /// 0, 2 or 4: a suspended second or fourth in place of the third.
    pub sus: i32,
    /// Bass chord degree: 0 root, 2 third (`^3`), 4 fifth (`^5`), 6 seventh (`^7`).
    pub bass: i32,
}

/// Semitones above the tonic of a degree (0-based, any octave) in `mode`.
pub fn degree(mode: Mode, deg: i32) -> i32 {
    let steps = mode.steps();
    steps[deg.rem_euclid(7) as usize] + 12 * deg.div_euclid(7)
}

impl Chord {
    /// Whether any chord tone was altered outside the diatonic mode.
    pub fn altered(self) -> bool {
        self.acc != 0 || self.third.is_some() || self.fifth.is_some() || self.sev.is_some()
    }

    /// Semitones above the tonic of the chord's root.
    pub fn root(self, mode: Mode) -> i32 {
        degree(mode, self.deg) + self.acc
    }

    /// Semitones above the tonic of chord degree `k` (0 root, 1 second, 2 third, 3 fourth,
    /// 4 fifth, 5 sixth, 6 seventh, 7 the root an octave up, and on). A borrowed root (`b7`)
    /// takes a major chord with a minor seventh unless the token forced the third.
    pub fn tone(self, mode: Mode, k: i32) -> i32 {
        let root = self.root(mode);
        let oct = 12 * k.div_euclid(7);
        let k = k.rem_euclid(7);
        let diatonic = |k: i32| degree(mode, self.deg + k) - degree(mode, self.deg);
        let borrowed = self.acc != 0;
        let semis = match k {
            0 => 0,
            2 => match (self.sus, self.third) {
                (2, _) => {
                    if borrowed {
                        2
                    } else {
                        diatonic(1)
                    }
                }
                (4, _) => {
                    if borrowed {
                        5
                    } else {
                        diatonic(3)
                    }
                }
                (_, Some(t)) => t,
                _ if borrowed => 4,
                _ => diatonic(2),
            },
            4 => match self.fifth {
                Some(f) => f,
                None if borrowed => 7,
                None => diatonic(4),
            },
            6 => match self.sev {
                Some(s) => s,
                None if borrowed => 10,
                None => diatonic(6),
            },
            1 if borrowed => 2,
            3 if borrowed => 5,
            5 if borrowed => 9,
            _ => diatonic(k),
        };
        root + semis + oct
    }

    /// The chord's pitch classes above the tonic, root first: three, plus seventh and/or ninth.
    pub fn tones(self, mode: Mode) -> Vec<i32> {
        let mut v = vec![self.tone(mode, 0), self.tone(mode, 2), self.tone(mode, 4)];
        if self.seventh {
            v.push(self.tone(mode, 6));
        }
        if self.ninth {
            v.push(self.tone(mode, 8));
        }
        v
    }
}

/// What a step's note does while it sounds: a tracker's effect column.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fx {
    pub art: Option<&'static str>,
    pub shift: f32,
    pub ms: f32,
    /// The two offsets of an arpeggio, whether they are degrees (not semitones), and how many
    /// ticks each of its three notes lasts (0: none).
    pub arp: [i32; 2],
    pub arp_degrees: bool,
    pub arp_ticks: u32,
    /// Steps a glide from the track's last note takes (0: none).
    pub porta: f32,
    /// Semitones away the note starts (under it when negative), gliding in.
    pub scoop: f32,
    /// Vibrato: Hz and semitones.
    pub vib: [f32; 2],
    /// Steps a swell from nothing takes, or (negative) a fade to nothing.
    pub vol: f32,
    /// Strikes a step (0 and 1: the one).
    pub retrig: u32,
    /// Dynamic mark index 0..=8 (`:eN`).
    pub expr: Option<u8>,
    /// Slur glide time in steps (`:l`, `:lN` tenths of a step).
    pub slur: Option<f32>,
    /// Per-note gate fraction 0.1..=1.0 (`:gN` tenths of a step).
    pub gate: Option<f32>,
}

impl Fx {
    pub fn any(&self) -> bool {
        *self != Fx::default()
    }
}

/// A pattern's tokens as they play: bar lines dropped, `%` and `{ }*n` written out.
pub fn expand(s: &str) -> Result<Vec<&str>, String> {
    // Groups first. A group that holds a bar line is whole bars, so its repeats are bars too.
    let mut flat: Vec<&str> = Vec::new();
    let mut group: Option<usize> = None;
    for tok in s.split_whitespace() {
        if tok == "{" {
            if group.is_some() {
                return Err("{ inside {".to_string());
            }
            group = Some(flat.len());
        } else if let Some(n) = tok.strip_prefix("}*") {
            let from = group.take().ok_or("} with no {")?;
            let n: usize = n.parse().map_err(|_| format!("{tok:?}: }}*n"))?;
            if !(1..=64).contains(&n) {
                return Err(format!("{tok:?}: 1 to 64 times"));
            }
            let len = flat.len() - from;
            let bars = flat[from..].contains(&"|");
            for _ in 1..n {
                if bars {
                    flat.push("|");
                }
                flat.extend_from_within(from..from + len);
            }
        } else if tok == "}" {
            return Err("} needs its count: }*n".to_string());
        } else {
            flat.push(tok);
        }
    }
    if group.is_some() {
        return Err("{ never closed".to_string());
    }
    let mut out = Vec::with_capacity(flat.len());
    // Where the bar being written began, and the bar before it.
    let mut bar_at = 0;
    let mut last: Option<(usize, usize)> = None;
    for tok in flat {
        match tok {
            "|" => {
                if out.len() > bar_at {
                    last = Some((bar_at, out.len()));
                }
                bar_at = out.len();
            }
            "%" => {
                let (a, b) = last.ok_or("% with no bar before it")?;
                if out.len() != bar_at {
                    return Err("% stands for a whole bar".to_string());
                }
                out.extend_from_within(a..b);
            }
            _ => out.push(tok),
        }
    }
    Ok(out)
}

pub fn art(s: &str) -> Option<&'static str> {
    [
        "sus", "leg", "spic", "stac", "pizz", "trem", "mute", "marc", "sfz", "roll", "vib",
        "nv",
    ]
    .into_iter()
    .find(|&a| a == s)
}
pub fn cell(tok: &str, kind: TrackKind) -> Result<Vec<Step>, String> {
    let body = tok.split(':').next().unwrap();
    if !body.contains(['+', '_']) {
        return Ok(vec![token(body, kind)?]);
    }
    let notes = body.trim_end_matches(['!', '?', '~']);
    let suffix = &body[notes.len()..];
    let v = notes
        .split(['+', '_'])
        .map(|n| token(&format!("{n}{suffix}"), kind))
        .collect::<Result<Vec<_>, _>>()?;
    if v.len() > 16
        || (body.contains('+') && body.contains('_'))
        || v.iter().any(|n| !matches!(n, Step::Note { .. }))
    {
        return Err(format!("{tok}: expected a divisi or run of degrees"));
    }
    Ok(v)
}
/// Parses a pattern for a track of `kind` into its steps.
pub fn parse(s: &str, kind: TrackKind) -> Result<Vec<Step>, String> {
    expand(s)?
        .into_iter()
        .map(|tok| cell(tok, kind).map(|c| c[0]))
        .collect()
}

/// The effect each step of a pattern carries (most carry none).
pub fn parse_fx(s: &str) -> Result<Vec<Fx>, String> {
    expand(s)?.into_iter().map(fx).collect()
}

fn fx(tok: &str) -> Result<Fx, String> {
    let mut out = Fx::default();
    let hex = |c: Option<char>| {
        c.and_then(|c| c.to_digit(16))
            .ok_or_else(|| format!("{tok:?}: a digit is missing"))
    };
    for part in tok.split(':').skip(1) {
        let mut ch = part.chars();
        let kind = ch
            .next()
            .ok_or_else(|| format!("{tok:?}: an empty effect"))?;
        let rest = ch.as_str();
        let num = |default: f32| -> Result<f32, String> {
            if rest.is_empty() {
                Ok(default)
            } else {
                rest.parse::<f32>()
                    .map_err(|_| format!("{tok:?}: {rest:?} is not a number"))
            }
        };
        match kind {
            'a' | 'A' | 'k' | 'K' => {
                let mut d = rest.chars();
                out.arp = [hex(d.next())? as i32, hex(d.next())? as i32];
                if d.next().is_some() {
                    return Err(format!("{tok:?}: an arpeggio takes two digits"));
                }
                out.arp_degrees = matches!(kind, 'k' | 'K');
                out.arp_ticks = if kind.is_ascii_uppercase() { 2 } else { 1 };
            }
            '@' => out.art = Some(art(rest).ok_or_else(|| format!("{tok}: unknown articulation"))?),
            '<' | '>' if !rest.is_empty() && (0.0..=9.0).contains(&num(0.)?) => {
                out.shift = num(0.)? * if kind == '<' { -0.1 } else { 0.1 }
            }
            't' if !rest.is_empty() && num(0.)?.abs() <= 100. => out.ms = num(0.)?,
            'p' => out.porta = num(5.0)? / 10.0,
            'u' => out.scoop = -num(2.0)?,
            'd' => out.scoop = num(2.0)?,
            'v' => {
                let mut d = rest.chars();
                out.vib = [2.0 + hex(d.next())? as f32, hex(d.next())? as f32 * 0.05];
            }
            's' => out.vol = num(2.0)?,
            'f' => out.vol = -num(2.0)?,
            'r' => out.retrig = num(2.0)? as u32,
            'e' => {
                let mut d = rest.chars();
                let c = d
                    .next()
                    .ok_or_else(|| format!("{tok:?}: dynamic mark needs a digit 0 to 8"))?;
                if d.next().is_some() || !('0'..='8').contains(&c) {
                    return Err(format!("{tok:?}: dynamic mark is 0 to 8"));
                }
                out.expr = Some(c as u8 - b'0');
            }
            'l' => {
                let v = num(1.0)? / 10.0;
                if !(0.0..=4.0).contains(&v) {
                    return Err(format!("{tok:?}: slur is 0 to 40 tenths of a step"));
                }
                out.slur = Some(v);
            }
            'g' => {
                if rest.is_empty() {
                    return Err(format!("{tok:?}: gate needs 1 to 10"));
                }
                let v = rest
                    .parse::<f32>()
                    .map_err(|_| format!("{tok:?}: {rest:?} is not a number"))?
                    / 10.0;
                if !(0.1..=1.0).contains(&v) {
                    return Err(format!("{tok:?}: gate is 1 to 10 tenths of a step"));
                }
                out.gate = Some(v);
            }
            _ => {
                return Err(format!(
                    "{tok:?}: no effect {kind:?} (a k p u d v s f r e l g)"
                ));
            }
        }
    }
    if out.porta < 0.0 || out.porta > 16.0 || out.vol.abs() > 64.0 || out.retrig > 8 {
        return Err(format!("{tok:?}: an effect out of range"));
    }
    Ok(out)
}

fn token(tok: &str, kind: TrackKind) -> Result<Step, String> {
    match tok {
        "." => return Ok(Step::Rest),
        "-" => return Ok(Step::Hold),
        _ => {}
    }
    // Trailing marks: velocity and chance.
    let mut body = tok;
    let mut vel = 1.0;
    let mut maybe = false;
    while let Some(c) = body.chars().last() {
        match c {
            '!' => vel = 1.3,
            '?' => vel = 0.55,
            '~' => maybe = true,
            _ => break,
        }
        body = &body[..body.len() - 1];
    }
    let hits = matches!(kind, TrackKind::Chord | TrackKind::Drum | TrackKind::Drift);
    match body {
        "x" if hits => return Ok(Step::Hit { vel, maybe }),
        "X" if hits => {
            return Ok(Step::Hit {
                vel: vel * 1.3,
                maybe,
            });
        }
        "o" if hits => {
            return Ok(Step::Hit {
                vel: vel * 0.5,
                maybe,
            });
        }
        _ => {}
    }
    if matches!(kind, TrackKind::Chord | TrackKind::Drift) {
        return Err(format!("{tok:?}: a {kind:?} track takes x, X, o, - and ."));
    }
    let mut acc = 0;
    let mut rest = body;
    while let Some(r) = rest.strip_prefix('#') {
        acc += 1;
        rest = r;
    }
    while let Some(r) = rest.strip_prefix('b') {
        acc -= 1;
        rest = r;
    }
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() {
        return Err(format!("{tok:?} is not a step"));
    }
    let n: i32 = digits.parse().map_err(|_| format!("{tok:?}: bad number"))?;
    if !(1..=15).contains(&n) {
        return Err(format!("{tok:?}: degrees run 1 to 15"));
    }
    let mut oct = 0;
    for c in rest[digits.len()..].chars() {
        match c {
            '\'' => oct += 1,
            ',' => oct -= 1,
            _ => return Err(format!("{tok:?}: what is {c:?}?")),
        }
    }
    Ok(Step::Note {
        deg: n - 1,
        acc,
        oct,
        vel,
        maybe,
    })
}

/// A list of plain degrees ("1 3 5 8"), 0-based.
pub fn degrees(s: &str) -> Result<Vec<i32>, String> {
    s.split_whitespace()
        .map(|t| match t.parse::<i32>() {
            Ok(n) if (1..=15).contains(&n) => Ok(n - 1),
            _ => Err(format!("{t:?} is not a degree 1 to 15")),
        })
        .collect()
}

/// A progression, two chords a bar (a bar's one chord fills both halves).
pub fn chords(s: &str, _mode: Mode) -> Result<Vec<Chord>, String> {
    let mut out = Vec::new();
    for tok in expand(s)? {
        match tok.split_once('/') {
            Some((a, b)) => {
                out.push(chord(a)?);
                out.push(chord(b)?);
            }
            None => {
                let c = chord(tok)?;
                out.push(c);
                out.push(c);
            }
        }
    }
    Ok(out)
}

fn chord(tok: &str) -> Result<Chord, String> {
    let mut rest = tok;
    let mut acc = 0;
    if let Some(r) = rest.strip_prefix('#') {
        acc = 1;
        rest = r;
    } else if let Some(r) = rest.strip_prefix('b') {
        acc = -1;
        rest = r;
    }
    let mut ch = rest.chars();
    let d = ch
        .next()
        .and_then(|c| c.to_digit(10))
        .ok_or_else(|| format!("chord {tok:?}: a degree 1 to 7 first"))?;
    if !(1..=7).contains(&d) {
        return Err(format!("chord {tok:?}: a degree 1 to 7 first"));
    }
    let mut rest = ch.as_str();
    let mut third = None;
    let mut fifth = None;
    let mut is_dim = false;
    if let Some(r) = rest.strip_prefix('m') {
        third = Some(3);
        rest = r;
    } else if let Some(r) = rest.strip_prefix('M') {
        third = Some(4);
        rest = r;
    } else if let Some(r) = rest.strip_prefix('o') {
        third = Some(3);
        fifth = Some(6);
        is_dim = true;
        rest = r;
    } else if let Some(r) = rest.strip_prefix('+') {
        third = Some(4);
        fifth = Some(8);
        rest = r;
    }
    let mut seventh = false;
    let mut sev = None;
    if let Some(r) = rest.strip_prefix("7b") {
        seventh = true;
        sev = Some(10);
        rest = r;
    } else if let Some(r) = rest.strip_prefix("7#") {
        seventh = true;
        sev = Some(11);
        rest = r;
    } else if let Some(r) = rest.strip_prefix('7') {
        seventh = true;
        if is_dim {
            sev = Some(9);
        }
        rest = r;
    }
    let mut ninth = false;
    if let Some(r) = rest.strip_prefix('9') {
        ninth = true;
        rest = r;
    }
    let sus = if let Some(r) = rest.strip_prefix("s2") {
        rest = r;
        2
    } else if let Some(r) = rest.strip_prefix("s4") {
        rest = r;
        4
    } else {
        0
    };
    let bass = if let Some(r) = rest.strip_prefix("^3") {
        rest = r;
        2
    } else if let Some(r) = rest.strip_prefix("^5") {
        rest = r;
        4
    } else if let Some(r) = rest.strip_prefix("^7") {
        rest = r;
        6
    } else {
        0
    };
    if !rest.is_empty() {
        return Err(format!(
            "chord {tok:?}: what is {rest:?}? (m, M, o, +, 7, 7b, 7#, 9, s2, s4, ^3, ^5, ^7)"
        ));
    }
    Ok(Chord {
        deg: d as i32 - 1,
        acc,
        third,
        fifth,
        seventh,
        sev,
        ninth,
        sus,
        bass,
    })
}

/// Parses a section's rubato/tempo lane into one tempo multiplier per step.
/// One token a bar, or `a/b` for its halves (`92` ramp anchor, `-` carry through, `60!` jump).
pub fn tempo(s: &str, bars: u32, bar: u32) -> Result<Vec<f32>, String> {
    let toks = expand(s)?;
    if toks.len() as u32 != bars {
        return Err(format!(
            "tempo lane has {} bars, section has {bars}",
            toks.len()
        ));
    }
    let bar = bar.max(1);
    let total = (bars * bar) as usize;
    if total == 0 {
        return Ok(Vec::new());
    }
    let parse_anchor = |t: &str| -> Result<Option<(f32, bool)>, String> {
        if t == "-" {
            return Ok(None);
        }
        let (num_s, jump) = match t.strip_suffix('!') {
            Some(r) => (r, true),
            None => (t, false),
        };
        let pct: f32 = num_s
            .parse()
            .map_err(|_| format!("tempo {t:?}: expected percentage 20 to 300 or '-'"))?;
        if !(20.0..=300.0).contains(&pct) {
            return Err(format!("tempo {t:?}: percentage must be 20 to 300"));
        }
        Ok(Some((pct / 100.0, jump)))
    };

    let mut anchors: Vec<(usize, f32, bool)> = Vec::new();
    for (b, tok) in toks.iter().enumerate() {
        let step0 = b * bar as usize;
        let count = tok.split('/').count();
        if count > bar as usize {
            return Err("more tempo anchors than steps".into());
        }
        for (i, anchor) in tok.split('/').enumerate() {
            let (a, pause) = anchor.split_once('+').unwrap_or((anchor, "0"));
            if pause.parse::<u16>().is_err() {
                return Err(format!("bad breath {pause}"));
            }
            if let Some((v, jump)) = parse_anchor(a)? {
                anchors.push((step0 + i * bar as usize / count, v, jump));
            }
        }
    }
    if anchors.first().is_none_or(|a| a.0 > 0) {
        anchors.insert(0, (0, 1.0, false));
    }

    let mut out = vec![1.0f32; total];
    for w in anchors.windows(2) {
        let (k0, v0, _) = w[0];
        let (k1, v1, jump) = w[1];
        if jump || k1 <= k0 {
            for slot in &mut out[k0..k1.min(total)] {
                *slot = v0;
            }
        } else {
            let span = (k1 - k0) as f32;
            for (i, slot) in out[k0..k1.min(total)].iter_mut().enumerate() {
                *slot = v0 + (v1 - v0) * (i as f32 / span);
            }
        }
    }
    let &(k_last, v_last, _) = anchors.last().unwrap();
    for slot in &mut out[k_last.min(total)..total] {
        *slot = v_last;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_read_as_written() {
        let p = parse("5 - | #4' b7,? 1~ .", TrackKind::Melody).unwrap();
        assert_eq!(p.len(), 6);
        assert_eq!(p[1], Step::Hold);
        assert_eq!(
            p[2],
            Step::Note {
                deg: 3,
                acc: 1,
                oct: 1,
                vel: 1.0,
                maybe: false
            }
        );
        assert_eq!(
            p[3],
            Step::Note {
                deg: 6,
                acc: -1,
                oct: -1,
                vel: 0.55,
                maybe: false
            }
        );
        assert!(matches!(p[4], Step::Note { maybe: true, .. }));
        assert!(parse("x", TrackKind::Melody).is_err());
        assert!(parse("5", TrackKind::Chord).is_err());
        assert!(parse("0", TrackKind::Melody).is_err());
        assert!(parse("5q", TrackKind::Melody).is_err());
    }

    #[test]
    fn chords_follow_the_mode_and_borrowed_roots_are_major() {
        let c = chords("1 4/5M 6 b7", Mode::Minor).unwrap();
        assert_eq!(c.len(), 8);
        // i in D minor: D F A.
        assert_eq!(c[0].tones(Mode::Minor), vec![0, 3, 7]);
        // V with a forced major third: A C# E.
        assert_eq!(c[3].tones(Mode::Minor), vec![7, 11, 14]);
        // VI: Bb D F.
        assert_eq!(c[4].tones(Mode::Minor), vec![8, 12, 15]);
        // An alteration is against the mode: b7 in D minor lowers C to B, and a borrowed root
        // is major: B D# F#.
        assert_eq!(c[6].root(Mode::Minor), 9);
        assert_eq!(c[6].tones(Mode::Minor), vec![9, 13, 16]);
        // sus4 on I in C: C F G; v minor with its seventh: G Bb D F.
        let s = chords("1s4 5m7", Mode::Major).unwrap();
        assert_eq!(s[0].tones(Mode::Major), vec![0, 5, 7]);
        assert_eq!(s[2].tones(Mode::Major), vec![7, 10, 14, 17]);
        assert!(chords("8", Mode::Major).is_err());
        assert!(chords("1q", Mode::Major).is_err());
    }

    #[test]
    fn bars_repeat_and_groups_repeat() {
        assert_eq!(
            expand("1 . | % | 5 -").unwrap(),
            ["1", ".", "1", ".", "5", "-"]
        );
        assert_eq!(
            expand("{ 1 2 | 3 4 }*2 | % | 5").unwrap(),
            ["1", "2", "3", "4", "1", "2", "3", "4", "3", "4", "5"]
        );
        assert_eq!(expand("{ 1 2 }*2 | %").unwrap().len(), 8);
        assert_eq!(parse("{ x . }*3 X", TrackKind::Drum).unwrap().len(), 7);
        assert!(expand("% 1").is_err());
        assert!(expand("{ 1 2").is_err());
        assert!(expand("1 }*2").is_err());
        assert_eq!(chords("{ 1 4 }*2 5", Mode::Major).unwrap().len(), 10);
    }

    #[test]
    fn a_note_carries_its_effects() {
        // `x` is no melody step, with or without an effect.
        assert!(parse("5 x:r3", TrackKind::Melody).is_err());
        let s = "5!:a47 -:f2 1:p:v46 2:u3 3:K24 .";
        let steps = parse(s, TrackKind::Melody).unwrap();
        let fx = parse_fx(s).unwrap();
        assert_eq!(steps.len(), 6);
        assert!(matches!(steps[0], Step::Note { deg: 4, .. }));
        assert_eq!(
            (fx[0].arp, fx[0].arp_ticks, fx[0].arp_degrees),
            ([4, 7], 1, false)
        );
        assert_eq!(fx[1].vol, -2.0);
        assert_eq!(fx[2].porta, 0.5);
        assert_eq!(fx[2].vib, [6.0, 0.3]);
        assert_eq!(fx[3].scoop, -3.0);
        assert_eq!(
            (fx[4].arp, fx[4].arp_ticks, fx[4].arp_degrees),
            ([2, 4], 2, true)
        );
        assert!(!fx[5].any());
        assert_eq!(parse_fx("x:r3").unwrap()[0].retrig, 3);
        assert!(parse_fx("5:z").is_err());
        assert!(parse_fx("5:a4").is_err());
    }

    #[test]
    fn dynamics_slurs_and_gates_read_as_written() {
        let f = parse_fx("5:e3 -:e7 6:l 6:l4 5:g3 -:f2").unwrap();
        assert_eq!(f[0].expr, Some(3));
        assert_eq!(f[1].expr, Some(7));
        assert_eq!(f[2].slur, Some(0.1));
        assert_eq!(f[3].slur, Some(0.4));
        assert_eq!(f[4].gate, Some(0.3));
        assert_eq!(f[5].vol, -2.0);
        assert!(parse_fx("5:e9").is_err());
        assert!(parse_fx("5:e").is_err());
        assert!(parse_fx("5:g0").is_err());
        assert!(parse_fx("5:g").is_err());
        assert!(parse_fx("5:l99").is_err());
    }

    #[test]
    fn old_chords_parse_as_they_did() {
        let lib = crate::engine::library();
        for s in &lib.songs {
            for sec in s.sections.values() {
                if sec.key.is_some() || sec.mode.is_some() {
                    continue;
                }
                if s.name.starts_with("orch-")
                    || s.name.starts_with("orch2-")
                    || s.name.starts_with("boot2-")
                {
                    continue;
                }
                let parsed = chords(&sec.chords, s.mode).unwrap();
                for c in parsed {
                    assert_eq!(c.fifth, None);
                    assert_eq!(c.sev, None);
                    assert!(!c.ninth);
                    assert_eq!(c.bass, 0);
                }
            }
        }
    }

    #[test]
    fn new_chords_spell_correctly() {
        // C major: 0=C, 2=D, 4=E, 5=F, 7=G, 9=A, 11=B
        let c = chords("7o7 2o7b 5+ 17b 47# 19 1^3", Mode::Major).unwrap();
        // 7o7 -> B D F Ab (11, 14, 17, 20)
        assert_eq!(c[0].tones(Mode::Major), vec![11, 14, 17, 20]);
        // 2o7b -> D F Ab C (2, 5, 8, 12)
        assert_eq!(c[2].tones(Mode::Major), vec![2, 5, 8, 12]);
        // 5+ -> G B D# (7, 11, 15)
        assert_eq!(c[4].tones(Mode::Major), vec![7, 11, 15]);
        // 17b -> C E G Bb (0, 4, 7, 10)
        assert_eq!(c[6].tones(Mode::Major), vec![0, 4, 7, 10]);
        // 47# -> F A C E (5, 9, 12, 16)
        assert_eq!(c[8].tones(Mode::Major), vec![5, 9, 12, 16]);
        // 19 contains D (14)
        assert!(c[10].tones(Mode::Major).contains(&14));
        // 1^3 has bass == 2
        assert_eq!(c[12].bass, 2);
    }

    #[test]
    fn a_tempo_lane_ramps_holds_and_jumps() {
        let t = tempo("100 - 80 80!", 4, 4).unwrap();
        assert_eq!(t.len(), 16);
        assert!((t[0] - 1.0).abs() < 1e-5);
        assert!((t[4] - 0.9).abs() < 1e-5);
        assert!((t[8] - 0.8).abs() < 1e-5);
        assert!((t[12] - 0.8).abs() < 1e-5);
        assert!((t[15] - 0.8).abs() < 1e-5);

        let j = tempo("100 - 80 60!", 4, 4).unwrap();
        assert!((j[8] - 0.8).abs() < 1e-5);
        assert!((j[11] - 0.8).abs() < 1e-5);
        assert!((j[12] - 0.6).abs() < 1e-5);

        assert!(tempo("100 - 80", 4, 4).is_err());
        assert!(tempo("10 - - -", 4, 4).is_err());
    }

    #[test]
    fn expressive_cells() {
        let s = "1+3+5':@spic:<2 1_2_3:t-18 - 5:>3:t+12";
        let fx = parse_fx(s).unwrap();
        assert_eq!(fx[0].art, Some("spic"));
        assert_eq!(fx[0].shift, -0.2);
        assert_eq!(fx[1].ms, -18.);
        assert_eq!(fx[3].ms, 12.);
        assert_eq!(parse(s, TrackKind::Melody).unwrap().len(), 4);
        for bad in ["1+", "1_2+3", "1+.", "1_-"] {
            assert!(parse(bad, TrackKind::Melody).is_err())
        }
        assert!(parse_fx("1:@unknown").is_err());
        let t = tempo("100/98/96/92 - 88+60", 3, 16).unwrap();
        assert_eq!(t[8], 0.96);
        assert_eq!(t[32], 0.88);
    }
}
