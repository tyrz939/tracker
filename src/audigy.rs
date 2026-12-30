//! The sound card as an instrument: finds an Audigy, puts the tracker's effects in its DSP
//! ([`crate::fx8010`]), sends four stereo streams to it, and puts back what was there.
//!
//! What the driver does with each request is in Linux 6.12's `sound/pci/emu10k1/emufx.c`,
//! `emupcm.c` and `emumixer.c`; the structures are `include/uapi/sound/emu10k1.h`'s. Loading a
//! program takes `CAP_SYS_ADMIN`.

use crate::alsa_raw::{
    Bank, EINVAL, ENOENT, ENOMEM, ElemId, Fd, Kernel, Pcm, cards, io_, ior, iow, iowr,
    read_control, text, write_control, zeroed,
};
use crate::fx8010::{
    self, FIRST_BUS, FIRST_GPR, Image, LIVE, Live, MAX_CODE, NOP, Patch, Settings, encode, op, reg,
};
use std::ffi::c_ulong;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const LONG: usize = c_ulong::BITS as usize;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct FxInfo {
    pub internal_tram_size: u32,
    pub external_tram_size: u32,
    pub fxbus_names: [[u8; 32]; 16],
    pub extin_names: [[u8; 32]; 16],
    pub extout_names: [[u8; 32]; 32],
    pub gpr_controls: u32,
}

/// `snd_emu10k1_fx8010_control_gpr`, the layout with `tlv`: what the driver takes once it has
/// been asked its version.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct FxControl {
    pub id: ElemId,
    pub vcount: u32,
    pub count: u32,
    pub gpr: [u16; 32],
    pub value: [i32; 32],
    pub min: i32,
    pub max: i32,
    pub translation: u32,
    pub tlv: *const u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct FxCode {
    pub name: [u8; 128],
    pub gpr_valid: [c_ulong; 0x200 / LONG],
    pub gpr_map: *mut u32,
    pub gpr_add_control_count: u32,
    pub gpr_add_controls: *mut FxControl,
    pub gpr_del_control_count: u32,
    pub gpr_del_controls: *mut ElemId,
    pub gpr_list_control_count: u32,
    pub gpr_list_control_total: u32,
    pub gpr_list_controls: *mut FxControl,
    pub tram_valid: [c_ulong; 0x100 / LONG],
    pub tram_data_map: *mut u32,
    pub tram_addr_map: *mut u32,
    pub code_valid: [c_ulong; 1024 / LONG],
    pub code: *mut u32,
}

pub const FX_INFO: u32 = ior::<FxInfo>(b'H', 0x10);
pub const FX_CODE_POKE: u32 = iow::<FxCode>(b'H', 0x11);
pub const FX_CODE_PEEK: u32 = iowr::<FxCode>(b'H', 0x12);
pub const FX_TRAM_SETUP: u32 = iow::<i32>(b'H', 0x20);
pub const FX_PVERSION: u32 = ior::<i32>(b'H', 0x40);
pub const FX_STOP: u32 = io_(b'H', 0x80);
pub const FX_CONTINUE: u32 = io_(b'H', 0x81);

/// The sizes and offsets that matter, for `scripts/check-abi.sh`.
pub fn abi() -> Vec<(&'static str, usize)> {
    use std::mem::offset_of;
    vec![
        ("sizeof snd_emu10k1_fx8010_info", size_of::<FxInfo>()),
        ("sizeof emu10k1_ctl_elem_id", size_of::<ElemId>()),
        (
            "sizeof snd_emu10k1_fx8010_control_gpr",
            size_of::<FxControl>(),
        ),
        (
            "offsetof snd_emu10k1_fx8010_control_gpr.min",
            offset_of!(FxControl, min),
        ),
        (
            "offsetof snd_emu10k1_fx8010_control_gpr.tlv",
            offset_of!(FxControl, tlv),
        ),
        ("sizeof snd_emu10k1_fx8010_code", size_of::<FxCode>()),
        (
            "offsetof snd_emu10k1_fx8010_code.gpr_map",
            offset_of!(FxCode, gpr_map),
        ),
        (
            "offsetof snd_emu10k1_fx8010_code.gpr_add_controls",
            offset_of!(FxCode, gpr_add_controls),
        ),
        (
            "offsetof snd_emu10k1_fx8010_code.gpr_list_controls",
            offset_of!(FxCode, gpr_list_controls),
        ),
        (
            "offsetof snd_emu10k1_fx8010_code.tram_valid",
            offset_of!(FxCode, tram_valid),
        ),
        (
            "offsetof snd_emu10k1_fx8010_code.code_valid",
            offset_of!(FxCode, code_valid),
        ),
        (
            "offsetof snd_emu10k1_fx8010_code.code",
            offset_of!(FxCode, code),
        ),
        ("SNDRV_EMU10K1_IOCTL_INFO", FX_INFO as usize),
        ("SNDRV_EMU10K1_IOCTL_CODE_POKE", FX_CODE_POKE as usize),
        ("SNDRV_EMU10K1_IOCTL_CODE_PEEK", FX_CODE_PEEK as usize),
        ("SNDRV_EMU10K1_IOCTL_TRAM_SETUP", FX_TRAM_SETUP as usize),
        ("SNDRV_EMU10K1_IOCTL_PVERSION", FX_PVERSION as usize),
        ("SNDRV_EMU10K1_IOCTL_STOP", FX_STOP as usize),
        ("SNDRV_EMU10K1_IOCTL_CONTINUE", FX_CONTINUE as usize),
    ]
}

fn set(bits: &mut [c_ulong], i: usize) {
    bits[i / LONG] |= 1 << (i % LONG);
}

/// Says what was being done when it went wrong.
fn doing(what: &str) -> impl Fn(io::Error) -> io::Error {
    move |e| io::Error::new(e.kind(), format!("{what}: {e}"))
}

/// The card's DSP.
struct Dsp {
    hw: Fd,
}

impl Dsp {
    fn open(kernel: &Arc<dyn Kernel>, card: u32) -> io::Result<Dsp> {
        let hw = Fd::open(kernel, &format!("/dev/snd/hwC{card}D0"))?;
        // Asking the version is also what makes the driver take controls with a `tlv`.
        let mut version = 0i32;
        // SAFETY: the request fills an int.
        unsafe { hw.call(FX_PVERSION, &mut version) }?;
        if version >> 16 != 1 {
            return Err(io::Error::other(format!("FX8010 interface {version:#x}")));
        }
        Ok(Dsp { hw })
    }

    /// Samples of external delay memory there now are.
    fn external(&self) -> io::Result<u32> {
        // SAFETY: a plain structure, and the request that fills it.
        let mut info: FxInfo = unsafe { zeroed() };
        unsafe { self.hw.call(FX_INFO, &mut info) }?;
        Ok(info.external_tram_size)
    }

    fn set_external(&self, samples: u32) -> io::Result<()> {
        let mut n = samples;
        // SAFETY: the request reads an int.
        unsafe { self.hw.call(FX_TRAM_SETUP, &mut n) }.map(drop)
    }

    fn peek(&self) -> io::Result<Image> {
        let mut gprs = vec![0u32; 0x200];
        let (mut data, mut addr) = (vec![0u32; 0x100], vec![0u32; 0x100]);
        let mut code = vec![0u32; 2 * MAX_CODE];
        // SAFETY: a plain structure, whose pointers are to as much as the driver fills: 512
        // GPRs, 256 TRAM registers and 1024 instructions of two words.
        let mut c: FxCode = unsafe { zeroed() };
        c.gpr_map = gprs.as_mut_ptr();
        c.tram_data_map = data.as_mut_ptr();
        c.tram_addr_map = addr.as_mut_ptr();
        c.code = code.as_mut_ptr();
        unsafe { self.hw.call(FX_CODE_PEEK, &mut c) }?;
        Ok(Image {
            name: text(&c.name),
            gprs: (0..).zip(gprs).collect(),
            tram: data.into_iter().zip(addr).map(|(d, a)| [d, a]).collect(),
            code: code.as_chunks::<2>().0.to_vec(),
        })
    }

    /// Stops the DSP, until [`Dsp::go`]: a program loaded meanwhile does not start by itself.
    fn stop(&self) -> io::Result<()> {
        self.hw.poke(FX_STOP).map(drop)
    }

    /// Lets it run what is in it. To be asked only when that is known to be whole.
    fn go(&self) -> io::Result<()> {
        self.hw.poke(FX_CONTINUE).map(drop)
    }

    /// Loads a program, removing and adding a control with it. One that fails may have loaded
    /// half of it: the DSP is then stopped, and must stay so until something whole is in it.
    fn poke(&self, p: &Image, del: Option<ElemId>, add: Option<FxControl>) -> io::Result<()> {
        let mut gprs = vec![0u32; 0x200];
        let mut data: Vec<u32> = p.tram.iter().map(|t| t[0]).collect();
        let mut addr: Vec<u32> = p.tram.iter().map(|t| t[1]).collect();
        let mut code: Vec<u32> = p.code.concat();
        assert!(data.len() == 0x100 && code.len() == 2 * MAX_CODE);
        // SAFETY: a plain structure, whose pointers are to as much as the driver reads.
        let mut c: FxCode = unsafe { zeroed() };
        let n = p.name.len().min(127);
        c.name[..n].copy_from_slice(&p.name.as_bytes()[..n]);
        for &(g, v) in &p.gprs {
            gprs[usize::from(g)] = v;
            set(&mut c.gpr_valid, usize::from(g));
        }
        c.tram_valid = [c_ulong::MAX; _];
        c.code_valid = [c_ulong::MAX; _];
        c.gpr_map = gprs.as_mut_ptr();
        c.tram_data_map = data.as_mut_ptr();
        c.tram_addr_map = addr.as_mut_ptr();
        c.code = code.as_mut_ptr();
        let (mut del, mut add) = (del, add);
        if let Some(id) = &mut del {
            c.gpr_del_control_count = 1;
            c.gpr_del_controls = id;
        }
        if let Some(ctl) = &mut add {
            c.gpr_add_control_count = 1;
            c.gpr_add_controls = ctl;
        }
        // SAFETY: as above; all of it outlives the call.
        unsafe { self.hw.call(FX_CODE_POKE, &mut c) }.map(drop)
    }

    /// Whether a stopped DSP holds just this, read back from the card itself: the name, the
    /// whole program, where every delay line points and which way it goes, and our own GPRs.
    /// (The driver's, under them, are its mixer's to move. The delay lines' data is sound.)
    fn holds(&self, want: &Image) -> io::Result<()> {
        let got = self.peek()?;
        let wrong = |what: String| Err(io::Error::other(format!("the DSP read back {what}")));
        if got.name != want.name {
            return wrong(format!("as {:?}, not {:?}", got.name, want.name));
        }
        if let Some(i) = (0..MAX_CODE).find(|&i| got.code[i] != want.code[i]) {
            return wrong(format!("another instruction {i}: {:x?}", got.code[i]));
        }
        if let Some(i) = (0..0x100).find(|&i| got.tram[i][1] != want.tram[i][1]) {
            return wrong(format!("another delay line {i}: {:x}", got.tram[i][1]));
        }
        let ours = |g: &&(u16, u32)| g.0 >= FIRST_GPR;
        match want.gprs.iter().filter(ours).find(|g| got.gpr(g.0) != g.1) {
            Some(&(g, _)) => wrong(format!("another GPR {g:#x}: {:x}", got.gpr(g))),
            None => Ok(()),
        }
    }
}

/// The name of the program the driver itself loads.
const STOCK: &str = "Audigy DSP code for ALSA";

/// Whether this is the driver's own program, on any Audigy: its name (which a tool that changed
/// the program may have left as it was), the two instructions it begins with, and none of what it
/// never has: delay memory, GPRs where ours will be, a program to the very end.
fn is_stock(p: &Image) -> bool {
    let begins = |i: u16| {
        // `playback[i] = 0 + gpr * FXBUS_PCM_LEFT_FRONT` or `_RIGHT_FRONT`.
        let [w0, w1] = p.code[usize::from(i)];
        let bus = 8 + u32::from(i);
        let gpr = u32::from(reg::GPR)..u32::from(reg::GPR + FIRST_GPR);
        w0 & 0x7ff == bus
            && gpr.contains(&(w0 >> 12))
            && w1 == encode(op::MACS1, reg::GPR + i, reg::ZERO, 0, 0)[1]
    };
    let allowed = |w: &[u32; 2]| {
        [w[0] >> 12, w[0], w[1] >> 12, w[1]].into_iter().all(|r| {
            let r = (r & 0x7ff) as u16;
            !(reg::ITRAM_DATA..reg::GPR).contains(&r) && r < reg::GPR + FIRST_GPR
        })
    };
    p.name == STOCK
        && p.code.len() == MAX_CODE
        && begins(0)
        && begins(1)
        && p.code.iter().all(allowed)
        && p.code[MAX_CODE - 1] == NOP
        && p.tram.iter().all(|t| t[1] == 0)
}

/// Whether the driver's own program holds the digital front's right side back by a sample, as it
/// does for the cards that play the left one late. (On those it gives the output a GPR and
/// nothing else; on others, the sum of two.)
fn right_is_late(stock: &Image) -> bool {
    let to = encode(op::ACC3, reg::EXTOUT + reg::OUT_FRONT + 1, 0, 0, 0)[1];
    stock.code.iter().any(|w| {
        w[0] == encode(0, 0, 0, reg::ZERO, reg::ZERO)[0]
            && w[1] & !0x7ff == to
            && w[1] & 0x7ff >= u32::from(reg::GPR)
    })
}

/// The mixer control a song's settings go through.
fn live_id() -> ElemId {
    ElemId::new(ElemId::MIXER, "RT93 Effects", 0, 0)
}

fn live_control(p: &Patch, s: &Settings) -> FxControl {
    let mut c = FxControl {
        id: live_id(),
        vcount: LIVE as u32,
        count: LIVE as u32,
        gpr: [0; 32],
        value: [0; 32],
        min: i32::MIN,
        max: i32::MAX,
        // The numbers go in the GPRs as they are.
        translation: 0,
        tlv: std::ptr::null(),
    };
    c.gpr[..LIVE].copy_from_slice(&p.live);
    c.value[..LIVE].copy_from_slice(&p.live_values(s));
    c
}

/// What a card's DSP ran before, kept in a file too, so a program that was killed can be
/// cleaned up after (`rt93-p3 fx-restore`).
#[derive(Clone, Debug, PartialEq)]
struct Before {
    /// Whose it was: [`Found::id`].
    card: String,
    image: Image,
    external: u32,
}

const MAGIC: &[u8; 8] = b"RT93FX2\n";

/// FNV-1a, against a file cut short or changed by accident.
fn checksum(b: &[u8]) -> u32 {
    b.iter().fold(0x811c_9dc5, |h, b| {
        (h ^ u32::from(*b)).wrapping_mul(0x0100_0193)
    })
}

impl Before {
    fn bytes(&self) -> Vec<u8> {
        let mut b = MAGIC.to_vec();
        let mut put = |v: u32| b.extend_from_slice(&v.to_le_bytes());
        put(self.external);
        put(self.card.len() as u32);
        put(self.image.name.len() as u32);
        put(self.image.gprs.len() as u32);
        for &(g, v) in &self.image.gprs {
            put(u32::from(g));
            put(v);
        }
        for w in self.image.tram.iter().chain(&self.image.code).flatten() {
            put(*w);
        }
        b.extend_from_slice(self.card.as_bytes());
        b.extend_from_slice(self.image.name.as_bytes());
        let sum = checksum(&b);
        b.extend_from_slice(&sum.to_le_bytes());
        b
    }

    fn parse(b: &[u8]) -> Option<Before> {
        let (body, sum) = b.split_last_chunk::<4>()?;
        if checksum(body) != u32::from_le_bytes(*sum) {
            return None;
        }
        let (words, _) = body.strip_prefix(MAGIC)?.as_chunks::<4>();
        let mut w = words.iter().map(|w| u32::from_le_bytes(*w));
        let mut word = || w.next();
        let external = word()?;
        let (card, name, n) = (word()? as usize, word()? as usize, word()? as usize);
        if n > 0x200 {
            return None;
        }
        let mut gprs = Vec::new();
        for _ in 0..n {
            gprs.push((word().filter(|g| *g < 0x200)? as u16, word()?));
        }
        let mut pairs = Vec::new();
        for _ in 0..0x100 + MAX_CODE {
            pairs.push([word()?, word()?]);
        }
        let text = body.get(MAGIC.len() + 4 * (4 + 2 * n + 2 * (0x100 + MAX_CODE))..)?;
        let (card, name) = text.split_at_checked(card).filter(|t| t.1.len() == name)?;
        Some(Before {
            card: String::from_utf8(card.to_vec()).ok()?,
            image: Image {
                name: String::from_utf8(name.to_vec()).ok()?,
                gprs,
                code: pairs.split_off(0x100),
                tram: pairs,
            },
            external,
        })
    }

    /// Writes it whole or not at all.
    fn save(&self, path: &Path) -> io::Result<()> {
        let part = beside(path, ".part");
        let _ = std::fs::remove_file(&part);
        let written = || {
            let mut f = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&part)?;
            f.write_all(&self.bytes())?;
            f.sync_all()?;
            std::fs::rename(&part, path)
        };
        written().inspect_err(|_| {
            let _ = std::fs::remove_file(&part);
        })
    }

    /// What `path` keeps for the card `id`, if it keeps anything.
    fn load(path: &Path, id: &str) -> io::Result<Option<Before>> {
        let b = match std::fs::read(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            r => r?,
        };
        let wrong = |what: &str| Err(io::Error::other(format!("{} {what}", path.display())));
        match Before::parse(&b) {
            None => wrong("is damaged"),
            Some(b) if b.card != id => wrong(&format!("is another card's, {:?}", b.card)),
            Some(b) if !is_stock(&b.image) => wrong("does not hold the driver's own program"),
            b => Ok(b),
        }
    }

    /// Puts it back, makes sure, sets it going, and only then forgets it. If any of it fails the
    /// DSP stays stopped, which is silence, and `path` still says what is to go there.
    fn put_back(&self, dsp: &Dsp, path: &Path) -> io::Result<()> {
        dsp.stop()?;
        // Never none, though that is how the driver begins. When it takes the last of it away it
        // also bars the card from fetching any (`HCFG_LOCKTANKCACHE`), which it had not at the
        // start and does not undo, and with that an SB0160 no longer records. The least there can
        // be is 16 KB, and nothing uses it.
        let mut external = self.external.max(fx8010::PROBE_ETRAM as u32);
        if dsp.set_external(external).is_err() {
            external = self.external;
            dsp.set_external(external)
                .map_err(doing("its delay memory"))?;
        }
        // The driver's own controls went on working the GPRs under ours, so those are as they
        // should be, and only ours are put back.
        let mut image = self.image.clone();
        image.gprs.retain(|(g, _)| *g >= FIRST_GPR);
        match dsp.poke(&image, Some(live_id()), None) {
            // There is no control of ours to remove: it never got as far, or that is done.
            Err(e) if matches!(e.raw_os_error(), Some(ENOENT | EINVAL)) => {
                dsp.poke(&image, None, None)
            }
            r => r,
        }?;
        dsp.holds(&image)?;
        let there = dsp.external()?;
        if there != external {
            return Err(io::Error::other(format!(
                "{there} samples of delay memory, not {external}"
            )));
        }
        dsp.go()?;
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => {
                Err(doing(&path.display().to_string())(e))
            }
            _ => Ok(()),
        }
    }
}

/// `path` with something added to its name.
fn beside(path: &Path, what: &str) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(what);
    p.into()
}

/// A card's DSP for this process alone, until dropped (or killed: the kernel then lets go of it).
/// The file stays, since one that is removed could be locked twice under one name.
struct Lock {
    _file: File,
}

impl Lock {
    fn take(state: &Path, card: u32) -> io::Result<Lock> {
        const O_NOFOLLOW: i32 = 0x2_0000;
        let path = beside(state, &format!("-card{card}.lock"));
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(O_NOFOLLOW)
            .open(&path)
            .map_err(doing(&path.display().to_string()))?;
        match file.try_lock() {
            Ok(()) => Ok(Lock { _file: file }),
            Err(TryLockError::WouldBlock) => Err(io::Error::new(
                io::ErrorKind::ResourceBusy,
                format!("another rt93 has the DSP of card {card}"),
            )),
            Err(TryLockError::Error(e)) => Err(doing(&path.display().to_string())(e)),
        }
    }
}

/// Where a card's [`Before`] is kept.
fn kept(state: &Path, card: u32) -> PathBuf {
    beside(state, &format!("-card{card}"))
}

/// A card there is.
#[derive(Clone, Debug)]
pub struct Found {
    pub card: u32,
    pub name: String,
    /// Which one it is, with its serial number and where on the bus: cards change numbers.
    pub id: String,
}

/// The first Audigy among the cards: an EMU10K2 on its own board. (An E-MU's DSP has other
/// outputs, and a Live!'s is another DSP.)
pub fn find(kernel: &Arc<dyn Kernel>) -> Option<Found> {
    cards(kernel).into_iter().find_map(|(card, info)| {
        let name = text(&info.name);
        (text(&info.driver).starts_with("Audigy") && !name.contains("E-MU")).then(|| Found {
            card,
            id: format!("{card}|{}|{}", text(&info.id), text(&info.longname)),
            name,
        })
    })
}

/// The card with our effects in it, until closed.
pub struct Effects {
    dsp: Dsp,
    ctl: Fd,
    patch: Patch,
    live: Live,
    clock: Instant,
    /// What to put back, and the file that keeps it. Nothing once that is done, or has failed.
    before: Option<(Before, PathBuf)>,
    /// Let go of last.
    _lock: Lock,
}

impl Effects {
    fn load(
        kernel: &Arc<dyn Kernel>,
        found: &Found,
        lock: Lock,
        state: &Path,
        first: &Settings,
    ) -> io::Result<Effects> {
        let dsp = Dsp::open(kernel, found.card).map_err(doing("the DSP"))?;
        let ctl = Fd::open(kernel, &format!("/dev/snd/controlC{}", found.card))?;
        let path = kept(state, found.card);
        let image = dsp.peek().map_err(doing("reading the DSP's program"))?;
        let left = Before::load(&path, &found.id);
        // The file is there from before the first change to the DSP until after the last, so while
        // it is, the DSP is a run's that never cleaned up, whatever half of which is in it. Under
        // a name that is neither ours nor the driver's someone has loaded their own since.
        let known = image.name == fx8010::NAME || image.name == STOCK;
        let (before, fresh) = if is_stock(&image) {
            let mut external = dsp.external()?;
            if let Ok(Some(left)) = &left {
                external = left.external;
            }
            let card = found.id.clone();
            let before = Before {
                card,
                image,
                external,
            };
            before
                .save(&path)
                .map_err(doing("keeping the DSP's own program"))?;
            (before, !matches!(left, Ok(Some(_))))
        } else {
            match left {
                Ok(Some(left)) if known => (left, false),
                left => {
                    let why = match left {
                        Err(e) if known => format!(" ({e})"),
                        _ => String::new(),
                    };
                    return Err(io::Error::other(format!(
                        "the DSP runs {:?}, which is not the driver's own program, and is left \
                         alone{why}: to have the effects, reload snd-emu10k1",
                        image.name
                    )));
                }
            }
        };
        if let Err(e) = dsp.stop() {
            // Not allowed to, most likely; and nothing is changed yet.
            if fresh {
                let _ = std::fs::remove_file(&path);
            }
            return Err(doing("stopping the DSP")(e));
        }
        let late = right_is_late(&before.image) || found.name.contains("SB0160");
        match Effects::patch(&dsp, late, first) {
            Ok(patch) => Ok(Effects {
                live: Live::new(&patch, first),
                dsp,
                ctl,
                patch,
                clock: Instant::now(),
                before: Some((before, path)),
                _lock: lock,
            }),
            Err(e) => Err(match before.put_back(&dsp, &path) {
                Ok(()) => e,
                Err(e2) => io::Error::new(e.kind(), format!("{e}; and {}", not_put_back(&e2))),
            }),
        }
    }

    /// Finds out about a stopped DSP and gives it the effects.
    fn patch(dsp: &Dsp, late: bool, first: &Settings) -> io::Result<Patch> {
        let memory = |n: usize| dsp.set_external(n as u32);
        // From nothing each time, so that it is given empty.
        memory(0)?;
        memory(fx8010::PROBE_ETRAM).map_err(doing("delay memory"))?;
        let probe = fx8010::probe();
        dsp.poke(&probe, None, None)
            .map_err(doing("loading the DSP"))?;
        dsp.holds(&probe)?;
        dsp.go()?;
        std::thread::sleep(fx8010::PROBE_TIME);
        let mut tries = 0;
        loop {
            if let Some(found) = fx8010::probed(&dsp.peek()?) {
                found.map_err(io::Error::other)?;
                break;
            }
            tries += 1;
            if tries > 20 {
                return Err(io::Error::other("the DSP does not run what it is given"));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        dsp.stop()?;
        memory(0)?;
        let mut got = Err(io::Error::from_raw_os_error(ENOMEM));
        for n in fx8010::ETRAMS {
            got = memory(n).map(|()| n);
            if got.is_ok() {
                break;
            }
        }
        let mut patch = Patch::new(got.map_err(doing("delay memory"))?, late);
        patch.begin(first);
        let image = patch.image();
        dsp.poke(&image, None, Some(live_control(&patch, first)))
            .map_err(doing("loading the effects"))?;
        dsp.holds(&image)?;
        dsp.go()?;
        Ok(patch)
    }

    pub fn patch_info(&self) -> &Patch {
        &self.patch
    }

    /// Gives the running program a song's settings. To be called every period, whether or not
    /// they changed: a change of reverbs takes a few ([`Live`]).
    pub fn set(&mut self, s: Settings) -> io::Result<()> {
        match self.live.next(&self.patch, &s, self.clock.elapsed()) {
            Some(v) => write_control(&self.ctl, live_id(), &v),
            None => Ok(()),
        }
    }

    /// Puts back what the DSP ran, and says so if it could not. Once.
    fn put_back(&mut self) -> io::Result<()> {
        match self.before.take() {
            Some((before, path)) => before
                .put_back(&self.dsp, &path)
                .map_err(|e| io::Error::new(e.kind(), not_put_back(&e))),
            None => Ok(()),
        }
    }

    /// Sends a stream's two sides to two of the DSP's buses, and nowhere else.
    fn route(&self, stream: u32, buses: [u8; 2]) -> io::Result<()> {
        // Rows of eight sends: for a mono voice, the left, the right. A voice must not send
        // twice to one bus, so the silent sends have others.
        let mut routing = [0i32; 24];
        let mut volume = [0i32; 24];
        for row in 0..3 {
            let bus = i32::from(buses[usize::from(row == 2)]);
            for send in 0..8 {
                routing[row * 8 + send] = if send == 0 { bus } else { 0x30 + send as i32 };
            }
            volume[row * 8] = 255;
        }
        let id = |name| ElemId::new(ElemId::PCM, name, 0, stream);
        write_control(&self.ctl, id("EMU10K1 PCM Send Volume"), &[0; 24])?;
        write_control(&self.ctl, id("EMU10K1 PCM Send Routing"), &routing)?;
        write_control(&self.ctl, id("EMU10K1 PCM Send Volume"), &volume)
    }
}

impl Drop for Effects {
    fn drop(&mut self) {
        if let Err(e) = self.put_back() {
            let _ = writeln!(io::stderr(), "{e}");
        }
    }
}

fn not_put_back(e: &io::Error) -> String {
    format!(
        "the DSP's own program was not put back ({e}): the DSP is stopped, until `rt93-p3 \
         fx-restore` or a reload of snd-emu10k1"
    )
}

/// Where what the DSP ran before is kept while ours runs, and who has it: `-card0` and
/// `-card0.lock` come after this. Only root can load a program, and only root can write here.
pub fn state_file() -> PathBuf {
    "/run/rt93-fx8010".into()
}

/// The four streams and the effects they go to. The streams are closed first.
pub struct Audigy {
    pub bank: Bank,
    pub effects: Effects,
    pub name: String,
}

/// 10.7 ms a period and four of them, or three to spare a loaded machine.
pub const SHAPES: &[(usize, usize)] = &[(512, 4), (1024, 4), (1024, 2), (2048, 2)];

impl Audigy {
    /// Takes the card, with its effects set to `first`.
    pub fn open(kernel: &Arc<dyn Kernel>, state: &Path, first: &Settings) -> io::Result<Audigy> {
        let found =
            find(kernel).ok_or_else(|| io::Error::other("no Audigy among the sound cards"))?;
        // Before a look at what its DSP runs: that is only true while nobody else changes it.
        let lock = Lock::take(state, found.card)?;
        let path = format!("/dev/snd/pcmC{}D0p", found.card);
        let pcms = (0..4)
            .map(|_| Pcm::open(kernel, &path, 48_000, SHAPES))
            .collect::<io::Result<Vec<_>>>()
            .map_err(doing(&path))?;
        let mut effects = Effects::load(kernel, &found, lock, state, first)?;
        match Audigy::streams(&effects, pcms) {
            Ok(bank) => Ok(Audigy {
                bank,
                effects,
                name: found.name,
            }),
            Err(e) => Err(match effects.put_back() {
                Ok(()) => e,
                Err(e2) => io::Error::new(e.kind(), format!("{e}; and {e2}")),
            }),
        }
    }

    /// Sends the four streams to the effects' buses and ties them together.
    fn streams(effects: &Effects, pcms: Vec<Pcm>) -> io::Result<Bank> {
        for (i, p) in (0..).zip(&pcms) {
            let bus = FIRST_BUS + 2 * i;
            effects
                .route(p.subdevice, [bus, bus + 1])
                .map_err(doing("sending the streams to the effects"))?;
            // The voices take their sends when they are prepared.
            p.prepare()?;
        }
        Bank::new(pcms)
    }

    /// Stops the streams and puts back what the DSP ran, and says if it could not. (Dropped, it
    /// does the same and can only complain.)
    pub fn close(self) -> io::Result<()> {
        let Audigy {
            bank, mut effects, ..
        } = self;
        drop(bank);
        effects.put_back()
    }
}

/// The driver brings an Audigy up with its master volume at nothing, which `alsa-sw` would play
/// into in silence. Turned up for as long as this lives; one that is up is left alone. (With
/// `audigy-fx` the driver's volumes are not in the way.)
pub struct Master {
    ctl: Fd,
    /// What it was turned up to, as the driver then had it. Nothing once it is put back.
    up: Option<i32>,
}

impl Master {
    fn id() -> ElemId {
        ElemId::new(ElemId::MIXER, "Master Playback Volume", 0, 0)
    }

    /// Nothing if it was up.
    pub fn raise(kernel: &Arc<dyn Kernel>, card: u32) -> io::Result<Option<Master>> {
        let ctl = Fd::open(kernel, &format!("/dev/snd/controlC{card}"))?;
        if read_control(&ctl, Master::id())? != 0 {
            return Ok(None);
        }
        write_control(&ctl, Master::id(), &[100])?;
        let mut m = Master { ctl, up: Some(100) };
        m.up = Some(read_control(&m.ctl, Master::id())?);
        Ok(Some(m))
    }

    /// Turns it down again, unless someone has turned it since: then it is theirs.
    pub fn put_back(&mut self) -> io::Result<()> {
        if let Some(up) = self.up.take()
            && read_control(&self.ctl, Master::id())? == up
        {
            write_control(&self.ctl, Master::id(), &[0])?;
        }
        Ok(())
    }
}

impl Drop for Master {
    fn drop(&mut self) {
        if let Err(e) = self.put_back() {
            let _ = writeln!(io::stderr(), "the master volume was not put back: {e}");
        }
    }
}

/// Cleans up after a run that was killed: puts back what it kept of the DSP. Says whether there
/// was anything to.
pub fn restore(kernel: &Arc<dyn Kernel>, state: &Path) -> io::Result<bool> {
    let Some(found) = find(kernel) else {
        return Err(io::Error::other("no Audigy among the sound cards"));
    };
    let _lock = Lock::take(state, found.card)?;
    let path = kept(state, found.card);
    let dsp = Dsp::open(kernel, found.card)?;
    let name = dsp.peek()?.name;
    match Before::load(&path, &found.id)? {
        Some(before) if name == fx8010::NAME || name == STOCK => {
            before.put_back(&dsp, &path)?;
            Ok(true)
        }
        Some(_) => Err(io::Error::other(format!(
            "the DSP now runs {name:?}, which is not ours to replace; {} is out of date",
            path.display()
        ))),
        None if name == fx8010::NAME => Err(io::Error::other(format!(
            "the DSP has a stale {name:?}, and there is no {} to say what was there before: \
             reload snd-emu10k1",
            path.display()
        ))),
        None => Ok(false),
    }
}

/// A kernel with an Audigy in it, whose DSP is [`fx8010::Machine`]: it takes the same requests
/// with the same structures, checks them as the driver does, and can be listened to. It also does
/// not forgive what would make a real one howl: a program half loaded that is set going, or delay
/// memory taken from under one that runs.
#[cfg(test)]
pub(crate) mod mock {
    use super::*;
    use crate::alsa_raw::*;
    use crate::fx8010::Machine;
    use std::collections::HashMap;
    use std::ffi::{c_long, c_void};
    use std::sync::Mutex;

    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Dev {
        Ctl,
        Hw,
        Capture,
        Pcm(usize),
    }

    #[derive(Default, Clone)]
    pub struct Stream {
        pub open: bool,
        pub routing: [i32; 24],
        pub volume: [i32; 24],
        /// Routing and volume as they were when it was prepared.
        pub sends: ([i32; 24], [i32; 24]),
        pub data: Vec<i16>,
        pub shape: (usize, usize),
        pub running: bool,
        pub linked: bool,
    }

    pub struct State {
        fds: HashMap<i32, Dev>,
        next: i32,
        pub image: Image,
        pub external: u32,
        /// It may not fetch from it, and so does not record either.
        pub locked: bool,
        /// The control's GPRs.
        pub control: Option<Vec<u16>>,
        pub streams: Vec<Stream>,
        /// Underruns to have.
        pub xruns: u32,
        pub starts: u32,
        shift: u32,
        dsp: Machine,
        /// Told to stop, for every program until it is told to go on.
        stop: bool,
        /// Not running.
        pub stopped: bool,
        /// A program was loaded half.
        torn: bool,
        tlv: bool,
        /// How many programs from now one fails half way, and as what.
        pub fail: Option<(u32, i32)>,
        pub master: i32,
        /// What a write says it wrote, whatever it did.
        pub wrote: Option<c_long>,
    }

    pub struct Card {
        pub s: Mutex<State>,
        pub driver: &'static str,
        /// No program may be loaded.
        pub refuse: bool,
        /// The most external delay memory there is, samples.
        pub most: u32,
        /// Its internal and external delay memory do nothing.
        pub dead: [bool; 2],
    }

    /// What the driver itself loads into an SB0160 (the file says how that was got).
    pub fn stock() -> Image {
        program(include_str!("../tests/data/sb0160-stock.txt"))
    }

    pub fn program(words: &str) -> Image {
        let hex = |s: &str| u32::from_str_radix(s, 16).unwrap();
        let mut p = Image {
            name: STOCK.into(),
            gprs: (0..0x200).map(|g| (g, 0)).collect(),
            tram: vec![[0; 2]; 256],
            code: Vec::new(),
        };
        for l in words.lines().filter(|l| !l.starts_with('#')) {
            let w: Vec<&str> = l.split(' ').collect();
            match w[..] {
                ["g", g, v] => p.gprs[hex(g) as usize].1 = hex(v),
                [a, b] => p.code.push([hex(a), hex(b)]),
                _ => panic!("{l}"),
            }
        }
        p.code.resize(MAX_CODE, NOP);
        p
    }

    impl State {
        fn ours(&self) -> bool {
            self.image.name == fx8010::NAME
        }

        /// The driver's mixer, or someone, sets a GPR.
        pub fn turn(&mut self, gpr: u16, v: u32) {
            self.image.gprs[usize::from(gpr)].1 = v;
            self.dsp.poke(gpr, v as i32);
        }
    }

    impl Card {
        /// With another program in it than the driver's.
        pub fn with(image: Image) -> Arc<Card> {
            let card = Card::new(11);
            {
                let s = &mut *card.s.lock().unwrap();
                s.dsp = Machine::load(&image, 11, 0);
                s.image = image;
            }
            card
        }

        pub fn new(shift: u32) -> Arc<Card> {
            Arc::new(Card {
                s: Mutex::new(State {
                    fds: HashMap::new(),
                    next: 3,
                    dsp: Machine::load(&stock(), shift, 0),
                    image: stock(),
                    external: 0,
                    locked: false,
                    control: None,
                    streams: vec![Stream::default(); 32],
                    xruns: 0,
                    starts: 0,
                    shift,
                    stop: false,
                    stopped: false,
                    torn: false,
                    tlv: false,
                    fail: None,
                    master: 0,
                    wrote: None,
                }),
                driver: "Audigy",
                refuse: false,
                most: 1 << 20,
                dead: [false; 2],
            })
        }

        pub fn open_devices(&self) -> usize {
            self.s.lock().unwrap().fds.len()
        }

        /// What comes out of the front while the streams play what they were given.
        pub fn listen(&self) -> Vec<(f32, f32)> {
            let s = &mut *self.s.lock().unwrap();
            let mut m = Machine::load(&s.image, s.shift, s.external as usize);
            // The program was up and running well before the first buffer was full.
            for _ in 0..10_000 {
                m.step();
            }
            // As far as all have been given: a player may be in the middle of a period.
            let given = s.streams.iter().map(|s| s.data.len() / 2);
            let n = given.filter(|n| *n > 0).min().unwrap();
            (0..n)
                .map(|i| {
                    let mut buses = [0i64; 64];
                    for st in s.streams.iter().filter(|s| !s.data.is_empty()) {
                        for side in 0..2 {
                            let x = i64::from(st.data[2 * i + side]) << 15;
                            for k in 8 * (side + 1)..8 * (side + 2) {
                                let v = i64::from(st.sends.1[k]);
                                buses[st.sends.0[k] as usize] += x * v / 255;
                            }
                        }
                    }
                    for (b, x) in (0..).zip(buses) {
                        m.bus(b, x.clamp(-1 << 31, (1 << 31) - 1) as i32);
                    }
                    m.step();
                    let f = |o| m.output(fx8010::reg::OUT_AFRONT + o) as f32 / 2_147_483_648.0;
                    (f(0), f(1))
                })
                .collect()
        }
    }

    fn err(n: i32) -> io::Error {
        io::Error::from_raw_os_error(n)
    }

    const EPERM: i32 = 1;
    const ENOTTY: i32 = 25;

    impl Kernel for Card {
        fn open(&self, path: &str) -> io::Result<i32> {
            let s = &mut *self.s.lock().unwrap();
            let dev = match path {
                // A capture stream, which nobody here should want.
                "/dev/snd/pcmC1D0c" => Dev::Capture,
                "/dev/snd/controlC1" => Dev::Ctl,
                "/dev/snd/hwC1D0" => Dev::Hw,
                "/dev/snd/pcmC1D0p" => {
                    let i = s.streams.iter().position(|s| !s.open).ok_or(err(EAGAIN))?;
                    // The driver's own sends, on every open.
                    let mut st = Stream {
                        open: true,
                        ..Stream::default()
                    };
                    for k in 0..24 {
                        st.routing[k] = k as i32 % 8;
                    }
                    st.volume[0] = 255;
                    st.volume[1] = 255;
                    st.volume[8] = 255;
                    st.volume[17] = 255;
                    s.streams[i] = st;
                    Dev::Pcm(i)
                }
                _ => return Err(err(ENOENT)),
            };
            s.next += 1;
            s.fds.insert(s.next, dev);
            Ok(s.next)
        }

        fn close(&self, fd: i32) {
            let s = &mut *self.s.lock().unwrap();
            if let Some(Dev::Pcm(i)) = s.fds.remove(&fd) {
                s.streams[i].open = false;
                s.streams[i].running = false;
            }
        }

        unsafe fn ioctl(&self, fd: i32, request: u32, arg: *mut c_void) -> io::Result<i32> {
            let s = &mut *self.s.lock().unwrap();
            let dev = *s.fds.get(&fd).ok_or(err(9))?;
            // SAFETY: each request's own structure, as the kernel would copy it.
            unsafe {
                match (dev, request) {
                    (Dev::Ctl, CTL_CARD_INFO) => {
                        let c = &mut *arg.cast::<CardInfo>();
                        c.driver[..self.driver.len()].copy_from_slice(self.driver.as_bytes());
                        c.name[..11].copy_from_slice(b"A test card");
                        c.longname[..14].copy_from_slice(b"serial 0x12345");
                    }
                    (Dev::Ctl, CTL_ELEM_WRITE) => {
                        let v = &*arg.cast::<ElemValue>();
                        let x = |i: usize| v.value.integer[i] as i32;
                        match text(&v.id.name).as_str() {
                            "RT93 Effects" if v.id.iface == ElemId::MIXER => {
                                let gprs = s.control.clone().ok_or(err(ENOENT))?;
                                for (i, g) in gprs.into_iter().enumerate() {
                                    s.dsp.poke(g, x(i));
                                    s.image.gprs[usize::from(g)].1 = x(i) as u32;
                                }
                            }
                            "Master Playback Volume" if v.id.iface == ElemId::MIXER => {
                                s.master = x(0);
                            }
                            name if v.id.iface == ElemId::PCM && v.id.device == 0 => {
                                let st = s.streams.get_mut(v.id.index as usize);
                                let st = st.filter(|s| s.open).ok_or(err(EPERM))?;
                                let (to, max) = match name {
                                    "EMU10K1 PCM Send Routing" => (&mut st.routing, 0x3f),
                                    "EMU10K1 PCM Send Volume" => (&mut st.volume, 255),
                                    _ => return Err(err(ENOENT)),
                                };
                                for (i, to) in to.iter_mut().enumerate() {
                                    if !(0..=max).contains(&x(i)) {
                                        return Err(err(EINVAL));
                                    }
                                    *to = x(i);
                                }
                            }
                            _ => return Err(err(ENOENT)),
                        }
                    }
                    (Dev::Ctl, CTL_ELEM_READ) => {
                        let v = &mut *arg.cast::<ElemValue>();
                        match text(&v.id.name).as_str() {
                            "Master Playback Volume" => v.value.integer[0] = s.master.into(),
                            _ => return Err(err(ENOENT)),
                        }
                    }
                    (Dev::Hw, FX_STOP | FX_CONTINUE | FX_TRAM_SETUP | FX_CODE_POKE)
                        if self.refuse =>
                    {
                        return Err(err(EPERM));
                    }
                    (Dev::Hw, FX_PVERSION) => {
                        s.tlv = true;
                        *arg.cast::<i32>() = 0x1_0001;
                    }
                    (Dev::Hw, FX_INFO) => {
                        (*arg.cast::<FxInfo>()).external_tram_size = s.external;
                    }
                    (Dev::Hw, FX_TRAM_SETUP) => {
                        let n = *arg.cast::<u32>();
                        let used = s.image.tram.iter().any(|t| t[1] != 0);
                        assert!(s.stopped || !used, "a running program's memory is taken");
                        let to = match n {
                            0 => 0,
                            n => n.next_power_of_two().max(8192),
                        };
                        if to != s.external {
                            (s.external, s.locked) = (0, true);
                            if n > self.most {
                                return Err(err(ENOMEM));
                            }
                            (s.external, s.locked) = (to, to == 0);
                        }
                    }
                    (Dev::Hw, FX_STOP) => (s.stop, s.stopped) = (true, true),
                    (Dev::Hw, FX_CONTINUE) => {
                        assert!(!s.torn, "half a program is set going");
                        (s.stop, s.stopped) = (false, false);
                    }
                    (Dev::Hw, FX_CODE_PEEK) => {
                        // It has been running all the while. (The driver's own has instructions
                        // that ours does not, and the machine does not know.)
                        for _ in 0..if s.stopped || !s.ours() { 0 } else { 20_000 } {
                            s.dsp.step();
                        }
                        let c = &mut *arg.cast::<FxCode>();
                        c.name[..s.image.name.len()].copy_from_slice(s.image.name.as_bytes());
                        for g in 0..0x200 {
                            c.gpr_map.add(usize::from(g)).write(s.dsp.gpr(g) as u32);
                        }
                        for (i, [d, a]) in s.image.tram.iter().enumerate() {
                            c.tram_data_map.add(i).write(*d);
                            c.tram_addr_map
                                .add(i)
                                .write((a & !0xf_ffff) | (s.dsp.address(i) & 0xf_ffff));
                        }
                        for (i, w) in s.image.code.iter().flatten().enumerate() {
                            c.code.add(i).write(*w);
                        }
                    }
                    (Dev::Hw, FX_CODE_POKE) => {
                        assert!(s.tlv, "controls would be read in their old layout");
                        let c = &*arg.cast::<FxCode>();
                        if c.gpr_del_control_count > 0 {
                            assert_eq!(*c.gpr_del_controls, live_id());
                            s.control.take().ok_or(err(ENOENT))?;
                        }
                        let on = |b: &[c_ulong], i: usize| b[i / LONG] >> (i % LONG) & 1 == 1;
                        s.image.name = text(&c.name);
                        for g in 0..0x200 {
                            if on(&c.gpr_valid, g) {
                                s.image.gprs[g].1 = *c.gpr_map.add(g);
                            }
                        }
                        for i in 0..0x100 {
                            if on(&c.tram_valid, i) {
                                s.image.tram[i] =
                                    [*c.tram_data_map.add(i), *c.tram_addr_map.add(i)];
                            }
                        }
                        let fails = match &mut s.fail {
                            Some((0, e)) => Some(*e),
                            Some((n, _)) => {
                                *n -= 1;
                                None
                            }
                            None => None,
                        };
                        if fails.is_some() {
                            s.fail = None;
                        }
                        for i in 0..if fails.is_some() { 50 } else { MAX_CODE } {
                            if on(&c.code_valid, i) {
                                s.image.code[i] = [*c.code.add(2 * i), *c.code.add(2 * i + 1)];
                            }
                        }
                        (s.torn, s.stopped) = (fails.is_some(), fails.is_some() || s.stop);
                        if let Some(e) = fails {
                            return Err(err(e));
                        }
                        if c.gpr_add_control_count > 0 {
                            let g = &*c.gpr_add_controls;
                            assert_eq!((g.id, g.vcount, g.translation), (live_id(), g.count, 0));
                            let n = g.count as usize;
                            for i in 0..n {
                                s.image.gprs[usize::from(g.gpr[i])].1 = g.value[i] as u32;
                            }
                            s.control = Some(g.gpr[..n].to_vec());
                        }
                        s.dsp = Machine::load(&s.image, s.shift, s.external as usize);
                        s.dsp.dead = self.dead;
                    }
                    (Dev::Capture, PCM_INFO) => (*arg.cast::<PcmInfo>()).stream = 1,
                    (Dev::Pcm(i), PCM_INFO) => {
                        (*arg.cast::<PcmInfo>()).subdevice = i as u32;
                    }
                    (Dev::Pcm(i), PCM_HW_PARAMS) => {
                        let p = &*arg.cast::<HwParams>();
                        let v = |k: usize| p.intervals[k].min;
                        if p.masks[0][0] != 1 << 3 || p.masks[1][0] != 1 << 2 || v(2) != 2 {
                            return Err(err(EINVAL));
                        }
                        assert_eq!((v(3), v(9)), (48_000, v(5) * v(7)));
                        s.streams[i].shape = (v(5) as usize, v(7) as usize);
                    }
                    (Dev::Pcm(_), PCM_SW_PARAMS) => {
                        let p = &*arg.cast::<SwParams>();
                        assert!(p.avail_min > 0 && p.start_threshold as c_long > 1 << 24);
                    }
                    (Dev::Pcm(i), PCM_PREPARE) => {
                        let linked = s.streams[i].linked;
                        for (k, st) in s.streams.iter_mut().enumerate() {
                            if k == i || (linked && st.linked) {
                                assert!(!st.running);
                                st.sends = (st.routing, st.volume);
                            }
                        }
                    }
                    (Dev::Pcm(i), PCM_LINK) => {
                        let Dev::Pcm(k) = s.fds[&(arg as usize as i32)] else {
                            return Err(err(EINVAL));
                        };
                        s.streams[i].linked = true;
                        s.streams[k].linked = true;
                    }
                    (Dev::Pcm(i), PCM_START) => {
                        s.starts += 1;
                        let linked = s.streams[i].linked;
                        for (k, st) in s.streams.iter_mut().enumerate() {
                            st.running |= k == i || (linked && st.linked);
                        }
                    }
                    (Dev::Pcm(i), PCM_DROP) => {
                        let linked = s.streams[i].linked;
                        for (k, st) in s.streams.iter_mut().enumerate() {
                            st.running &= !(k == i || (linked && st.linked));
                        }
                    }
                    (Dev::Pcm(i), PCM_DELAY) => {
                        *arg.cast::<c_long>() = (s.streams[i].data.len() / 2) as c_long;
                    }
                    (Dev::Pcm(i), PCM_WRITEI) => {
                        if s.streams[i].running && s.xruns > 0 {
                            s.xruns -= 1;
                            return Err(err(EPIPE));
                        }
                        let t = &mut *arg.cast::<Xferi>();
                        if let Some(n) = s.wrote {
                            t.result = n;
                            return Ok(0);
                        }
                        // Half of it, to be asked again for the rest.
                        let n = (t.frames as usize).div_ceil(2);
                        let x = std::slice::from_raw_parts(t.buf.cast::<i16>(), 2 * n);
                        s.streams[i].data.extend_from_slice(x);
                        t.result = n as c_long;
                    }
                    _ => return Err(err(ENOTTY)),
                }
            }
            Ok(0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::mock::{Card, program, stock};
    use super::*;
    use crate::engine::{self, Engine};
    use crate::measure;

    fn state(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("rt93-test-{}-{name}", std::process::id()))
    }

    fn kernel(c: &Arc<Card>) -> Arc<dyn Kernel> {
        c.clone()
    }

    fn open(card: &Arc<Card>, state: &Path) -> io::Result<Audigy> {
        Audigy::open(&kernel(card), state, &Settings::default())
    }

    /// The process dies: its locks go, and nothing else is done.
    fn kill(a: Audigy) {
        a.effects._lock._file.unlock().unwrap();
        std::mem::forget(a);
    }

    /// The driver's program is there, whole and running, and nothing is left of us.
    fn as_it_was(card: &Card, state: &Path) {
        let s = card.s.lock().unwrap();
        assert_eq!(s.image, stock());
        assert!(!s.stopped && s.control.is_none());
        assert!(!s.locked, "it no longer records");
        assert!(s.external == 0 || s.external == 8192, "{}", s.external);
        assert!(!kept(state, 1).exists());
    }

    #[test]
    fn a_song_through_the_card_is_the_song() {
        // From the engine's streams through the driver's requests, the voices' sends and the
        // DSP's own program to the converters, against the same song mixed by the processor.
        // (Max-Q has the chorus and the space, which sway: by the clock of whichever runs them,
        // so there the two are the same sound at another moment of it, and the levels are what
        // must agree. `fx8010` compares each effect in step.)
        let lib = engine::library();
        for (name, least) in [("jane-7", 40.0), ("max-q", 8.0)] {
            let song = lib.songs.iter().position(|s| s.name == name).unwrap();
            let mut e = Engine::new(&lib, 48_000.0, 1);
            e.set_fast(true);
            e.play(song);
            let want = e.render_secs(12.0);
            e.reset_for_render();
            e.play(song);

            let card = Card::new(11);
            let path = state(name);
            let n = SHAPES[0].0;
            let mut out: [Vec<i16>; 4] = std::array::from_fn(|_| vec![0; 2 * n]);
            e.render_sends(&mut out);
            // (With the song's own reverb from the start: the machine's time is not the clock's.)
            let mut a = Audigy::open(&kernel(&card), &path, &e.fx_settings()).unwrap();
            assert_eq!(a.bank.period(), n);
            for i in 0..12 * 48_000 / n {
                if i > 0 {
                    e.render_sends(&mut out);
                }
                a.effects.set(e.fx_settings()).unwrap();
                if i == 0 {
                    assert_eq!(card.s.lock().unwrap().starts, 0);
                }
                a.bank.write(&out).unwrap();
            }
            assert_eq!(card.s.lock().unwrap().starts, 1);
            // The card's limiter looks ahead as far as the engine's own.
            let got: Vec<f32> = card
                .listen()
                .into_iter()
                .flat_map(|(l, r)| [l, r])
                .collect();
            let n = got.len();
            let d = measure::difference(&want[..n], &got);
            println!(
                "{name}: snr {:.1} dB, spectrum {:.1} dB, level {:+.3} dB, peak {:+.3} dB",
                d.snr_db, d.spectral_db, d.rms_db, d.peak_db
            );
            assert!(d.snr_db > least && d.rms_db.abs() < 0.05, "{name}");
            a.close().unwrap();
            as_it_was(&card, &path);
        }
    }

    #[test]
    fn it_puts_everything_back() {
        for (closed, external) in [(false, 16_384), (true, 0)] {
            let card = Card::new(11);
            card.s.lock().unwrap().external = external;
            let path = state(&format!("back{closed}"));
            let a = open(&card, &path).unwrap();
            {
                let mut s = card.s.lock().unwrap();
                assert_eq!(s.image.name, fx8010::NAME);
                assert_eq!(s.external, 262_144);
                assert!(s.control.is_some() && !s.stopped && kept(&path, 1).exists());
                // Someone moves the driver's own volume meanwhile.
                s.turn(3, 1234);
            }
            // Dropped, or closed and asked how it went.
            if closed {
                a.close().unwrap();
            } else {
                drop(a);
            }
            let s = card.s.lock().unwrap();
            let mut want = stock();
            want.gprs[3].1 = 1234;
            assert_eq!(s.image, want);
            assert_eq!((s.external, s.locked), (external.max(8192), false));
            assert!(s.control.is_none() && !s.stopped && !kept(&path, 1).exists());
            drop(s);
            assert_eq!(card.open_devices(), 0);
        }
    }

    #[test]
    fn a_killed_run_is_cleaned_up_after() {
        let card = Card::new(11);
        let path = state("killed");
        kill(open(&card, &path).unwrap());
        assert!(restore(&kernel(&card), &path).unwrap());
        as_it_was(&card, &path);
        assert!(
            !restore(&kernel(&card), &path).unwrap(),
            "nothing left to do"
        );
        // Or by the next run, which must not take the stale program for the card's own.
        let other = Card::new(11);
        kill(open(&other, &path).unwrap());
        drop(open(&other, &path).unwrap());
        as_it_was(&other, &path);
        // With nothing to say what was there, it does not guess.
        kill(open(&other, &path).unwrap());
        std::fs::remove_file(kept(&path, 1)).unwrap();
        let e = open(&other, &path).err().unwrap();
        assert!(e.to_string().contains("not the driver's own"), "{e}");
        assert!(restore(&kernel(&other), &path).is_err());
        assert_eq!(other.s.lock().unwrap().image.name, fx8010::NAME);
    }

    #[test]
    fn one_at_a_time() {
        let card = Card::new(11);
        let path = state("lock");
        let a = open(&card, &path).unwrap();
        let before = card.s.lock().unwrap().image.clone();
        for e in [
            open(&card, &path).err().unwrap(),
            restore(&kernel(&card), &path).unwrap_err(),
        ] {
            assert_eq!(e.kind(), io::ErrorKind::ResourceBusy, "{e}");
        }
        assert_eq!(card.s.lock().unwrap().image, before);
        assert!(kept(&path, 1).exists());
        a.close().unwrap();
        as_it_was(&card, &path);
        open(&card, &path).unwrap().close().unwrap();
    }

    #[test]
    fn what_is_kept_is_whole_and_this_card_s() {
        let path = state("kept");
        let b = Before {
            card: "1|x|y".into(),
            image: stock(),
            external: 8192,
        };
        assert_eq!(Before::parse(&b.bytes()).unwrap(), b);
        assert_eq!(Before::load(&path, "1|x|y").unwrap(), None);
        b.save(&path).unwrap();
        assert!(!beside(&path, ".part").exists());
        assert_eq!(Before::load(&path, "1|x|y").unwrap().unwrap(), b);
        let e = Before::load(&path, "1|x|z").unwrap_err();
        assert!(e.to_string().contains("another card's"), "{e}");
        // Cut short, or a byte of it changed.
        let whole = b.bytes();
        let mut wrong = whole.clone();
        wrong[5000] ^= 4;
        for bad in [&whole[..whole.len() - 9], &wrong, b"", MAGIC] {
            std::fs::write(&path, bad).unwrap();
            let e = Before::load(&path, "1|x|y").unwrap_err();
            assert!(e.to_string().contains("damaged"), "{e}");
        }
        std::fs::remove_file(&path).unwrap();
        // A run finds another card's: it does not put that into this one.
        let card = Card::new(11);
        kill(open(&card, &path).unwrap());
        let other = Before {
            card: "another".into(),
            ..b
        };
        other.save(&kept(&path, 1)).unwrap();
        assert!(open(&card, &path).is_err() && restore(&kernel(&card), &path).is_err());
        assert_eq!(card.s.lock().unwrap().image.name, fx8010::NAME);
        std::fs::remove_file(kept(&path, 1)).unwrap();
    }

    #[test]
    fn a_program_that_loads_half_never_runs() {
        const EFAULT: i32 = 14;
        let path = state("half");
        // The probe, or the effects. (The card's own checks see that neither is set going.)
        for n in 0..2 {
            let card = Card::new(11);
            card.s.lock().unwrap().fail = Some((n, EFAULT));
            let e = open(&card, &path).err().unwrap();
            assert!(!e.to_string().contains("not put back"), "{e}");
            as_it_was(&card, &path);
        }
        // Putting it back fails: said, silent, and still there to be done.
        for refused in [EFAULT, ENOMEM] {
            let card = Card::new(11);
            let a = open(&card, &path).unwrap();
            card.s.lock().unwrap().fail = Some((0, refused));
            let e = a.close().unwrap_err();
            assert!(e.to_string().contains("fx-restore"), "{e}");
            assert!(card.s.lock().unwrap().stopped && kept(&path, 1).exists());
            assert!(restore(&kernel(&card), &path).unwrap());
            as_it_was(&card, &path);
            // Or by the next to play.
            let a = open(&card, &path).unwrap();
            card.s.lock().unwrap().fail = Some((0, refused));
            a.close().unwrap_err();
            open(&card, &path).unwrap().close().unwrap();
            as_it_was(&card, &path);
        }
        // Without its control, which is no reason not to.
        let card = Card::new(11);
        let a = open(&card, &path).unwrap();
        card.s.lock().unwrap().control = None;
        a.close().unwrap();
        as_it_was(&card, &path);
    }

    #[test]
    fn the_driver_s_own_program_is_known() {
        let other = program(include_str!("../tests/data/sb0090-stock.txt"));
        assert!(is_stock(&stock()) && is_stock(&other));
        assert!(right_is_late(&stock()) && !right_is_late(&other));
        assert!(!is_stock(&fx8010::probe()));
        // Under its name but with something of its own.
        let mut lines = stock();
        lines.tram[3][1] = fx8010::TRAM_READ | 77;
        let mut code = stock();
        code.code[300] = encode(op::ACC3, reg::ITRAM_DATA, 0x400, 0xc0, 0xc0);
        let mut begins = stock();
        begins.code[0] = NOP;
        for p in [lines, code, begins] {
            assert!(!is_stock(&p));
        }
    }

    #[test]
    fn what_it_cannot_use_it_leaves_alone() {
        let path = state("refused");
        // A DSP that counts its addresses in another way.
        for shift in [9, 12] {
            let card = Card::new(shift);
            let e = open(&card, &path).err().unwrap();
            assert!(e.to_string().contains("does not give back"), "{e}");
            as_it_was(&card, &path);
        }
        // Delay memory that does not delay.
        for dead in [[true, false], [false, true]] {
            let mut card = Card::new(11);
            Arc::get_mut(&mut card).unwrap().dead = dead;
            let e = open(&card, &path).err().unwrap();
            assert!(e.to_string().contains("does not give back"), "{e}");
            as_it_was(&card, &path);
        }
        // Someone's own program.
        let mut own = stock();
        own.name = "surround by hand".into();
        let card = Card::with(own.clone());
        let e = open(&card, &path).err().unwrap();
        assert!(e.to_string().contains("surround by hand"), "{e}");
        assert!(!restore(&kernel(&card), &path).unwrap());
        assert_eq!(card.s.lock().unwrap().image, own);
        // Even where a run was killed before: theirs is newer.
        let card = Card::new(11);
        kill(open(&card, &path).unwrap());
        card.s.lock().unwrap().image = own.clone();
        assert!(open(&card, &path).is_err() && restore(&kernel(&card), &path).is_err());
        assert_eq!(card.s.lock().unwrap().image, own);
        std::fs::remove_file(kept(&path, 1)).unwrap();
        // Not root.
        let mut card = Card::new(11);
        Arc::get_mut(&mut card).unwrap().refuse = true;
        assert!(open(&card, &path).is_err());
        assert_eq!(card.open_devices(), 0);
        as_it_was(&card, &path);
        // Not an Audigy.
        let mut card = Card::new(11);
        Arc::get_mut(&mut card).unwrap().driver = "EMU10K1";
        assert!(open(&card, &path).is_err());
    }

    #[test]
    fn it_fits_the_card_there_is() {
        let path = state("fits");
        let mut card = Card::new(11);
        Arc::get_mut(&mut card).unwrap().most = 200_000;
        let a = open(&card, &path).unwrap();
        assert_eq!(card.s.lock().unwrap().external, 131_072);
        // An SB0160's digital right side is held back: the one output that is.
        let with = card.s.lock().unwrap().image.code.clone();
        let without = Patch::new(131_072, false);
        assert!(with[..without.code.len()] != without.code[..]);
        assert_eq!(with[..], Patch::new(131_072, true).image().code[..]);
        a.close().unwrap();
        as_it_was(&card, &path);
    }

    #[test]
    fn the_master_volume_is_turned_back_only_if_it_is_still_ours() {
        let card = Card::new(11);
        let now = || card.s.lock().unwrap().master;
        let mut m = Master::raise(&kernel(&card), 1).unwrap().unwrap();
        assert_eq!(now(), 100);
        m.put_back().unwrap();
        assert_eq!(now(), 0);
        let m = Master::raise(&kernel(&card), 1).unwrap().unwrap();
        card.s.lock().unwrap().master = 60;
        drop(m);
        assert_eq!(now(), 60);
        assert!(Master::raise(&kernel(&card), 1).unwrap().is_none());
        assert!(Master::raise(&kernel(&card), 7).is_err());
    }

    #[test]
    fn an_underrun_starts_all_four_again() {
        let card = Card::new(11);
        let mut a = open(&card, &state("xrun")).unwrap();
        let x = vec![vec![100i16; 2 * a.bank.period()]; 4];
        for _ in 0..6 {
            a.bank.write(&x).unwrap();
        }
        card.s.lock().unwrap().xruns = 1;
        for _ in 0..6 {
            a.bank.write(&x).unwrap();
        }
        assert_eq!((a.bank.xruns, card.s.lock().unwrap().starts), (1, 2));
        assert!(
            card.s.lock().unwrap().streams[..4]
                .iter()
                .all(|s| s.running)
        );
    }
}
