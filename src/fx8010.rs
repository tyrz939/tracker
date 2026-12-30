//! The tracker's effects as a program for the Audigy's FX8010 DSP: the reverb and the space, the
//! ping-pong echo, the chorus, the DC blocker and a look-ahead limiter, run by the sound card
//! at 48 kHz while the Pentium III only makes the voices.
//!
//! [`Patch::new`] assembles it, [`Settings`] are what a song changes while it runs, and
//! [`Machine`] runs the very words that are uploaded, instruction by instruction, so what the
//! card will do is tested here. Encodings, registers and opcodes are those of Linux 6.12's
//! `include/uapi/sound/emu10k1.h`, `include/sound/emu10k1.h` and `sound/pci/emu10k1/emufx.c`;
//! what the instructions do to a number is from the as10k1 manual. What the delay memory does, and
//! when, is in none of them: that was measured on an SB0160, and `docs/p3.md` has it all.

use crate::dsp::{ReverbPlan, one_pole_coef};
use std::time::Duration;

pub const RATE: f32 = 48_000.0;
/// The most instructions an Audigy runs a sample.
pub const MAX_CODE: usize = 1024;

/// Opcodes (`iMAC0` and on).
pub mod op {
    /// `R = A + (X * Y >> 31)`, saturating.
    pub const MACS: u8 = 0x0;
    /// `R = A + (-X * Y >> 31)`, saturating.
    pub const MACS1: u8 = 0x1;
    /// `R = A + X * Y`, saturating.
    pub const MACINTS: u8 = 0x4;
    /// `R = A + X + Y`, saturating.
    pub const ACC3: u8 = 0x6;
    /// `R = (A & X) ^ Y`.
    pub const ANDXOR: u8 = 0x8;
    /// `R = A >= Y ? X : !X`.
    pub const TSTNEG: u8 = 0x9;
    /// `R = A >= Y ? X : Y`.
    pub const LIMITGE: u8 = 0xa;
    /// `R = A < Y ? X : Y`.
    pub const LIMITLT: u8 = 0xb;
    /// `R = A + (X * (Y - A) >> 31)`, saturating.
    pub const INTERP: u8 = 0xe;
    /// `R = CCR; if (A & X) skip Y instructions` (roughly: only the no-op form is used here).
    pub const SKIP: u8 = 0xf;
}

/// Register addresses, as an Audigy's program sees them.
pub mod reg {
    /// `A_FXBUS(x)`: what the PCM voices send, x 0 to 0x3f.
    pub const FXBUS: u16 = 0x000;
    /// `A_EXTOUT(x)`: the outputs.
    pub const EXTOUT: u16 = 0x060;
    /// `A_FXBUS2(x)`: the EFX capture channels.
    pub const FXBUS2: u16 = 0x080;
    pub const ITRAM_DATA: u16 = 0x200;
    pub const ETRAM_DATA: u16 = 0x2c0;
    pub const ITRAM_ADDR: u16 = 0x300;
    pub const ETRAM_ADDR: u16 = 0x3c0;
    /// `A_GPR(x)`, x 0 to 0x1ff.
    pub const GPR: u16 = 0x400;

    // Constants in ROM (`A_C_*`).
    pub const ZERO: u16 = 0xc0;
    pub const ONE_INT: u16 = 0xc1;
    pub const EIGHT_INT: u16 = 0xc5;
    pub const EIGHTH: u16 = 0xcb;
    pub const QUARTER: u16 = 0xcc;
    /// A half.
    pub const HALF: u16 = 0xcd;
    /// All but one: `0x7fffffff`.
    pub const UNITY: u16 = 0xcf;
    /// Minus one, for the integer multiply.
    pub const MINUS_INT: u16 = 0xd0;

    // `A_EXTOUT_*`.
    pub const OUT_FRONT: u16 = 0x00;
    pub const OUT_CENTER: u16 = 0x02;
    pub const OUT_LFE: u16 = 0x03;
    pub const OUT_HEADPHONE: u16 = 0x04;
    pub const OUT_REAR: u16 = 0x06;
    pub const OUT_AFRONT: u16 = 0x08;
    pub const OUT_ACENTER: u16 = 0x0a;
    pub const OUT_ALFE: u16 = 0x0b;
    pub const OUT_ASIDE: u16 = 0x0c;
    pub const OUT_AREAR: u16 = 0x0e;
    pub const OUT_ADC_CAP: u16 = 0x16;
}

/// What is in each ROM constant, for the emulator.
const ROM: [(u16, u32); 22] = [
    (0xc0, 0),
    (0xc1, 1),
    (0xc2, 2),
    (0xc3, 3),
    (0xc4, 4),
    (0xc5, 8),
    (0xc6, 0x10),
    (0xc7, 0x20),
    (0xc8, 0x100),
    (0xc9, 0x10000),
    (0xca, 0x800),
    (0xcb, 0x1000_0000),
    (0xcc, 0x2000_0000),
    (0xcd, 0x4000_0000),
    (0xce, 0x8000_0000),
    (0xcf, 0x7fff_ffff),
    (0xd0, 0xffff_ffff),
    (0xd1, 0xffff_fffe),
    (0xd2, 0xc000_0000),
    (0xd3, 0x4f1b_bcdc),
    (0xd4, 0x5a7e_f9db),
    (0xd5, 0x0010_0000),
];

/// An instruction as `A_OP` packs it.
pub fn encode(op: u8, r: u16, a: u16, x: u16, y: u16) -> [u32; 2] {
    let f = |v: u16| u32::from(v & 0x7ff);
    [
        (f(x) << 12) | f(y),
        (u32::from(op & 0xf) << 24) | (f(r) << 12) | f(a),
    ]
}

/// What the kernel fills the rest of the program with: a skip of nothing.
pub const NOP: [u32; 2] = [
    ((reg::UNITY as u32) << 12) | reg::ZERO as u32,
    ((op::SKIP as u32) << 24) | ((reg::ZERO as u32) << 12) | reg::ZERO as u32,
];

/// What a TRAM register is told to do, over its address in the word the kernel takes. The driver
/// hands bits 20 and up to the Audigy's `A_TANKMEMCTLREG` as they are, and there a read is 2 and a
/// write 6 (as in ld10k1's `ld10k1_driver.c`). An EMU10K1's are other numbers, 1 and 2, in the
/// address register itself (`TANKMEMADDRREG_READ` and `_WRITE`): given to an Audigy, its write
/// reads and its read does nothing.
pub const TRAM_READ: u32 = 0x20_0000;
pub const TRAM_WRITE: u32 = 0x60_0000;
/// The bits of an address.
const TRAM_ADDR: u32 = 0xf_ffff;
/// How far up a sample's address sits in an address register, as the DSP reads and writes it.
pub const ADDR_SHIFT: u32 = 11;
/// How far up the driver puts the addresses it is given: one bit too many, so it counts in
/// pairs of samples, and an odd address only the DSP itself can write.
const DRIVER_SHIFT: u32 = 12;
/// The first internal TRAM register used. The card gets to register `n` of the 256 (the external
/// ones are the last 64) at the program's instruction `4 * n`, once a sample. So with these all of
/// it is after the program's end: a read has its sample for the whole of the next run, aimed by
/// all that the last one wrote. With register 0, which the card gets to first, a sample would
/// change under the program.
const FIRST_ITRAM: u8 = 0x80;
/// What is written before the card gets to it: this many instructions ahead.
const AHEAD: usize = 4;

/// What an Audigy does with a TRAM register.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Off,
    Read,
    Write,
}

/// Reads the control number whole. (Its bits mean nothing one by one: a write's has a read's in
/// it.) 4 and 7 are the read and the write that are kept in step with each other, which the patch
/// has no use for.
pub fn access(word: u32) -> Access {
    match (word >> 20) & 0xf {
        2 | 4 => Access::Read,
        6 | 7 => Access::Write,
        _ => Access::Off,
    }
}

/// The first FX bus our four stereo streams are sent to, two by two: dry, reverb, echo, chorus.
/// The kernel's own program and streams use none of these (they stop at 0x15).
pub const FIRST_BUS: u8 = 0x20;
/// The first GPR used. The kernel's program has the ones under it, and its mixer controls
/// can go on writing them.
pub const FIRST_GPR: u16 = 0x100;
/// Full scale in the dry stream is two in the mix: the loudest song in the banks peaks at 1.14
/// in front of its limiter. (The driver sets its voices to half volume, so a stream reaches
/// the DSP a bit down; the program knows.)
pub const DRY_SCALE: f32 = 0.5;
/// Full scale in the sends is one: the loudest is 0.43.
pub const SEND_SCALE: f32 = 1.0;
/// One, inside.
const SCALE: f64 = 0.125;

/// Internal delay memory, samples (the driver's `itram_size`).
pub const ITRAM: usize = 8192;
/// External delay memory to ask the driver for, samples (it takes powers of two, two bytes
/// each, in one piece): with the first the longest echo is 2.1 s, with the second .8 s. The
/// lean banks' longest is 1.2 s.
pub const ETRAMS: [usize; 2] = [262_144, 131_072];

/// How much of a line that sways is in the internal memory, to its middle, samples: more than the
/// 29 it goes to either side.
const SWAYS: usize = 32;
/// How far the limiter looks ahead, and so how late everything comes out, samples.
pub const LOOK: usize = 192;
/// The limiter holds the mix to this, and bends what gets by it, which is only the odd edge,
/// up to the ceiling and no further.
pub const LIMIT: f64 = 0.88;
pub const CEILING: f64 = 0.94;
/// The peaks are held for one to two of these many samples (11 to 21 ms), so the gain stands
/// still under any tone over 47 Hz.
const HOLD: i32 = 512;

fn q31(x: f64) -> i32 {
    (x * 2_147_483_648.0)
        .round()
        .clamp(-2_147_483_648.0, 2_147_483_647.0) as i32
}

/// What a song changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// The long swaying space, or the tracker's room.
    pub space: bool,
    pub reverb_s: f32,
    pub echo_s: f32,
    pub echo_feedback: f32,
    pub echo_tone: f32,
    /// The whole mix's, tails and all, 0 to 1: a change takes some 60 ms. What other programs
    /// play goes past it.
    pub level: f32,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            space: false,
            reverb_s: 2.4,
            echo_s: 0.375,
            echo_feedback: 0.4,
            echo_tone: 3000.0,
            level: 1.0,
        }
    }
}

/// The GPRs a song's settings go in: one mixer control of this many values.
pub const LIVE: usize = 31;

/// A TRAM register pair: where it points and which way it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    /// 0 to 0xbf internal, 0xc0 to 0xff external, as the driver numbers them.
    pub index: u8,
    /// As the driver counts: in pairs of samples.
    pub addr: u32,
    pub flags: u32,
}

/// The program and all it starts with.
#[derive(Clone, Debug)]
pub struct Patch {
    pub code: Vec<[u32; 2]>,
    /// (GPR number, value).
    pub gprs: Vec<(u16, i32)>,
    pub lines: Vec<Line>,
    /// The GPR each live value goes in, in the order of [`Patch::live_values`].
    pub live: [u16; LIVE],
    /// Delay memory laid out, samples.
    pub itram_used: usize,
    pub etram_used: usize,
    layout: Layout,
    /// The tracker's room and the space.
    rooms: [Room; 2],
    /// The longest echo, samples.
    longest: usize,
}

struct Asm {
    code: Vec<[u32; 2]>,
    gprs: Vec<(u16, i32)>,
    lines: Vec<Line>,
    next: u16,
    ilines: u8,
    elines: u8,
    iat: usize,
    eat: usize,
}

impl Asm {
    fn op(&mut self, op: u8, r: u16, a: u16, x: u16, y: u16) {
        self.code.push(encode(op, r, a, x, y));
    }

    /// A GPR that starts at `v`: a state or a constant.
    fn gpr(&mut self, v: i32) -> u16 {
        let i = self.next;
        self.next += 1;
        self.gprs.push((i, v));
        reg::GPR + i
    }

    fn q(&mut self, x: f64) -> u16 {
        self.gpr(q31(x))
    }

    /// An assembler with nothing in it.
    fn new() -> Asm {
        Asm {
            code: Vec::new(),
            gprs: Vec::new(),
            lines: Vec::new(),
            next: FIRST_GPR,
            ilines: FIRST_ITRAM,
            elines: 0,
            iat: 2,
            eat: 2,
        }
    }

    /// What [`Asm::delay`] takes for `n` samples: one more, for a read between two, and one for
    /// the write; and even, for the driver.
    fn taken(n: usize) -> usize {
        (n + 2).next_multiple_of(2)
    }

    /// Room for `n` samples: the data register they are written with, and where. A read at that
    /// and `n` more is `n` samples late. (The sample a program finds was fetched at the end of the
    /// one before, which makes it one later than the memory did; hence the place before the
    /// write's.)
    fn delay(&mut self, ext: bool, n: usize) -> (u16, usize) {
        let at = if ext { &mut self.eat } else { &mut self.iat };
        let base = *at;
        *at += Asm::taken(n);
        (self.tram(ext, base, TRAM_WRITE).0, base - 1)
    }

    /// A register pair on the memory: (data, address). One that reads must be aimed by the
    /// program, which the driver cannot do to a sample.
    fn tram(&mut self, ext: bool, addr: usize, flags: u32) -> (u16, u16) {
        assert!(flags != TRAM_WRITE || addr.is_multiple_of(2));
        let (index, data, address) = if ext {
            let i = self.elines;
            self.elines += 1;
            (
                0xc0 + i,
                reg::ETRAM_DATA + u16::from(i),
                reg::ETRAM_ADDR + u16::from(i),
            )
        } else {
            let i = self.ilines;
            self.ilines += 1;
            (
                i,
                reg::ITRAM_DATA + u16::from(i),
                reg::ITRAM_ADDR + u16::from(i),
            )
        };
        self.lines.push(Line {
            index,
            addr: addr as u32 >> (DRIVER_SHIFT - ADDR_SHIFT),
            flags,
        });
        (data, address)
    }

    /// The mean of a pair of send streams, brought to the scale inside.
    fn mean(&mut self, r: u16, a: u16, b: u16) {
        self.op(op::MACS, r, reg::ZERO, a, reg::EIGHTH);
        self.op(op::MACS, r, r, b, reg::EIGHTH);
    }

    /// `r = a - b`.
    fn sub(&mut self, r: u16, a: u16, b: u16) {
        self.op(op::MACINTS, r, a, b, reg::MINUS_INT);
    }

    fn mov(&mut self, r: u16, a: u16) {
        self.op(op::ACC3, r, a, reg::ZERO, reg::ZERO);
    }

    fn add(&mut self, r: u16, a: u16, b: u16) {
        self.op(op::ACC3, r, a, b, reg::ZERO);
    }

    fn mul(&mut self, r: u16, x: u16, y: u16) {
        self.op(op::MACS, r, reg::ZERO, x, y);
    }

    /// A low-pass step: `y += a * (x - y)`.
    fn slide(&mut self, y: u16, a: u16, x: u16) {
        self.op(op::INTERP, y, y, a, x);
    }
}

/// What a modulated read needs.
struct Bits {
    /// One sample, as an address.
    one: u16,
    /// The fraction's bits, and what brings them up to a fraction of one.
    mask: u16,
    up: u16,
}

/// A read between samples: two TRAM registers beside each other and the fraction between them.
/// One that moves must be of the internal memory: the external is fetched sixteen samples at a
/// time, from where its register pointed up to 21 samples ago.
struct Tap {
    near: (u16, u16),
    far: (u16, u16),
    frac: u16,
}

impl Tap {
    fn new(a: &mut Asm, ext: bool, at: usize) -> Tap {
        Tap {
            near: a.tram(ext, at, TRAM_READ),
            far: a.tram(ext, at + 1, TRAM_READ),
            frac: a.gpr(0),
        }
    }

    /// What came in, by the fraction it was asked for with a sample ago.
    fn read(&self, a: &mut Asm, r: u16) {
        a.op(op::INTERP, r, self.near.0, self.frac, self.far.0);
    }

    /// Where to read next.
    fn aim(&self, a: &mut Asm, at: u16, bits: &Bits) {
        a.mov(self.near.1, at);
        a.add(self.far.1, at, bits.one);
        a.op(op::ANDXOR, self.frac, at, bits.mask, reg::ZERO);
        a.op(op::MACINTS, self.frac, reg::ZERO, self.frac, bits.up);
    }
}

/// The size of the circle: a hair under one, so its rounding never meets the end of the scale.
const RADIUS: f64 = 1.0 - 1e-4;

/// A slow sine and cosine going round: two instructions, and it never drifts off.
struct Turn {
    s: u16,
    c: u16,
    e: u16,
}

impl Turn {
    fn new(a: &mut Asm, hz: f64) -> Turn {
        let e = std::f64::consts::TAU * hz / f64::from(RATE);
        Turn {
            s: a.gpr(0),
            c: a.q(RADIUS),
            e: a.q(e),
        }
    }

    fn step(&self, a: &mut Asm) {
        a.op(op::MACS, self.s, self.s, self.c, self.e);
        a.op(op::MACS1, self.c, self.c, self.s, self.e);
    }
}

#[derive(Clone, Copy, Debug)]
struct Room {
    pre: usize,
    diff: [(usize, f32); 2],
    lines: [usize; 8],
    damp: f32,
    tone: f32,
    sway: f32,
    out: f32,
}

/// The tracker's room or the space, by the plain reverbs' own numbers.
fn room(space: bool) -> Room {
    let p = if space {
        ReverbPlan::space(RATE, 6.0)
    } else {
        ReverbPlan::room(RATE, 2.4, 1.25)
    };
    Room {
        pre: p.pre,
        diff: p.diff,
        lines: p.lines,
        damp: p.damp,
        tone: p.tone,
        sway: p.mod_depth,
        out: p.out,
    }
}

impl Patch {
    /// The program. `etram` is the external delay memory there is, samples. `late` is for the
    /// cards whose digital outputs play their left side a sample late (the driver's `spdif_bug`):
    /// the digital front's right side is held back as long, as the driver's own program does.
    pub fn new(etram: usize, late: bool) -> Patch {
        let mut a = Asm::new();
        let one = 1i32 << ADDR_SHIFT;
        let live: [u16; LIVE] = std::array::from_fn(|_| a.gpr(0) - reg::GPR);
        let l = |i: usize| reg::GPR + live[i];
        let bits = Bits {
            one: a.gpr(one),
            mask: a.gpr(one - 1),
            up: a.gpr(1 << (31 - ADDR_SHIFT)),
        };
        let bus = |i: u16| reg::FXBUS + u16::from(FIRST_BUS) + i;
        let (t0, t1, t2) = (a.gpr(0), a.gpr(0), a.gpr(0));
        // The delay memory drops the last twelve bits of a quiet sample, which is always
        // downwards: half of that is given it first, or a tail would end in a little less than
        // nothing and stay there.
        let round = a.gpr(1 << 11);
        let rooms = [room(false), room(true)];
        let [small, big] = rooms;
        // What is slid along to where a setting asks, in 4 or in 20 ms, so that no step is heard.
        let quick = a.q(1.0 - (-1.0 / (0.004 * f64::from(RATE))).exp());
        let ramp = a.q(1.0 - (-1.0 / (0.02 * f64::from(RATE))).exp());

        // --- The echo: left, then right, each repeat darker and thinner. ---------------------
        // The echo has whatever the reverb leaves.
        // (An odd line of the reverb is so much shorter there as it is long in the internal.)
        let line = |k: usize| big.lines[k].max(small.lines[k]) - [0, SWAYS][k % 2];
        let reverb: usize = (0..8).map(|k| Asm::taken(line(k))).sum();
        let longest = (etram - reverb) / 2 - 6;
        let (wl, wl_at) = a.delay(true, longest);
        let (wr, wr_at) = a.delay(true, longest);
        let (tap_l, tap_r) = (Tap::new(&mut a, true, wl_at), Tap::new(&mut a, true, wr_at));
        let (from_l, from_r) = (a.gpr(wl_at as i32 * one), a.gpr(wr_at as i32 * one));
        // Shut while the echo is made longer or shorter ([`Live`]).
        let open = a.gpr(0);
        let bottom = a.q(f64::from(one_pole_coef(160.0, RATE)));
        let (yl, yr) = (a.gpr(0), a.gpr(0));
        let state: [u16; 4] = std::array::from_fn(|_| a.gpr(0));
        let (feedback, tone) = (a.gpr(0), a.gpr(0));
        a.slide(feedback, ramp, l(FEEDBACK));
        a.slide(tone, ramp, l(TONE));
        a.slide(open, quick, l(ECHO_GATE));
        for (tap, y) in [(&tap_l, yl), (&tap_r, yr)] {
            tap.read(&mut a, y);
            a.mul(y, y, open);
        }
        a.mean(t0, bus(4), bus(5));
        for (k, (from, into, w)) in [(yr, t0, wl), (yl, reg::ZERO, wr)].into_iter().enumerate() {
            let (lp, hp) = (state[2 * k], state[2 * k + 1]);
            a.slide(lp, tone, from);
            a.slide(hp, bottom, lp);
            a.sub(t1, lp, hp);
            a.op(op::MACS, w, into, t1, feedback);
        }
        for (tap, from) in [(&tap_l, from_l), (&tap_r, from_r)] {
            a.add(t1, from, l(TIME));
            tap.aim(&mut a, t1, &bits);
        }

        // --- The chorus: one line, three taps a side, a third of a turn apart. -----------------
        let base = 0.013 * f64::from(RATE);
        let (w, w_at) = a.delay(false, (base + 0.0048 * f64::from(RATE)) as usize + 2);
        a.mean(w, bus(6), bus(7));
        let (slow, fast) = (Turn::new(&mut a, 0.42), Turn::new(&mut a, 5.7));
        slow.step(&mut a);
        fast.step(&mut a);
        let half_root3 = a.q(0.75f64.sqrt());
        let addr = |samples: f64| samples * f64::from(one) / 2_147_483_648.0;
        let depth = a.q(addr(0.0045 * f64::from(RATE) / RADIUS));
        let shimmer = a.q(addr(0.0003 * f64::from(RATE) / RADIUS));
        let middle = a.gpr(((w_at as f64 + base) * f64::from(one)) as i32);
        let level = a.q(0.4);
        let (cl, cr, quiver) = (a.gpr(0), a.gpr(0), a.gpr(0));
        let third: [u16; 2] = [a.gpr(0), a.gpr(0)];
        a.op(op::MACS1, t0, reg::ZERO, slow.s, reg::HALF);
        a.op(op::MACS, third[0], t0, slow.c, half_root3);
        a.op(op::MACS1, third[1], t0, slow.c, half_root3);
        a.mul(quiver, fast.s, shimmer);
        a.mov(cl, reg::ZERO);
        a.mov(cr, reg::ZERO);
        for p in [slow.s, third[0], third[1]] {
            a.op(op::MACS, t0, quiver, p, depth);
            a.add(t1, middle, t0);
            a.sub(t2, middle, t0);
            for (to, sum) in [(t1, cl), (t2, cr)] {
                let tap = Tap::new(&mut a, false, w_at + base as usize);
                tap.read(&mut a, t0);
                a.op(op::MACS, sum, sum, t0, level);
                tap.aim(&mut a, to, &bits);
            }
        }

        // --- The reverb: a pre-delay, two diffusers, eight damped lines through a Householder
        // --- matrix, and for the space the odd lines swaying. ----------------------------------
        let (w, w_at) = a.delay(false, big.pre.max(small.pre));
        let pre = a.tram(false, w_at, TRAM_READ);
        a.mean(t0, bus(2), bus(3));
        // The echoes go into the space too, so a ping fades into the distance.
        a.op(op::MACS, t0, t0, yl, l(ECHO_SEND));
        a.op(op::MACS, w, t0, yr, l(ECHO_SEND));
        let mut layout = Layout {
            pre: w_at,
            ..Layout::default()
        };
        a.mov(pre.1, l(PRE));
        let x = t0;
        // Shut while the reverb is made another ([`Live`]).
        let open = a.gpr(0);
        a.slide(open, quick, l(GATE));
        a.mul(x, pre.0, open);
        for k in 0..2 {
            let (w, w_at) = a.delay(false, big.diff[k].0.max(small.diff[k].0));
            layout.diff[k] = w_at;
            let z = a.tram(false, w_at, TRAM_READ);
            let g = a.q(f64::from(big.diff[k].1));
            debug_assert_eq!(big.diff[k].1, small.diff[k].1);
            a.op(op::MACS, t1, x, z.0, g);
            a.op(op::MACS1, x, z.0, t1, g);
            a.add(w, t1, round);
            a.mov(z.1, l(DIFF + k));
        }
        let sway = Turn::new(&mut a, 0.13);
        sway.step(&mut a);
        let mut o = [0u16; 8];
        let mut writes = [0u16; 8];
        for k in 0..8 {
            let (w, w_at) = a.delay(true, line(k));
            writes[k] = w;
            layout.lines[k] = w_at;
            let (d, out, gain) = (a.gpr(0), a.gpr(0), a.gpr(0));
            o[k] = out;
            let r = a.tram(true, w_at, TRAM_READ);
            a.mov(r.1, l(LINES + k));
            if k % 2 == 1 {
                // The end of the line that sways is in the internal memory.
                let (w, w_at) = a.delay(false, 2 * SWAYS);
                a.mov(w, r.0);
                let tap = Tap::new(&mut a, false, w_at);
                tap.read(&mut a, t1);
                a.slide(d, l(DAMP), t1);
                let from = a.gpr(w_at as i32 * one);
                a.add(t1, from, l(MIDDLE));
                // Sine, cosine, and each upside down.
                let (op, p) = [
                    (op::MACS1, sway.s),
                    (op::MACS1, sway.c),
                    (op::MACS, sway.s),
                    (op::MACS, sway.c),
                ][k / 2];
                a.op(op, t1, t1, p, l(SWAY));
                tap.aim(&mut a, t1, &bits);
            } else {
                a.slide(d, l(DAMP), r.0);
            }
            a.slide(gain, quick, l(GAINS + k));
            a.mul(out, d, gain);
        }
        a.op(op::ACC3, t1, o[0], o[1], o[2]);
        a.op(op::ACC3, t1, t1, o[3], o[4]);
        a.op(op::ACC3, t1, t1, o[5], o[6]);
        a.add(t1, t1, o[7]);
        let quarter = reg::QUARTER;
        a.mul(t1, t1, quarter);
        let feed = a.q(0.35);
        a.mul(x, x, feed);
        // Even lines get x less the mean, odd ones less x too.
        a.sub(t2, x, t1);
        a.add(t1, x, t1);
        a.sub(t1, reg::ZERO, t1);
        for k in 0..8 {
            let back = if k % 2 == 0 { t2 } else { t1 };
            a.op(op::ACC3, writes[k], o[k], back, round);
        }
        let still = a.q(1.0 - std::f64::consts::TAU * 5.0 / f64::from(RATE));
        let mut wet = [0u16; 2];
        for (side, [p0, p1, m0, m1, h0, h1]) in [[0, 4, 2, 6, 1, 5], [1, 5, 3, 7, 2, 6]]
            .into_iter()
            .enumerate()
        {
            a.add(t0, o[p0], o[p1]);
            a.add(t1, o[m0], o[m1]);
            a.sub(t0, t0, t1);
            a.op(op::MACS, t0, t0, o[h0], reg::HALF);
            a.op(op::MACS1, t0, t0, o[h1], reg::HALF);
            let (x1, y1, tone) = (a.gpr(0), a.gpr(0), a.gpr(0));
            a.sub(t1, t0, x1);
            a.op(op::MACS, y1, t1, y1, still);
            a.mov(x1, t0);
            a.slide(tone, l(TOP), y1);
            wet[side] = tone;
        }

        // --- The master: all of it together, its DC taken out, held under the ceiling. ---------
        let (ml, mr) = (a.gpr(0), a.gpr(0));
        // The volume comes up from nothing when the program starts and goes down before it ends.
        // It is over the tails as over the notes, and in front of the limiter, as the engine's.
        let level = a.gpr(0);
        a.slide(level, ramp, l(LEVEL));
        for (side, (m, [ch, ec])) in [(ml, [cl, yl]), (mr, [cr, yr])].into_iter().enumerate() {
            a.add(t0, ch, ec);
            a.op(op::MACS, t0, t0, bus(side as u16), reg::HALF);
            a.op(op::MACS, t0, t0, wet[side], l(WET));
            let (x1, y1) = (a.gpr(0), a.gpr(0));
            a.sub(t1, t0, x1);
            a.op(op::MACS, y1, t1, y1, still);
            a.mov(x1, t0);
            a.mul(m, y1, level);
            // Whatever else is playing: the driver's ordinary PCM streams, on buses 0 and 1, a
            // quarter of theirs being our eighth. Its volume is not ours to turn.
            a.op(op::MACS, m, m, reg::FXBUS + side as u16, quarter);
        }
        // The loudest it has lately been, times the gain, less the limit: while there is any
        // left the gain comes down, and it has 4 ms to before the sound that asked for it comes
        // out of the delay.
        let (count, now, before) = (a.gpr(0), a.gpr(0), a.gpr(0));
        let hold = a.gpr(HOLD);
        let gain = a.q(1.0);
        let limit = a.gpr(-q31(LIMIT * SCALE));
        let attack = a.q(0.5);
        let release = a.q(1.0 - (-1.0 / (0.12 * f64::from(RATE))).exp());
        let ones = reg::MINUS_INT;
        a.op(op::TSTNEG, t0, ml, ml, reg::ZERO);
        a.op(op::TSTNEG, t1, mr, mr, reg::ZERO);
        a.op(op::LIMITGE, t0, t0, t0, t1);
        // When the count is up: `before = now`, `now` and the count from nothing.
        a.add(count, count, reg::ONE_INT);
        a.op(op::TSTNEG, t1, count, ones, hold);
        a.op(op::ANDXOR, t2, now, ones, before);
        a.op(op::ANDXOR, before, t2, t1, before);
        a.op(op::ANDXOR, t1, t1, ones, ones);
        a.op(op::ANDXOR, now, now, t1, reg::ZERO);
        a.op(op::ANDXOR, count, count, t1, reg::ZERO);
        a.op(op::LIMITGE, now, now, now, t0);
        a.op(op::LIMITGE, t0, now, now, before);
        a.mul(t0, t0, gain);
        a.add(t0, t0, limit);
        a.op(op::LIMITGE, t0, t0, t0, reg::ZERO);
        a.slide(gain, release, reg::UNITY);
        a.op(op::MACS1, gain, gain, t0, attack);
        let knee = a.gpr(-q31(LIMIT));
        let bend = a.q((1.0 - CEILING) / ((1.0 - LIMIT) * (1.0 - LIMIT)) / 8.0);
        for (side, m) in [ml, mr].into_iter().enumerate() {
            let (w, w_at) = a.delay(false, LOOK);
            let r = a.tram(false, w_at + LOOK, TRAM_READ);
            let end = a.gpr((w_at + LOOK) as i32 * one);
            a.mov(r.1, end);
            a.add(w, m, round);
            a.mul(t0, r.0, gain);
            // Up to the converters' full scale, and over it no further.
            a.op(op::MACINTS, t0, reg::ZERO, t0, reg::EIGHT_INT);
            // Over the limit, less a parabola that lands full scale on the ceiling.
            a.op(op::TSTNEG, t1, t0, t0, reg::ZERO);
            a.add(t1, t1, knee);
            a.op(op::LIMITGE, t1, t1, t1, reg::ZERO);
            a.mul(t1, t1, t1);
            a.mul(t1, t1, bend);
            a.op(op::MACINTS, t1, reg::ZERO, t1, reg::EIGHT_INT);
            a.op(op::TSTNEG, t1, t0, t1, reg::ZERO);
            a.sub(t0, t0, t1);
            for out in [
                reg::OUT_AFRONT,
                reg::OUT_HEADPHONE,
                reg::OUT_FRONT,
                reg::OUT_ADC_CAP,
            ] {
                let to = reg::EXTOUT + out + side as u16;
                if late && to == reg::EXTOUT + reg::OUT_FRONT + 1 {
                    let held = a.gpr(0);
                    a.mov(to, held);
                    a.mov(held, t0);
                } else {
                    a.mov(to, t0);
                }
            }
        }
        // The outputs nothing goes to must be told so: they hold what they were last given.
        for out in [
            reg::OUT_CENTER,
            reg::OUT_LFE,
            reg::OUT_REAR,
            reg::OUT_REAR + 1,
            reg::OUT_ACENTER,
            reg::OUT_ALFE,
            reg::OUT_ASIDE,
            reg::OUT_ASIDE + 1,
            reg::OUT_AREAR,
            reg::OUT_AREAR + 1,
        ] {
            a.mov(reg::EXTOUT + out, reg::ZERO);
        }
        for z in 0..16 {
            a.mov(reg::FXBUS2 + z, reg::ZERO);
        }

        assert!(a.code.len() <= MAX_CODE && a.next <= 0x200);
        assert!(a.ilines <= 0xc0 && a.elines <= 0x40);
        assert!(a.code.len() + AHEAD <= 4 * usize::from(FIRST_ITRAM));
        assert!(a.iat <= ITRAM && a.eat <= etram, "{} {}", a.iat, a.eat);
        let mut p = Patch {
            code: a.code,
            gprs: a.gprs,
            lines: a.lines,
            live,
            itram_used: a.iat,
            etram_used: a.eat,
            layout,
            rooms,
            longest,
        };
        p.begin(&Settings::default());
        p
    }

    /// Has the program start with these settings.
    pub fn begin(&mut self, s: &Settings) {
        for (g, v) in self.live.into_iter().zip(self.live_values(s)) {
            self.gprs[usize::from(g - FIRST_GPR)].1 = v;
        }
    }

    /// What the live GPRs hold for a song.
    pub fn live_values(&self, s: &Settings) -> [i32; LIVE] {
        self.gated(s, true, true, usize::MAX)
    }

    /// The same with the echo and the reverb's way in open or shut, and only those of its lines
    /// let out that are full of what came in during the last `filled` samples.
    fn gated(&self, s: &Settings, echo: bool, open: bool, filled: usize) -> [i32; LIVE] {
        let at = self.layout;
        let r = &self.rooms[usize::from(s.space)];
        let addr = |x: f64| (x * f64::from(1i32 << ADDR_SHIFT)).round() as i32;
        let t60 = if s.space {
            f64::from(s.reverb_s.clamp(0.2, 30.0))
        } else {
            2.4
        };
        let mut v = [0; LIVE];
        let sway = f64::from(r.sway) * 0.5;
        for k in 0..8 {
            let n = r.lines[k] as f64;
            // (A line that sways reads a little past its length, but not this far.)
            if filled > r.lines[k] + 256 {
                v[GAINS + k] = q31(0.001f64.powf(n / (t60 * f64::from(RATE))));
            }
            // An odd line sways about its middle place, and never past its end.
            let back = match (k % 2, sway > 0.0) {
                (0, _) => n,
                (_, true) => n - 1.0 - sway,
                (_, false) => n,
            };
            let mut outside = back;
            if k % 2 == 1 {
                outside = back.floor() - SWAYS as f64;
                // The same for all four.
                v[MIDDLE] = addr(back - outside);
            }
            v[LINES + k] = addr(at.lines[k] as f64 + outside);
        }
        v[SWAY] = addr(sway / RADIUS);
        v[DAMP] = q31(f64::from(r.damp));
        v[TOP] = q31(f64::from(r.tone));
        v[WET] = q31(f64::from(r.out));
        v[PRE] = addr((at.pre + r.pre) as f64);
        for k in 0..2 {
            v[DIFF + k] = addr((at.diff[k] + r.diff[k].0) as f64);
        }
        let longest = self.longest as f64 - 2.0;
        v[TIME] = addr(f64::from(s.echo_s * RATE).clamp(16.0, longest));
        v[FEEDBACK] = q31(f64::from(s.echo_feedback.clamp(0.0, 0.9)));
        v[TONE] = q31(f64::from(one_pole_coef(s.echo_tone, RATE)));
        v[LEVEL] = q31(f64::from(s.level.clamp(0.0, 1.0)));
        v[ECHO_SEND] = if s.space { q31(0.2) } else { 0 };
        v[ECHO_GATE] = if echo { i32::MAX } else { 0 };
        v[GATE] = if open { i32::MAX } else { 0 };
        v
    }
}

/// How long the reverb is shut before it is made another: seven of its gates' time constants,
/// which leaves 65 dB less, and less than the card's buffer holds: a song's first notes, still in
/// there, find its own reverb.
const CLOSE: Duration = Duration::from_millis(30);

/// Changes a running program's settings so that nothing is heard of the change itself.
///
/// The driver writes a control's GPRs one after the other while the program runs. For numbers that
/// each stand alone that is all right, and the program slides to them. But a reverb's lengths and
/// gains belong together, half of the room's with half of the space's is neither, and a read that
/// is moved jumps in the middle of a wave. So to make the room the space, or back: its way in and
/// all its lines are shut; then the numbers are changed and the way in opened; then each line is
/// let out when it has nothing in it from before.
///
/// An echo of another length is a jump too, and it cannot glide there: it is read from the
/// external memory ([`Tap`]). So it is shut, moved, and opened again.
pub struct Live {
    /// What was asked for last, but with the reverb and the length of echo that are in the DSP.
    now: Settings,
    phase: Phase,
    echo: Phase,
    written: [i32; LIVE],
}

/// How long the external memory may go on reading where it did: more than two of its blocks.
const SETTLE: Duration = Duration::from_millis(1);

/// Counted from the first call after the change was written, so that it surely is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Open,
    Closing(Option<Duration>),
    Filling(Option<Duration>),
}

impl Live {
    /// For a program that [began](Patch::begin) with `s`.
    pub fn new(p: &Patch, s: &Settings) -> Live {
        Live {
            now: *s,
            phase: Phase::Open,
            echo: Phase::Open,
            written: p.live_values(s),
        }
    }

    /// What to write now, if anything: to be asked every period, by a clock that does not stop.
    pub fn next(&mut self, p: &Patch, want: &Settings, clock: Duration) -> Option<[i32; LIVE]> {
        let idle = self.phase == Phase::Open && self.echo == Phase::Open;
        if idle && *want == self.now {
            return None;
        }
        self.phase = self.phase.next(want.space != self.now.space, clock);
        self.echo = self.echo.next(want.echo_s != self.now.echo_s, clock);
        let mut to = *want;
        // The old one, to the end of it.
        if let Phase::Closing(_) = self.phase {
            (to.space, to.reverb_s) = (self.now.space, self.now.reverb_s);
        }
        if let Phase::Closing(_) = self.echo {
            to.echo_s = self.now.echo_s;
        }
        self.now = to;
        let filled = match self.phase {
            Phase::Open => usize::MAX,
            Phase::Closing(_) | Phase::Filling(None) => 0,
            Phase::Filling(Some(since)) => {
                (clock.saturating_sub(since).as_secs_f64() * f64::from(RATE)) as usize
            }
        };
        if let Phase::Filling(Some(since)) = self.echo
            && clock.saturating_sub(since) >= SETTLE
        {
            self.echo = Phase::Open;
        }
        let shut = matches!(self.phase, Phase::Closing(_));
        let v = p.gated(&to, self.echo == Phase::Open, !shut, filled);
        if matches!(self.phase, Phase::Filling(_))
            && v[..GAINS + 8] == p.live_values(&to)[..GAINS + 8]
        {
            self.phase = Phase::Open;
        }
        (std::mem::replace(&mut self.written, v) != v).then_some(v)
    }
}

impl Phase {
    /// Where a change is a period later: whether there is one to make still.
    fn next(self, change: bool, clock: Duration) -> Phase {
        match (change, self) {
            (true, Phase::Closing(Some(since))) if clock.saturating_sub(since) >= CLOSE => {
                Phase::Filling(None)
            }
            (true, Phase::Closing(since)) => Phase::Closing(since.or(Some(clock))),
            (true, _) => Phase::Closing(None),
            // It is wanted after all, and is all still there. (Not when it had only begun to
            // fill: a line then opens a little early on what is its own song's.)
            (false, Phase::Open | Phase::Closing(_)) => Phase::Open,
            (false, Phase::Filling(since)) => Phase::Filling(since.or(Some(clock))),
        }
    }
}

/// The patch's name in the driver.
pub const NAME: &str = "RT93 effects";

/// Everything `CODE_POKE` sets and `CODE_PEEK` reads.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub name: String,
    pub gprs: Vec<(u16, u32)>,
    /// Data and address of the 256 TRAM registers, as the driver has them.
    pub tram: Vec<[u32; 2]>,
    pub code: Vec<[u32; 2]>,
}

fn image(name: &str, gprs: &[(u16, i32)], lines: &[Line], code: &[[u32; 2]]) -> Image {
    let mut tram = vec![[0; 2]; 256];
    for l in lines {
        tram[usize::from(l.index)] = [0, l.flags | l.addr];
    }
    let mut code = code.to_vec();
    code.resize(MAX_CODE, NOP);
    Image {
        name: name.into(),
        gprs: gprs.iter().map(|&(g, v)| (g, v as u32)).collect(),
        tram,
        code,
    }
}

impl Patch {
    pub fn image(&self) -> Image {
        image(NAME, &self.gprs, &self.lines, &self.code)
    }
}

impl Image {
    pub fn gpr(&self, n: u16) -> u32 {
        let of = |g: &&(u16, u32)| g.0 == n;
        self.gprs.iter().find(of).map_or(0, |g| g.1)
    }
}

/// Where [`probe`] writes, as the driver is told, samples.
const PROBE_AT: usize = 1500;
/// The sample it puts into the delay memories, and how many later it wants it from each.
const PULSE: i32 = 0x2000_0000;
const PROBE_BACK: [usize; 2] = [1000, 5000];
/// The external memory it wants, samples: the least there can be.
pub const PROBE_ETRAM: usize = 8192;
/// It writes silence until every sample of both memories is, then the pulse, then silence until
/// that has gone too.
const PROBE_FROM: i32 = -(ITRAM as i32 + 256);
const PROBE_TO: i32 = ITRAM as i32 + 64;
/// How long that takes: 344 ms.
pub const PROBE_TIME: Duration =
    Duration::from_millis(((PROBE_TO - PROBE_FROM) as u64 * 1000).div_ceil(RATE as u64));
/// Its clock, and for each memory the sample that came out of its two reads and when.
const PROBE_CLOCK: u16 = FIRST_GPR;
const PROBE_SEEN: u16 = FIRST_GPR + 1;

/// A silent program that shows that the card's delay memory is what the patch takes it for:
/// `CODE_PEEK` then reads what it found, and [`probed`] says.
///
/// It sends a pulse through the internal and the external memory, written where the driver was
/// told and read where the program says, and notes when, and as what, it comes out of two reads
/// beside each other in each. So a card on which either counts addresses in another way, or that
/// gets to its registers at another time, is found out.
///
/// It leaves the internal memory silent, which nothing else can clear, and what the card holds
/// of each external register too: the last few samples that one was given, which it may write out
/// only after another program and other memory are there, as a click in the reverb.
pub fn probe() -> Image {
    let mut a = Asm::new();
    let clock = a.gpr(PROBE_FROM);
    let seen: [[u16; 2]; 4] = std::array::from_fn(|_| [a.gpr(0), a.gpr(0)]);
    let unseen: [u16; 4] = std::array::from_fn(|_| a.gpr(-1));
    let (pulse, half) = (a.gpr(PULSE), a.gpr(PULSE / 2));
    let (w, since, hit) = (a.gpr(0), a.gpr(0), a.gpr(0));
    let ones = reg::MINUS_INT;
    // `since`: whether the pulse has been. `w`: the pulse, at nought.
    a.op(op::TSTNEG, w, clock, ones, reg::ONE_INT);
    a.op(op::TSTNEG, since, clock, ones, reg::ZERO);
    a.op(op::ANDXOR, w, w, ones, since);
    a.op(op::ANDXOR, w, w, pulse, reg::ZERO);
    for (m, back) in PROBE_BACK.into_iter().enumerate() {
        let ext = m == 1;
        (a.iat, a.eat) = (PROBE_AT, PROBE_AT);
        let (into, at) = a.delay(ext, back + 1);
        a.mov(into, w);
        if ext {
            // The rest of the registers write silence, out of the pulse's way.
            for at in (a.eat..).step_by(26).take(61) {
                a.tram(ext, at, TRAM_WRITE);
            }
        }
        for k in 0..2 {
            let (read, address) = a.tram(ext, at + back + k, TRAM_READ);
            let to = a.gpr(((at + back + k) << ADDR_SHIFT) as i32);
            a.mov(address, to);
            let ([what, when], unseen) = (seen[2 * m + k], unseen[2 * m + k]);
            // The first loud one from the pulse on.
            a.op(op::TSTNEG, hit, read, ones, half);
            a.op(op::ANDXOR, hit, hit, since, reg::ZERO);
            a.op(op::ANDXOR, hit, hit, unseen, reg::ZERO);
            a.op(op::ANDXOR, what, read, hit, what);
            a.op(op::ANDXOR, when, clock, hit, when);
            a.op(op::ANDXOR, unseen, hit, ones, unseen);
        }
    }
    a.add(clock, clock, reg::ONE_INT);
    for out in 0..0x20 {
        a.mov(reg::EXTOUT + out, reg::ZERO);
    }
    image(NAME, &a.gprs, &a.lines, &a.code)
}

/// What a [`probe`] that `CODE_PEEK` read found: nothing while it still runs, or whether all is
/// well, or what is wrong with the memory.
pub fn probed(p: &Image) -> Option<Result<(), String>> {
    if (p.gpr(PROBE_CLOCK) as i32) < PROBE_TO {
        return None;
    }
    for (m, name) in ["internal", "external"].into_iter().enumerate() {
        let read = |k: usize| {
            let at = PROBE_SEEN + 2 * (2 * m + k) as u16;
            (p.gpr(at) as i32, p.gpr(at + 1) as i32)
        };
        let ([x, y], back) = ([read(0), read(1)], PROBE_BACK[m] as i32);
        // To the sample and to the bit: the patch counts on both.
        if [x, y] != [(PULSE, back), (PULSE, back + 1)] {
            return Some(Err(format!(
                "the DSP's {name} delay memory does not give back what is put in it: {PULSE:#x} \
                 written, and {back} samples later {:#x} at {} and {:#x} at {}",
                x.0, x.1, y.0, y.1
            )));
        }
    }
    Some(Ok(()))
}

// Where each live value is.
const LINES: usize = 0;
const GAINS: usize = 8;
const SWAY: usize = 16;
const DAMP: usize = 17;
const TOP: usize = 18;
const WET: usize = 19;
const PRE: usize = 20;
const DIFF: usize = 21;
const TIME: usize = 23;
const FEEDBACK: usize = 24;
const TONE: usize = 25;
const ECHO_SEND: usize = 26;
const LEVEL: usize = 27;
/// Where in the internal memory the odd lines sway about.
const MIDDLE: usize = 28;
/// What the echo gives.
const ECHO_GATE: usize = 29;
/// The reverb's way in. The last, so that it opens on a reverb that is all there.
const GATE: usize = 30;

/// Where the reverb's lines were laid.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Layout {
    pre: usize,
    diff: [usize; 2],
    lines: [usize; 8],
}

/// An FX8010 that runs a [`Patch`]'s words, one sample a call. Its arithmetic, its delay memory's
/// format and the instruction at which each TRAM register has its turn are an SB0160's, to the bit.
pub struct Machine {
    code: Vec<[u32; 2]>,
    regs: Vec<i32>,
    itram: Vec<u16>,
    etram: Vec<u16>,
    lines: Vec<Line>,
    /// What happens to which of the lines, in front of which instruction, in that order.
    turns: Vec<(usize, Moment, usize)>,
    /// Where each line has been told to point, and what it fetched.
    aimed: Vec<u32>,
    fetched: Vec<i32>,
    /// How far a TRAM address sits up in its register: [`ADDR_SHIFT`], on a card we know.
    shift: u32,
    dbac: u32,
    /// Whether any instruction had to saturate since this was last cleared.
    pub saturated: bool,
    /// Whether the delay memory keeps 16 bits a sample (as the card does) or every one of 32.
    pub squeeze: bool,
    wide_i: Vec<i32>,
    wide_e: Vec<i32>,
    /// Whether the internal and the external memory forget what they are given, as broken ones.
    pub dead: [bool; 2],
}

/// What the card does with TRAM register `n`, around the program's instruction `4 * n`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Moment {
    /// In front of `4 * n - 3`, looks at its address.
    Aim,
    /// In front of `4 * n - 2`, takes the sample to write, or fetches one.
    Move,
    /// In front of `4 * n + 2`, puts what it fetched in the data register.
    Show,
}

/// A sample as delay memory holds it: a sign, three bits of exponent and twelve of mantissa,
/// the card's `LOG` with a largest exponent of 7. Under a 128th of full scale it is linear.
fn squeeze(x: i32) -> u16 {
    let m = if x < 0 { !x } else { x } as u32;
    let e = (m >> 23).checked_ilog2().unwrap_or(0);
    // The leading one of a number with an exponent is understood.
    let v = if e == 0 {
        m >> 12
    } else {
        (e << 12) | ((m >> (11 + e)) & 0xfff)
    } as u16;
    if x < 0 { !v } else { v }
}

fn unsqueeze(v: u16) -> i32 {
    let neg = v & 0x8000 != 0;
    let v = u32::from(if neg { !v } else { v });
    let (e, mant) = (v >> 12, v & 0xfff);
    let m = if e == 0 {
        mant << 12
    } else {
        (0x1000 | mant) << (11 + e)
    } as i32;
    // The register it comes back in has 20 bits: under zero it is rounded down once more.
    if neg { !m & !0xfff } else { m }
}

impl Machine {
    pub fn new(p: &Patch) -> Machine {
        Machine::load(&p.image(), ADDR_SHIFT, ETRAMS[0])
    }

    /// The registers and the program as `CODE_POKE` leaves them, on a card whose DSP sees
    /// addresses `shift` up, with `etram` samples of external memory.
    pub fn load(p: &Image, shift: u32, etram: usize) -> Machine {
        let mut regs = vec![0i32; 0x800];
        for (r, v) in ROM {
            regs[r as usize] = v as i32;
        }
        for &(g, v) in &p.gprs {
            regs[usize::from(reg::GPR + g)] = v as i32;
        }
        let mut lines = Vec::new();
        for (i, [data, addr]) in p.tram.iter().enumerate() {
            regs[usize::from(reg::ITRAM_DATA) + i] = *data as i32;
            regs[usize::from(reg::ITRAM_ADDR) + i] = ((addr & TRAM_ADDR) << DRIVER_SHIFT) as i32;
            if access(*addr) != Access::Off {
                lines.push(Line {
                    index: i as u8,
                    addr: addr & TRAM_ADDR,
                    flags: addr & !TRAM_ADDR,
                });
            }
        }
        let mut turns = Vec::new();
        for (k, l) in lines.iter().enumerate() {
            let at = 4 * usize::from(l.index);
            turns.push((at.saturating_sub(3), Moment::Aim, k));
            turns.push((at.saturating_sub(2), Moment::Move, k));
            if access(l.flags) == Access::Read {
                turns.push((at + 2, Moment::Show, k));
            }
        }
        turns.sort_unstable();
        let at = |l: &Line| regs[usize::from(reg::ITRAM_ADDR) + usize::from(l.index)] as u32;
        let used = p.code.iter().rposition(|w| *w != NOP).map_or(0, |i| i + 1);
        Machine {
            code: p.code[..used].to_vec(),
            turns,
            aimed: lines.iter().map(at).collect(),
            fetched: vec![0; lines.len()],
            regs,
            itram: vec![0; ITRAM],
            etram: vec![0; etram.max(1)],
            lines,
            shift,
            dbac: 0,
            saturated: false,
            squeeze: true,
            wide_i: vec![0; ITRAM],
            wide_e: vec![0; etram.max(1)],
            dead: [false; 2],
        }
    }

    /// What `CODE_PEEK` reads of a TRAM register's address.
    pub fn address(&self, line: usize) -> u32 {
        (self.regs[usize::from(reg::ITRAM_ADDR) + line] as u32) >> DRIVER_SHIFT
    }

    /// Writes a GPR, as a mixer control does, while it runs.
    pub fn poke(&mut self, gpr: u16, v: i32) {
        self.regs[usize::from(reg::GPR + gpr)] = v;
    }

    pub fn gpr(&self, gpr: u16) -> i32 {
        self.regs[usize::from(reg::GPR + gpr)]
    }

    pub fn output(&self, out: u16) -> i32 {
        self.regs[usize::from(reg::EXTOUT + out)]
    }

    pub fn bus(&mut self, bus: u8, v: i32) {
        self.regs[usize::from(reg::FXBUS + u16::from(bus))] = v;
    }

    /// Which memory line `k` is on, and the sample of it.
    fn cell(&self, k: usize) -> (bool, usize) {
        let ext = self.lines[k].index >= 0xc0;
        let at = ((self.aimed[k] >> self.shift) & TRAM_ADDR).wrapping_add(self.dbac) as usize;
        (ext, at % if ext { self.etram.len() } else { ITRAM })
    }

    /// One sample: the program, and between its instructions the delay memory.
    pub fn step(&mut self) {
        let mut pc = 0;
        for i in 0..self.turns.len() {
            let (at, what, k) = self.turns[i];
            while pc < at.min(self.code.len()) {
                self.run(self.code[pc]);
                pc += 1;
            }
            self.reach(what, k);
        }
        for pc in pc..self.code.len() {
            self.run(self.code[pc]);
        }
        self.dbac = self.dbac.wrapping_sub(1) & TRAM_ADDR;
    }

    fn reach(&mut self, what: Moment, k: usize) {
        let l = self.lines[k];
        let data = usize::from(reg::ITRAM_DATA) + usize::from(l.index);
        match what {
            Moment::Aim => {
                let now = self.regs[usize::from(reg::ITRAM_ADDR) + usize::from(l.index)] as u32;
                // The external memory comes sixteen samples at a time, from where the register
                // pointed when they were asked for; only the last bit of it is always looked at.
                // (When, a card decides as it starts; and it asks up to five samples early.)
                self.aimed[k] = if l.index >= 0xc0 && !self.dbac.is_multiple_of(16) {
                    let last = 1 << self.shift;
                    (self.aimed[k] & !last) | (now & last)
                } else {
                    now
                };
            }
            Moment::Move if access(l.flags) == Access::Read => {
                let (ext, at) = self.cell(k);
                self.fetched[k] = match (self.squeeze, ext) {
                    (true, true) => unsqueeze(self.etram[at]),
                    (true, false) => unsqueeze(self.itram[at]),
                    (false, true) => self.wide_e[at],
                    (false, false) => self.wide_i[at],
                };
            }
            Moment::Move => {
                let (ext, at) = self.cell(k);
                let v = self.regs[data];
                if self.dead[usize::from(ext)] {
                } else if ext {
                    self.etram[at] = squeeze(v);
                    self.wide_e[at] = v;
                } else {
                    self.itram[at] = squeeze(v);
                    self.wide_i[at] = v;
                }
            }
            Moment::Show => self.regs[data] = self.fetched[k],
        }
    }

    fn run(&mut self, w: [u32; 2]) {
        let (x, y) = ((w[0] >> 12) & 0x7ff, w[0] & 0x7ff);
        let (code, r, a) = ((w[1] >> 24) & 0xf, (w[1] >> 12) & 0x7ff, w[1] & 0x7ff);
        let get = |i: u32| self.regs[i as usize];
        let (a, x, y) = (get(a), get(x), get(y));
        let (la, lx, ly) = (i64::from(a), i64::from(x), i64::from(y));
        let mut sat = false;
        let mut clip = |v: i64| {
            let c = v.clamp(i64::from(i32::MIN), i64::from(i32::MAX));
            sat |= c != v;
            c as i32
        };
        let v = match code as u8 {
            op::MACS => clip(la + ((lx * ly) >> 31)),
            op::MACS1 => clip(la + ((-lx * ly) >> 31)),
            op::MACINTS => clip(la + lx * ly),
            op::ACC3 => clip(la + lx + ly),
            op::ANDXOR => (a & x) ^ y,
            op::TSTNEG => {
                if a >= y {
                    x
                } else {
                    !x
                }
            }
            op::LIMITGE => {
                if a >= y {
                    x
                } else {
                    y
                }
            }
            op::LIMITLT => {
                if a < y {
                    x
                } else {
                    y
                }
            }
            op::INTERP => clip(la + ((lx * (ly - la)) >> 31)),
            op::SKIP if w == NOP => return,
            other => panic!("opcode {other:#x} is not one the patch uses"),
        };
        self.saturated |= sat;
        // The constants are in ROM; a result sent there is thrown away.
        if !(0xc0..=0xde).contains(&r) {
            self.regs[r as usize] = v;
        }
    }

    /// A frame of the four stereo streams in as the PCM voices bring it (16 bits at half
    /// volume), a frame of the front output out.
    pub fn frame(&mut self, streams: [i16; 8]) -> (f32, f32) {
        for (i, s) in streams.into_iter().enumerate() {
            self.bus(FIRST_BUS + i as u8, i32::from(s) << 15);
        }
        self.step();
        let f = |v: i32| v as f32 / 2_147_483_648.0;
        (
            f(self.output(reg::OUT_AFRONT)),
            f(self.output(reg::OUT_AFRONT + 1)),
        )
    }
}

/// What the engine's five signals (dry left and right, and the three sends) are as the eight
/// samples of a frame.
pub fn to_streams([l, r, reverb, echo, chorus]: [f32; 5]) -> [i16; 8] {
    // `as` holds what is over full scale at it.
    let q = |x: f32, scale: f32| (x * 32_768.0 * scale).round() as i16;
    let s = |x: f32| q(x, SEND_SCALE);
    [
        q(l, DRY_SCALE),
        q(r, DRY_SCALE),
        s(reverb),
        s(reverb),
        s(echo),
        s(echo),
        s(chorus),
        s(chorus),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::{Echo, Reverb, Rng};

    /// Runs the four streams through the patch, and says what came out of the front in the
    /// mix's own scale, late by the look-ahead taken off.
    fn play(m: &mut Machine, n: usize, mut x: impl FnMut(usize) -> [f32; 5]) -> Vec<(f32, f32)> {
        let mut out: Vec<_> = (0..n + LOOK)
            .map(|i| m.frame(to_streams(if i < n { x(i) } else { [0.0; 5] })))
            .collect();
        out.drain(..LOOK);
        out
    }

    fn machine(s: &Settings) -> Machine {
        let p = Patch::new(ETRAMS[0], false);
        let mut m = Machine::new(&p);
        for (g, v) in p.live.into_iter().zip(p.live_values(s)) {
            m.poke(g, v);
        }
        // Echo times glide; begin where a song has long settled.
        for _ in 0..60_000 {
            m.step();
        }
        m.saturated = false;
        m
    }

    fn snr(want: &[(f32, f32)], got: &[(f32, f32)]) -> f64 {
        let sq = |x: f32| f64::from(x).powi(2);
        let s: f64 = want.iter().map(|w| sq(w.0) + sq(w.1)).sum();
        let e: f64 = want
            .iter()
            .zip(got)
            .map(|(w, g)| sq(w.0 - g.0) + sq(w.1 - g.1))
            .sum();
        10.0 * (s / e.max(1e-30)).log10()
    }

    fn rms(x: impl Iterator<Item = f32>) -> f64 {
        let (n, s) = x.fold((0, 0.0), |(n, s), x| (n + 1, s + f64::from(x).powi(2)));
        (s / f64::from(n.max(1))).sqrt()
    }

    fn noise(n: usize, level: f32) -> Vec<f32> {
        let mut r = Rng::new(9);
        let mut lp = crate::dsp::OnePole::new(4000.0, RATE);
        (0..n)
            .map(|i| lp.lp(r.bi()) * if i % 40_000 < 9000 { level } else { 0.0 })
            .collect()
    }

    /// [`crate::dsp::Chorus`] with its sweeps' phases worked out afresh, `from` samples in. The
    /// plain one adds them up in one float, and is 3 samples of sweep out after a second.
    fn chorus(x: &[f32], from: usize) -> Vec<(f32, f32)> {
        let turn = |hz: f64, i: usize| hz * i as f64 / f64::from(RATE);
        let sin = |t: f64| (t * std::f64::consts::TAU).sin();
        let tap = |i: usize, back: f64| {
            let whole = back as usize;
            let at = |k: usize| i.checked_sub(k).map_or(0.0, |j| f64::from(x[j]));
            at(whole) + (at(whole + 1) - at(whole)) * back.fract()
        };
        (0..x.len())
            .map(|i| {
                // The card aims a read a sample before it comes in.
                let now = from + i;
                let (mut l, mut r) = (0.0, 0.0);
                for k in 0..3 {
                    let s = 216.0 * sin(turn(0.42, now) + f64::from(k) / 3.0)
                        + 14.4 * sin(turn(5.7, now));
                    l += 0.4 * tap(i, 624.0 + s);
                    r += 0.4 * tap(i, 624.0 - s);
                }
                (l as f32, r as f32)
            })
            .collect()
    }

    const SPACE: Settings = Settings {
        space: true,
        reverb_s: 6.0,
        echo_s: 0.375,
        echo_feedback: 0.5,
        echo_tone: 2500.0,
        level: 1.0,
    };

    #[test]
    fn it_fits_the_card() {
        for (etram, late, longest) in [(ETRAMS[0], false, 1.2), (ETRAMS[1], true, 0.7)] {
            let p = Patch::new(etram, late);
            assert!(p.longest as f32 > longest * RATE);
            println!(
                "{} instructions of 1024, {} GPRs, {} internal and {} external TRAM registers, {} \
                 of {ITRAM} and {} of {etram} samples",
                p.code.len(),
                p.gprs.len(),
                p.lines.iter().filter(|l| l.index < 0xc0).count(),
                p.lines.iter().filter(|l| l.index >= 0xc0).count(),
                p.itram_used,
                p.etram_used
            );
            assert!(p.code.len() < 400, "{}", p.code.len());
            // The largest address must not reach the sign: the DSP saturates sums over it.
            assert!((p.etram_used as u64 + 2) << ADDR_SHIFT < 1 << 31);
            // No line's register is used twice, and no GPR of the kernel's is touched.
            let mut seen: Vec<u8> = p.lines.iter().map(|l| l.index).collect();
            seen.sort_unstable();
            seen.dedup();
            assert_eq!(seen.len(), p.lines.len());
            for w in &p.code {
                for r in [
                    (w[0] >> 12) & 0x7ff,
                    w[0] & 0x7ff,
                    (w[1] >> 12) & 0x7ff,
                    w[1] & 0x7ff,
                ] {
                    let low = 0x400..0x400 + u32::from(FIRST_GPR);
                    assert!(!low.contains(&r), "GPR {r:#x} is the kernel's");
                }
            }
        }
    }

    #[test]
    fn instructions_are_packed_as_the_kernel_packs_them() {
        // `A_OP(icode, &ptr, 0x0f, 0xc0, 0xc0, 0xcf, 0xc0)`, the driver's own filler.
        assert_eq!(NOP, encode(op::SKIP, 0xc0, 0xc0, 0xcf, 0xc0));
        assert_eq!(NOP, [0x000c_f0c0, 0x0f0c_00c0]);
        assert_eq!(
            encode(4, 0x468, 0xc0, 0x401, 0xc5),
            [0x0040_10c5, 0x0446_80c0]
        );
    }

    /// The words that went to an EMU10K1's delay memory: a read 1 and a write 2.
    fn as_an_emu10k1(mut p: Image) -> Image {
        for [_, w] in &mut p.tram {
            *w = (*w & TRAM_ADDR)
                | match access(*w) {
                    Access::Off => 0,
                    Access::Read => 0x10_0000,
                    Access::Write => 0x20_0000,
                };
        }
        p
    }

    #[test]
    fn delay_lines_are_told_what_to_do_as_an_audigy_is() {
        assert_eq!((TRAM_READ, TRAM_WRITE), (0x2 << 20, 0x6 << 20));
        use Access::{Off, Read, Write};
        let all: Vec<_> = (0..8).map(|c| access(c << 20 | 0x1234)).collect();
        // The whole number, and not its bits: a write has the read's in it.
        assert_eq!(all, [Off, Off, Read, Off, Read, Off, Write, Write]);
        let p = Patch::new(ETRAMS[0], false).image();
        for memory in [&p.tram[..0xc0], &p.tram[0xc0..]] {
            for (code, least) in [(2, 5), (6, 3)] {
                let n = memory.iter().filter(|t| t[1] >> 20 == code).count();
                assert!(n >= least, "{n} with {code}");
            }
            assert!(memory.iter().all(|t| [0, 2, 6].contains(&(t[1] >> 20))));
        }
        // With an EMU10K1's numbers nothing is ever written, and there is nothing to hear.
        let loudest = |p: &Image| {
            let mut m = Machine::load(p, ADDR_SHIFT, ETRAMS[0]);
            let x = noise(9000, 0.8);
            play(&mut m, 40_000, |i| {
                let x = x.get(i).copied().unwrap_or(0.0);
                [0.0, 0.0, x, x, x]
            })
            .iter()
            .fold(0.0f32, |b, g| b.max(g.0.abs()))
        };
        assert!(loudest(&p) > 0.1);
        assert_eq!(loudest(&as_an_emu10k1(p)), 0.0);
    }

    /// Lets a probe run, on a card whose memory begins with noise in it.
    fn after_probe(p: &Image, shift: u32, dead: [bool; 2]) -> Result<(), String> {
        let mut m = Machine::load(p, shift, PROBE_ETRAM);
        m.dead = dead;
        let mut r = Rng::new(3);
        for i in 0..ITRAM {
            m.itram[i] = squeeze((r.bi() * 2e9) as i32);
            m.etram[i] = squeeze((r.bi() * 2e9) as i32);
        }
        let read = |m: &Machine| Image {
            gprs: (0..0x200).map(|g| (g, m.gpr(g) as u32)).collect(),
            ..p.clone()
        };
        let time = (PROBE_TO - PROBE_FROM) as usize;
        for _ in 0..time - 1 {
            m.step();
            assert_eq!(m.output(reg::OUT_FRONT), 0);
        }
        assert_eq!(probed(&read(&m)), None, "not yet");
        m.step();
        assert!(PROBE_TIME.as_secs_f32() * RATE >= time as f32);
        if !dead[0] && shift == ADDR_SHIFT {
            assert!(m.itram.iter().all(|x| *x == 0), "silence is left");
        }
        probed(&read(&m)).expect("done")
    }

    #[test]
    fn the_probe_leaves_the_card_nothing_to_write() {
        let probe = probe();
        for l in Patch::new(ETRAMS[0], true).lines {
            let w = probe.tram[usize::from(l.index)][1];
            if l.index >= 0xc0 {
                assert_eq!(access(w), Access::Write, "{:#x}", l.index);
            }
        }
        assert!(
            probe
                .tram
                .iter()
                .all(|t| ((t[1] & TRAM_ADDR) as usize) < PROBE_ETRAM / 2)
        );
    }

    #[test]
    fn the_probe_tells_whether_delay_memory_delays() {
        let ok = [false; 2];
        assert_eq!(after_probe(&probe(), ADDR_SHIFT, ok), Ok(()));
        // A DSP that counts its addresses otherwise.
        for shift in [9, 10, 12] {
            let e = after_probe(&probe(), shift, ok).unwrap_err();
            assert!(e.contains("does not give back"), "{e}");
        }
        for (dead, name) in [([true, false], "internal"), ([false, true], "external")] {
            let e = after_probe(&probe(), ADDR_SHIFT, dead).unwrap_err();
            assert!(e.contains(name) && e.contains("does not give back"), "{e}");
        }
        // The numbers this was once written with.
        let e = after_probe(&as_an_emu10k1(probe()), ADDR_SHIFT, [true, false]).unwrap_err();
        assert!(e.contains("does not give back"), "{e}");
    }

    /// Runs a write into and a read out of one of the memories, the one at its slot in the program
    /// and the other, and the read's address, at theirs; says how late what the read's register
    /// has at slot `look` is.
    fn late(write: (u8, usize), read: (u8, usize), look: usize) -> usize {
        let mut a = Asm::new();
        a.lines = vec![
            Line {
                index: write.0,
                addr: 0,
                flags: TRAM_WRITE,
            },
            Line {
                index: read.0,
                addr: 0,
                flags: TRAM_READ,
            },
        ];
        // The clock in the program's first instruction, in steps the memory keeps to the bit.
        let (clock, step, to, seen) = (a.gpr(0), a.gpr(4096), a.gpr(1000 << ADDR_SHIFT), a.gpr(0));
        a.code = vec![NOP; 1000];
        a.code[0] = encode(op::ACC3, clock, clock, step, reg::ZERO);
        let at = |base: u16, l: u8| base + u16::from(l);
        let mov = |r: u16, v: u16| encode(op::ACC3, r, v, reg::ZERO, reg::ZERO);
        a.code[write.1] = mov(at(reg::ITRAM_DATA, write.0), clock);
        a.code[read.1] = mov(at(reg::ITRAM_ADDR, read.0), to);
        a.code[look] = mov(seen, at(reg::ITRAM_DATA, read.0));
        let p = image("", &a.gprs, &a.lines, &a.code);
        let mut m = Machine::load(&p, ADDR_SHIFT, ITRAM);
        for _ in 0..3000 {
            m.step();
        }
        let gpr = |r: u16| m.gpr(r - reg::GPR);
        ((gpr(clock) - gpr(seen)) / 4096) as usize
    }

    #[test]
    fn each_tram_register_has_its_turn_as_on_the_card() {
        // All of these were measured on an SB0160: register, 4n, and the first instruction that
        // finds the new sample.
        for (n, first) in [(30, 122), (100, 402), (191, 766)] {
            let write = (60, 30);
            assert_eq!(late(write, (n, 1), first - 1), 1001);
            assert_eq!(late(write, (n, 1), first), 1000);
        }
        for (n, first) in [(0xc0, 770), (0xc0 + 40, 930)] {
            assert_eq!(late((0xff, 30), (n, 1), first - 1), 1001);
            assert_eq!(late((0xff, 30), (n, 1), first), 1000);
        }
        // The last instruction whose sample is still written.
        for (write, read, last) in [(100, 2, 397), (0xc0 + 20, 0xc1, 845)] {
            assert_eq!(late((write, last), (read, 1), 999), 1000);
            assert_eq!(late((write, last + 1), (read, 1), 999), 1001);
        }
    }

    #[test]
    fn the_external_memory_looks_at_an_address_every_sixteen_samples() {
        // An address that moves by two samples every sample.
        let moves = |ext: bool| {
            let mut a = Asm::new();
            let (w, at) = a.delay(ext, 4000);
            let r = a.tram(ext, at, TRAM_READ);
            let (clock, step) = (a.gpr(0), a.gpr(4096));
            let (to, two) = (
                a.gpr((at as i32 + 2100) << ADDR_SHIFT),
                a.gpr(-2 << ADDR_SHIFT),
            );
            a.add(clock, clock, step);
            a.mov(w, clock);
            a.add(to, to, two);
            a.mov(r.1, to);
            let p = image("", &a.gprs, &a.lines, &a.code);
            let mut m = Machine::load(&p, ADDR_SHIFT, ITRAM);
            let mut late = Vec::new();
            for i in 0..1000 {
                m.step();
                let data = usize::from(r.0);
                late.push((m.gpr(clock - reg::GPR) - m.regs[data]) / 4096);
                if i < 800 {
                    late.clear();
                }
            }
            late.windows(2).filter(|w| w[0] != w[1]).count()
        };
        assert_eq!(moves(false), 199);
        assert!((12..=13).contains(&moves(true)), "{}", moves(true));
        // So nothing of the patch's aims at it but what a song sets.
        let p = Patch::new(ETRAMS[0], false);
        let mut m = Machine::new(&p);
        let ext = |m: &Machine| m.regs[usize::from(reg::ETRAM_ADDR)..][..0x40].to_vec();
        m.step();
        let first = ext(&m);
        for _ in 0..5000 {
            m.step();
            assert_eq!(ext(&m), first);
        }
    }

    #[test]
    fn delay_memory_keeps_about_twelve_bits() {
        let mut worst = 0.0f64;
        for i in 0..100_000i64 {
            let x = (i * 21_474 * if i % 2 == 0 { 1 } else { -1 }) as i32;
            let e = f64::from(unsqueeze(squeeze(x)) - x).abs();
            if x.abs() >= 1 << 24 {
                worst = worst.max(e / f64::from(x.abs()));
            } else {
                assert!(e <= 4096.0);
            }
        }
        assert!(worst < 1.0 / 2048.0, "{worst}");
        // What an SB0160 gave back, of either memory.
        for (x, back) in [
            (0x5a5a_5a5au32, 0x5a58_0000u32),
            (0x7fff_ffff, 0x7ffc_0000),
            (0x1234_5678, 0x1234_0000),
            (4095, 0),
            (0xffff_ffff, 0xffff_f000),
            (0xffff_efff, 0xffff_e000),
            (0x8000_0000, 0x8003_f000),
            (0xedcb_a988, 0xedcb_f000),
            (0xff80_0000, 0xff80_0000),
            (0xa5a5_a5a6, 0xa5a7_f000),
            (0xffd4_a627, 0xffd4_a000),
        ] {
            let got = unsqueeze(squeeze(x as i32)) as u32;
            assert_eq!(got, back, "{x:#x}: {got:#x}");
        }
    }

    #[test]
    fn dry_passes_at_unity() {
        let mut m = machine(&Settings::default());
        let x = |i: usize| (i as f32 * std::f32::consts::TAU * 997.0 / RATE).sin();
        let got = play(&mut m, 24_000, |i| {
            [0.5 * x(i), -0.25 * x(i), 0.0, 0.0, 0.0]
        });
        // The DC blocker turns the phase a little even here: run the same one.
        let mut dc = [crate::dsp::DcBlock::new(RATE); 2];
        let want: Vec<_> = (0..24_000)
            .map(|i| (dc[0].run(0.5 * x(i)), dc[1].run(-0.25 * x(i))))
            .collect();
        let db = snr(&want, &got);
        let gain = rms(got.iter().map(|g| g.0)) / rms(want.iter().map(|w| w.0));
        println!("dry: {db:.1} dB, gain {gain:.6}");
        assert!(db > 70.0 && (gain - 1.0).abs() < 1e-3, "{db} {gain}");
        assert!(!m.saturated);
        assert_eq!(m.output(reg::OUT_AFRONT), m.output(reg::OUT_HEADPHONE));
        assert_eq!(m.output(reg::OUT_REAR), 0);
    }

    #[test]
    fn the_echo_goes_left_then_right_on_time() {
        let mut m = machine(&Settings {
            space: false,
            ..SPACE
        });
        let click = |i: usize| if i < 24 { 0.5 } else { 0.0 };
        let got = play(&mut m, 80_000, |i| [0.0, 0.0, 0.0, click(i), 0.0]);
        let step = (0.375 * RATE) as usize;
        // Where, how loud and on which side each repeat is.
        let hit = |k: usize| {
            let from = k * step - 200;
            let side = |f: fn(&(f32, f32)) -> f32| {
                got[from..from + 600]
                    .iter()
                    .map(f)
                    .enumerate()
                    .fold((0, 0.0f32), |b, (i, x)| {
                        if x.abs() > b.1 {
                            (from + i, x.abs())
                        } else {
                            b
                        }
                    })
            };
            (side(|g| g.0), side(|g| g.1))
        };
        let (l1, r1) = hit(1);
        let (l2, r2) = hit(2);
        let (l3, r3) = hit(3);
        println!("echo: {l1:?} {r1:?} / {l2:?} {r2:?} / {l3:?} {r3:?}");
        assert!(l1.1 > 0.4 && r1.1 < 1e-3, "first on the left");
        assert!(r2.1 > 0.1 && l2.1 < 2e-2, "second on the right");
        assert!(
            l3.1 > 0.03 && l3.1 < r2.1 && r3.1 < 2e-2,
            "third on the left again"
        );
        assert!(l1.0.abs_diff(step) <= 25 && r2.0.abs_diff(2 * step) <= 40);
        assert!(
            got[..step - 1].iter().all(|g| g.0.abs() < 1e-3),
            "nothing early"
        );
    }

    #[test]
    fn each_effect_is_the_tracker_s_own() {
        // The plain effects on the same input, with the mix's DC blocker after them. Kept at 32
        // bits a sample the program is theirs but for its rounding; at the card's 16, its
        // delay memory's.
        let x = noise(160_000, 0.5);
        let x: Vec<f32> = x
            .iter()
            .map(|x| (x * 32_768.0).round() / 32_768.0)
            .collect();
        for (name, which, s, wide, card) in [
            ("room", 2, Settings::default(), 60.0, 45.0),
            // Its sway is where they part, and the plain one is the one that is out: its phase,
            // added up in one float, is half a thousandth of a turn off by now, which is a
            // sixteenth of a sample on the odd lines.
            ("space", 2, SPACE, 28.0, 28.0),
            (
                "echo",
                3,
                Settings {
                    space: false,
                    ..SPACE
                },
                60.0,
                50.0,
            ),
            ("chorus", 4, Settings::default(), 48.0, 48.0),
        ] {
            let mut db = [0.0; 2];
            for (squeeze, db) in [false, true].into_iter().zip(&mut db) {
                let mut m = machine(&s);
                m.squeeze = squeeze;
                let got = play(&mut m, x.len(), |i| {
                    let mut f = [0.0; 5];
                    f[which] = x[i];
                    f
                });
                let mut dc = [crate::dsp::DcBlock::new(RATE); 2];
                let (mut room, mut space) =
                    (Reverb::new(RATE, 2.4, 1.25), Reverb::space(RATE, 6.0));
                let mut echo = Echo::new(RATE);
                let swept = chorus(&x, 60_000);
                echo.set(s.echo_s, s.echo_feedback, s.echo_tone);
                // The sway starts where the machine's has got to.
                for _ in 0..60_000 {
                    space.run(0.0, 0.0);
                }
                let want: Vec<_> = x
                    .iter()
                    .zip(&swept)
                    .map(|(&x, &swept)| {
                        let (l, r) = match name {
                            "room" => room.run(x, x),
                            "space" => space.run(x, x),
                            "echo" => echo.run(x, x),
                            _ => swept,
                        };
                        (dc[0].run(l), dc[1].run(r))
                    })
                    .collect();
                *db = snr(&want, &got);
                assert!(!m.saturated, "{name}");
            }
            println!(
                "{name}: {:.1} dB at 32 bits, {:.1} dB at the card's 16",
                db[0], db[1]
            );
            assert!(db[0] > wide && db[1] > card, "{name}: {db:?}");
        }
    }

    #[test]
    fn the_reverbs_die_away_as_asked() {
        for (s, t60) in [
            (Settings::default(), 2.4),
            (SPACE, 6.0),
            (
                Settings {
                    reverb_s: 3.0,
                    ..SPACE
                },
                3.0,
            ),
        ] {
            let mut m = machine(&s);
            let x = noise(9000, 0.8);
            let got = play(&mut m, 48_000 * 4, |i| {
                [0.0, 0.0, x.get(i).copied().unwrap_or(0.0), 0.0, 0.0]
            });
            let at = |sec: f64| {
                let i = (sec * f64::from(RATE)) as usize;
                20.0 * rms(got[i..i + 12_000].iter().map(|g| g.0)).log10()
            };
            // The damping takes the top faster, so it may be under the plain sixty dB, not over.
            let fell = at(0.5) - at(2.0);
            println!("t60 {t60}: fell {fell:.1} dB in 1.5 s");
            let plain = 60.0 * 1.5 / t60;
            assert!(
                fell > plain * 0.9 && fell < plain * 2.2,
                "{fell} against {plain}"
            );
            // And it stops: no hum left in the loops.
        }
    }

    #[test]
    fn a_tail_ends_in_silence() {
        let mut m = machine(&Settings {
            reverb_s: 1.0,
            ..SPACE
        });
        let x = noise(9000, 0.8);
        let got = play(&mut m, 48_000 * 12, |i| {
            let x = x.get(i).copied().unwrap_or(0.0);
            [0.0, 0.0, x, x, x]
        });
        let left = got[48_000 * 11..]
            .iter()
            .fold(0.0f32, |b, g| b.max(g.0.abs()).max(g.1.abs()));
        println!("left after 11 s: {:.1} dB", 20.0 * left.max(1e-9).log10());
        assert!(left < 1e-4, "{left}");
    }

    #[test]
    fn the_chorus_is_wide() {
        let mut m = machine(&Settings::default());
        let x = noise(48_000, 0.5);
        let got = play(&mut m, x.len(), |i| [0.0, 0.0, 0.0, 0.0, x[i]]);
        let mid = rms(got.iter().map(|g| 0.5 * (g.0 + g.1)));
        let side = rms(got.iter().map(|g| 0.5 * (g.0 - g.1)));
        println!("chorus: side/mid {:.3}", side / mid);
        assert!(side > 0.3 * mid, "{side} {mid}");
        // Mono in, so nothing of it is wide before.
    }

    #[test]
    fn however_loud_it_bends_and_never_clips() {
        let s = Settings::default();
        for level in [0.5f32, 0.8, 1.3, 1.95] {
            let mut m = machine(&s);
            let x = |i: usize| level * (i as f32 * std::f32::consts::TAU * 110.0 / RATE).sin();
            let got = play(&mut m, 48_000, |i| [x(i), x(i), 0.0, 0.0, 0.0]);
            let top = got.iter().fold(0.0f32, |b, g| b.max(g.0.abs()));
            // What is not the tone, once it has settled.
            let tail = &got[24_000..];
            let thd = |x: &[(f32, f32)]| {
                let (mut re, mut im) = (0.0f64, 0.0f64);
                for (i, g) in x.iter().enumerate() {
                    let a = std::f64::consts::TAU * 110.0 * i as f64 / f64::from(RATE);
                    re += f64::from(g.0) * a.sin();
                    im += f64::from(g.0) * a.cos();
                }
                let tone = (re * re + im * im) * 2.0 / x.len() as f64;
                let all: f64 = x.iter().map(|g| f64::from(g.0).powi(2)).sum();
                10.0 * ((all - tone).max(1e-20) / all).log10()
            };
            let mut plain = crate::dsp::Limiter::new(RATE, crate::engine::CEILING);
            let theirs: Vec<_> = (0..48_000).map(|i| plain.run(x(i), x(i))).collect();
            let (theirs, thd) = (thd(&theirs[24_000..]), thd(tail));
            println!(
                "level {level}: peak {top:.3}, distortion {thd:.1} dB, plain limiter {theirs:.1} dB"
            );
            assert!(top < CEILING as f32 + 1e-3, "{top}");
            assert!(thd < -60.0, "{thd}");
            if level <= 0.8 {
                // Under the limiter and the knee nothing is touched.
                let top = tail.iter().fold(0.0f32, |b, g| b.max(g.0.abs()));
                assert!((top - level).abs() < 2e-3, "{top}");
            }
        }
    }

    #[test]
    fn it_comes_up_from_nothing_and_goes_down_to_it() {
        let p = Patch::new(ETRAMS[0], false);
        let mut m = Machine::new(&p);
        let frame = |m: &mut Machine| m.frame(to_streams([0.5, 0.5, 0.3, 0.3, 0.3])).0.abs();
        let first = (0..250).map(|_| frame(&mut m)).fold(0.0, f32::max);
        // Sixty samples out of the look-ahead, a quarter of the way up.
        assert!(first < 0.13, "{first}");
        for _ in 0..20_000 {
            frame(&mut m);
        }
        for (g, v) in p.live.into_iter().zip(p.live_values(&Settings {
            level: 0.0,
            ..Settings::default()
        })) {
            m.poke(g, v);
        }
        for _ in 0..10_000 {
            frame(&mut m);
        }
        let last = (0..250).map(|_| frame(&mut m)).fold(0.0, f32::max);
        assert!(last < 1e-4, "{last}");
    }

    #[test]
    fn a_song_changes_the_settings_while_it_runs() {
        let p = Patch::new(ETRAMS[0], false);
        let mut m = machine(&SPACE);
        let mut live = Live::new(&p, &SPACE);
        let mut last = 0.0f32;
        let mut jump = 0.0f32;
        let mut s = SPACE;
        for i in 0..96_000 {
            if i % 24_000 == 12_000 {
                s = Settings {
                    echo_s: 0.2 + i as f32 * 1e-5,
                    reverb_s: 3.0,
                    ..SPACE
                };
            }
            if i % 512 == 0 {
                let clock = Duration::from_secs_f32(i as f32 / RATE);
                for (g, v) in p
                    .live
                    .into_iter()
                    .zip(live.next(&p, &s, clock).into_iter().flatten())
                {
                    m.poke(g, v);
                }
            }
            let x = 0.2 * (i as f32 * std::f32::consts::TAU * 220.0 / RATE).sin();
            let (l, _) = m.frame(to_streams([x, x, x, x, 0.0]));
            jump = jump.max((l - last).abs());
            last = l;
        }
        println!("largest step {jump:.4}");
        assert!(!m.saturated && jump < 0.15, "{jump}");
    }

    /// Has the machine do as the driver does: a control's GPRs written one by one, with a few
    /// samples of the program between them.
    struct Slowly {
        left: Vec<(u16, i32)>,
    }

    impl Slowly {
        const APART: usize = 7;

        fn write(&mut self, p: &Patch, v: [i32; LIVE]) {
            assert!(self.left.is_empty());
            self.left = p.live.into_iter().zip(v).rev().collect();
        }

        fn step(&mut self, i: usize, m: &mut Machine) {
            if i.is_multiple_of(Slowly::APART)
                && let Some((g, v)) = self.left.pop()
            {
                m.poke(g, v);
            }
        }
    }

    /// Four seconds of a steady tone into the reverb and the echo while the settings go from one
    /// to the other after two: the largest second difference before and after, which a tone keeps
    /// small and a click does not; and the loudest it was. `careful` with [`Live`], or all at once.
    fn change(from: &Settings, to: &Settings, careful: bool) -> (f32, f32, f32) {
        let p = Patch::new(ETRAMS[0], false);
        let mut m = machine(from);
        let mut live = Live::new(&p, from);
        let mut slowly = Slowly { left: Vec::new() };
        let (mut y, mut bend, mut top) = ([0.0f32; 2], [0.0f32; 2], 0.0f32);
        for i in 0..192_000 {
            let want = if i < 96_000 { from } else { to };
            if i % 512 == 0 {
                if careful {
                    let clock = Duration::from_secs_f64(i as f64 / f64::from(RATE));
                    if let Some(v) = live.next(&p, want, clock) {
                        slowly.write(&p, v);
                    }
                } else if i == 96_256 {
                    slowly.write(&p, p.live_values(want));
                }
            }
            slowly.step(i, &mut m);
            let x = 0.3 * (i as f32 * std::f32::consts::TAU * 220.0 / RATE).sin();
            let (l, _) = m.frame(to_streams([0.0, 0.0, x, x, 0.0]));
            let b = &mut bend[usize::from(i >= 96_000)];
            // (From where it has settled.)
            if i > 48_000 {
                *b = b.max((l - 2.0 * y[0] + y[1]).abs());
            }
            y = [l, y[0]];
            top = top.max(l.abs());
        }
        if careful {
            assert_eq!(
                (live.phase, live.echo, live.now),
                (Phase::Open, Phase::Open, *to)
            );
            for (g, v) in p.live.into_iter().zip(p.live_values(to)) {
                assert_eq!(m.gpr(g), v);
            }
        }
        assert!(!m.saturated);
        (bend[0], bend[1], top)
    }

    #[test]
    fn a_change_of_reverb_does_not_click() {
        let room = Settings::default();
        let echo = Settings {
            echo_s: 0.3,
            echo_feedback: 0.2,
            echo_tone: 900.0,
            reverb_s: 3.0,
            ..SPACE
        };
        for (name, from, to) in [
            ("space to room", SPACE, room),
            ("room to space", room, SPACE),
            ("another echo and decay", SPACE, echo),
        ] {
            let (before, after, top) = change(&from, &to, true);
            let (_, naive, _) = change(&from, &to, false);
            println!("{name}: bends {before:.5}, changing {after:.5}, all at once {naive:.5}");
            // What fading the loudest of it in 4 ms bends it by, on top of what it had.
            let most = before + top * (1.0 / 192.0);
            assert!(after < most, "{name}: {after} on {before}, and not {most}");
            assert!(naive > 4.0 * after, "{name}: the test hears nothing");
        }
    }

    #[test]
    fn a_change_waits_its_turn_and_can_be_taken_back() {
        let p = Patch::new(ETRAMS[0], false);
        let at = |ms: u64| Duration::from_millis(ms);
        let room = Settings::default();
        let mut live = Live::new(&p, &room);
        assert_eq!(live.next(&p, &room, at(0)), None);
        // Shut, with the old lengths; the echo and the volume need not wait.
        let want = Settings {
            level: 0.5,
            ..SPACE
        };
        let v = live.next(&p, &want, at(10)).unwrap();
        let (old, new) = (p.live_values(&room), p.live_values(&want));
        assert_eq!(v[LINES..LINES + 8], old[LINES..LINES + 8]);
        assert_eq!((v[GATE], v[GAINS], v[GAINS + 7]), (0, 0, 0));
        assert_eq!((v[LEVEL], v[FEEDBACK]), (new[LEVEL], new[FEEDBACK]));
        // Taken back.
        assert_eq!(live.next(&p, &room, at(20)), Some(old));
        assert_eq!(live.next(&p, &room, at(30)), None);
        // And after all. The clock of its closing begins with the call after the write.
        live.next(&p, &want, at(1000)).unwrap();
        assert_eq!(live.next(&p, &want, at(1010)), None);
        assert_eq!(live.next(&p, &want, at(1039)), None);
        let v = live.next(&p, &want, at(1040)).unwrap();
        assert_eq!((v[GATE], v[GAINS]), (new[GATE], 0));
        assert_eq!(v[LINES..LINES + 8], new[LINES..LINES + 8]);
        // Each line in its turn, and none while there is anything from before in it.
        let mut out = 0;
        for ms in (1050..1400).step_by(10) {
            let Some(v) = live.next(&p, &want, at(ms)) else {
                continue;
            };
            let filled = (ms - 1050) as usize * 48;
            for k in 0..8 {
                assert_eq!(v[GAINS + k] != 0, filled > p.rooms[1].lines[k] + 256);
            }
            out += 1;
        }
        assert!(out > 3 && live.phase == Phase::Open && live.written == new);
        assert_eq!(live.next(&p, &want, at(1400)), None);
    }

    #[test]
    fn the_master_volume_is_over_the_tails_and_over_nobody_else() {
        let p = Patch::new(ETRAMS[0], false);
        let quiet = Settings {
            level: 0.0,
            ..SPACE
        };
        let half = Settings {
            level: 0.5,
            ..SPACE
        };
        let x = noise(30_000, 0.8);
        // A second of music, then only what rings on, and the volume turned at the end of the
        // music. Meanwhile another program plays, or does not.
        let run = |turn: &Settings, other: f32| {
            let mut m = machine(&SPACE);
            (0..96_000usize)
                .map(|i| {
                    if i == 48_000 {
                        for (g, v) in p.live.into_iter().zip(p.live_values(turn)) {
                            m.poke(g, v);
                        }
                    }
                    let x = x.get(i).copied().unwrap_or(0.0);
                    let pcm = other * (i as f32 * std::f32::consts::TAU * 330.0 / RATE).sin();
                    m.bus(0, (pcm * 1.07e9) as i32);
                    m.bus(1, (pcm * 1.07e9) as i32);
                    m.frame(to_streams([0.0, 0.0, x, x, x]));
                    m.output(reg::OUT_AFRONT)
                })
                .collect::<Vec<_>>()
        };
        let (full, off, halved) = (run(&SPACE, 0.0), run(&quiet, 0.0), run(&half, 0.0));
        let peak = |x: &[i32]| x.iter().map(|x| x.unsigned_abs()).max().unwrap();
        let from = 72_000;
        println!(
            "half a second on: {:#x}, or {:#x}",
            peak(&full[from..]),
            peak(&off[from..])
        );
        assert!(peak(&full[from..]) > 1 << 22, "a tail to silence");
        assert_eq!(peak(&off[from..]), 0);
        let ratio = f64::from(peak(&halved[from..])) / f64::from(peak(&full[from..]));
        assert!((ratio - 0.5).abs() < 0.01, "{ratio}");
        // The other program is as loud with ours turned down as when ours has nothing to play.
        let other = run(&quiet, 0.5);
        let alone = {
            let mut m = machine(&SPACE);
            (0..96_000)
                .map(|i| {
                    let pcm = 0.5 * (i as f32 * std::f32::consts::TAU * 330.0 / RATE).sin();
                    m.bus(0, (pcm * 1.07e9) as i32);
                    m.step();
                    m.output(reg::OUT_AFRONT)
                })
                .collect::<Vec<_>>()
        };
        assert!(peak(&alone) > 1 << 29);
        // (But for the last of the limiter's gain, on its way back up from the music.)
        let apart = other[from..].iter().zip(&alone[from..]);
        let apart = apart.map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        println!("the other program, by {:#x} at most", apart);
        assert!(apart < peak(&alone) / 4096, "{apart:#x}");
    }

    #[test]
    fn a_digital_right_side_can_be_held_back_a_sample() {
        let play = |late: bool| {
            let mut m = Machine::new(&Patch::new(ETRAMS[0], late));
            let x = noise(20_000, 0.5);
            x.windows(8)
                .map(|x| {
                    m.frame(to_streams([x[0], x[7], x[0], 0.0, x[0]]));
                    let out = |o| [m.output(o), m.output(o + 1)];
                    [reg::OUT_FRONT, reg::OUT_AFRONT, reg::OUT_HEADPHONE].map(out)
                })
                .collect::<Vec<_>>()
        };
        let (plain, late) = (play(false), play(true));
        assert!(plain.iter().any(|f| f[0][1] != 0));
        for (i, (p, l)) in plain.iter().zip(&late).enumerate() {
            assert_eq!(p[0], p[1]);
            // Analog is as it was, and so is the left.
            assert_eq!((l[1], l[2], l[0][0]), (p[1], p[2], p[0][0]));
            assert_eq!(l[0][1], if i == 0 { 0 } else { plain[i - 1][0][1] });
        }
    }
}
