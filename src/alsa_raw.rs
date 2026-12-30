//! ALSA without its library: the kernel's own PCM, control and hardware-dependent interfaces,
//! by `ioctl`, for a static binary on a machine with no `libasound` and no config files.
//!
//! Structures are those of Linux 6.12's `include/uapi/sound/asound.h`, as this target's C lays
//! them out; `scripts/check-abi.sh` compares sizes, offsets and request numbers with what the C
//! compiler makes of the real headers. Everything with a time in it (`SYNC_PTR`, `STATUS`) has
//! two layouts on 32 bits, one for each size of `time_t`, so nothing here uses one: a blocking
//! `WRITEI_FRAMES` keeps the time and says when there was an underrun, and `DELAY` is one long.

use std::ffi::{c_long, c_ulong, c_void};
use std::io;
use std::sync::Arc;

pub const ENOENT: i32 = 2;
pub const EINTR: i32 = 4;
pub const EAGAIN: i32 = 11;
pub const ENOMEM: i32 = 12;
pub const EINVAL: i32 = 22;
pub const EPIPE: i32 = 32;
pub const ESTRPIPE: i32 = 86;

const fn ioc(dir: u32, kind: u8, nr: u32, size: usize) -> u32 {
    (dir << 30) | ((size as u32) << 16) | ((kind as u32) << 8) | nr
}
pub const fn io_(kind: u8, nr: u32) -> u32 {
    ioc(0, kind, nr, 0)
}
pub const fn iow<T>(kind: u8, nr: u32) -> u32 {
    ioc(1, kind, nr, size_of::<T>())
}
pub const fn ior<T>(kind: u8, nr: u32) -> u32 {
    ioc(2, kind, nr, size_of::<T>())
}
pub const fn iowr<T>(kind: u8, nr: u32) -> u32 {
    ioc(3, kind, nr, size_of::<T>())
}

// --- The kernel's structures ---------------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PcmInfo {
    pub device: u32,
    pub subdevice: u32,
    pub stream: i32,
    pub card: i32,
    pub id: [u8; 64],
    pub name: [u8; 80],
    pub subname: [u8; 32],
    pub dev_class: i32,
    pub dev_subclass: i32,
    pub subdevices_count: u32,
    pub subdevices_avail: u32,
    pub pad1: [u8; 16],
    pub reserved: [u8; 64],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Interval {
    pub min: u32,
    pub max: u32,
    /// Bit 0 open below, 1 open above, 2 whole numbers only, 3 empty.
    pub flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct HwParams {
    pub flags: u32,
    pub masks: [[u32; 8]; 3],
    pub mres: [[u32; 8]; 5],
    pub intervals: [Interval; 12],
    pub ires: [Interval; 9],
    pub rmask: u32,
    pub cmask: u32,
    pub info: u32,
    pub msbits: u32,
    pub rate_num: u32,
    pub rate_den: u32,
    pub fifo_size: c_ulong,
    pub sync: [u8; 16],
    pub reserved: [u8; 48],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SwParams {
    pub tstamp_mode: i32,
    pub period_step: u32,
    pub sleep_min: u32,
    pub avail_min: c_ulong,
    pub xfer_align: c_ulong,
    pub start_threshold: c_ulong,
    pub stop_threshold: c_ulong,
    pub silence_threshold: c_ulong,
    pub silence_size: c_ulong,
    pub boundary: c_ulong,
    pub proto: u32,
    pub tstamp_type: u32,
    pub reserved: [u8; 56],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Xferi {
    pub result: c_long,
    pub buf: *mut c_void,
    pub frames: c_ulong,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CardInfo {
    pub card: i32,
    pub pad: i32,
    pub id: [u8; 16],
    pub driver: [u8; 16],
    pub name: [u8; 32],
    pub longname: [u8; 80],
    pub reserved: [u8; 16],
    pub mixername: [u8; 80],
    pub components: [u8; 128],
}

/// `snd_ctl_elem_id`, and the FX8010's `emu10k1_ctl_elem_id`, which is the same.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ElemId {
    pub numid: u32,
    pub iface: i32,
    pub device: u32,
    pub subdevice: u32,
    pub name: [u8; 44],
    pub index: u32,
}

/// The kernel's `value` is a union with 64-bit numbers in it, which decide its alignment (four
/// bytes on i386, eight on x86-64); a `u64` array in front of it has the same.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ElemValue {
    pub id: ElemId,
    pub indirect: u32,
    align: [u64; 0],
    pub value: ElemUnion,
    pub reserved: [u8; 128],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub union ElemUnion {
    pub integer: [c_long; 128],
    pub integer64: [i64; 64],
    pub bytes: [u8; 512],
}

impl ElemId {
    pub const MIXER: i32 = 2;
    pub const PCM: i32 = 3;

    pub fn new(iface: i32, name: &str, device: u32, index: u32) -> ElemId {
        let mut id = ElemId {
            numid: 0,
            iface,
            device,
            subdevice: 0,
            name: [0; 44],
            index,
        };
        let n = name.len().min(43);
        id.name[..n].copy_from_slice(&name.as_bytes()[..n]);
        id
    }
}

/// A kernel's fixed-length name.
pub fn text(b: &[u8]) -> String {
    let end = b.iter().position(|c| *c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).into_owned()
}

// --- Requests ------------------------------------------------------------------------------

/// `SNDRV_PCM_STREAM_PLAYBACK`.
pub const STREAM_PLAYBACK: i32 = 0;

pub const PCM_INFO: u32 = ior::<PcmInfo>(b'A', 0x01);
pub const PCM_HW_PARAMS: u32 = iowr::<HwParams>(b'A', 0x11);
pub const PCM_SW_PARAMS: u32 = iowr::<SwParams>(b'A', 0x13);
pub const PCM_DELAY: u32 = ior::<c_long>(b'A', 0x21);
pub const PCM_PREPARE: u32 = io_(b'A', 0x40);
pub const PCM_START: u32 = io_(b'A', 0x42);
pub const PCM_DROP: u32 = io_(b'A', 0x43);
pub const PCM_WRITEI: u32 = iow::<Xferi>(b'A', 0x50);
pub const PCM_LINK: u32 = iow::<i32>(b'A', 0x60);
pub const CTL_CARD_INFO: u32 = ior::<CardInfo>(b'U', 0x01);
pub const CTL_ELEM_READ: u32 = iowr::<ElemValue>(b'U', 0x12);
pub const CTL_ELEM_WRITE: u32 = iowr::<ElemValue>(b'U', 0x13);

const ACCESS: usize = 0;
const FORMAT: usize = 1;
const SUBFORMAT: usize = 2;
const ACCESS_RW_INTERLEAVED: u32 = 3;
const FORMAT_S16_LE: u32 = 2;
// Places in `intervals`, which begin at parameter 8.
const SAMPLE_BITS: usize = 0;
const FRAME_BITS: usize = 1;
const CHANNELS: usize = 2;
const RATE: usize = 3;
const PERIOD_SIZE: usize = 5;
const PERIODS: usize = 7;
const BUFFER_SIZE: usize = 9;

// --- The kernel, or a test's stand-in for it -------------------------------------------------

/// What is asked of the kernel. `tests` in [`crate::audigy`] put another in its place.
pub trait Kernel: Send + Sync {
    fn open(&self, path: &str) -> io::Result<i32>;
    fn close(&self, fd: i32);
    /// # Safety
    /// `arg` must be what `request` takes.
    unsafe fn ioctl(&self, fd: i32, request: u32, arg: *mut c_void) -> io::Result<i32>;
}

pub struct Linux;

#[cfg(target_env = "musl")]
type Request = std::ffi::c_int;
#[cfg(not(target_env = "musl"))]
type Request = c_ulong;

unsafe extern "C" {
    fn ioctl(fd: i32, request: Request, ...) -> i32;
    fn fcntl(fd: i32, cmd: i32, ...) -> i32;
}

const O_NONBLOCK: i32 = 0o4000;
const F_SETFL: i32 = 4;
const O_RDWR: i32 = 2;

impl Kernel for Linux {
    fn open(&self, path: &str) -> io::Result<i32> {
        use std::os::fd::{AsRawFd, IntoRawFd};
        use std::os::unix::fs::OpenOptionsExt;
        // A busy device says so rather than waiting for whoever has it; writes do wait.
        let f = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(O_NONBLOCK)
            .open(path)?;
        // SAFETY: the file is open and F_SETFL takes an int.
        if unsafe { fcntl(f.as_raw_fd(), F_SETFL, O_RDWR) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(f.into_raw_fd())
    }

    fn close(&self, fd: i32) {
        use std::os::fd::FromRawFd;
        // SAFETY: `fd` came from `open` and is closed once, by the `Fd` that has it.
        drop(unsafe { std::fs::File::from_raw_fd(fd) });
    }

    unsafe fn ioctl(&self, fd: i32, request: u32, arg: *mut c_void) -> io::Result<i32> {
        // SAFETY: the caller's.
        let r = unsafe { ioctl(fd, request as Request, arg) };
        if r < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(r)
        }
    }
}

/// An open device.
pub struct Fd {
    kernel: Arc<dyn Kernel>,
    fd: i32,
}

impl Drop for Fd {
    fn drop(&mut self) {
        self.kernel.close(self.fd);
    }
}

impl Fd {
    pub fn open(kernel: &Arc<dyn Kernel>, path: &str) -> io::Result<Fd> {
        Ok(Fd {
            fd: kernel.open(path)?,
            kernel: kernel.clone(),
        })
    }

    /// A request whose argument is a structure (or a number) the kernel reads or fills.
    ///
    /// # Safety
    /// `T` must be what `request` takes, and any pointer in it good for what it does with it.
    pub unsafe fn call<T>(&self, request: u32, arg: &mut T) -> io::Result<i32> {
        // SAFETY: the caller's.
        unsafe { self.kernel.ioctl(self.fd, request, (arg as *mut T).cast()) }
    }

    /// A request with no argument.
    pub fn poke(&self, request: u32) -> io::Result<i32> {
        assert!(request >> 16 & 0x3fff == 0);
        // SAFETY: it takes none.
        unsafe { self.kernel.ioctl(self.fd, request, std::ptr::null_mut()) }
    }
}

/// All zeros, which every structure here may be.
///
/// # Safety
/// `T` must be a plain C structure for which that is so.
pub unsafe fn zeroed<T>() -> T {
    // SAFETY: the caller's.
    unsafe { std::mem::zeroed() }
}

/// Every card there is, by its control device: its number and what it says of itself.
pub fn cards(kernel: &Arc<dyn Kernel>) -> Vec<(u32, CardInfo)> {
    (0..32)
        .filter_map(|n| {
            let ctl = Fd::open(kernel, &format!("/dev/snd/controlC{n}")).ok()?;
            // SAFETY: a plain structure, and the request that fills it.
            let mut info: CardInfo = unsafe { zeroed() };
            unsafe { ctl.call(CTL_CARD_INFO, &mut info) }.ok()?;
            Some((n, info))
        })
        .collect()
}

/// Sets a control's values.
pub fn write_control(ctl: &Fd, id: ElemId, values: &[i32]) -> io::Result<()> {
    // SAFETY: a plain structure; `integer` is the arm every control here uses.
    unsafe {
        let mut v: ElemValue = zeroed();
        v.id = id;
        for (to, from) in v.value.integer.iter_mut().zip(values) {
            *to = *from as c_long;
        }
        ctl.call(CTL_ELEM_WRITE, &mut v)?;
    }
    Ok(())
}

/// A control's first value.
pub fn read_control(ctl: &Fd, id: ElemId) -> io::Result<i32> {
    // SAFETY: as in `write_control`.
    unsafe {
        let mut v: ElemValue = zeroed();
        v.id = id;
        ctl.call(CTL_ELEM_READ, &mut v)?;
        Ok(v.value.integer[0] as i32)
    }
}

/// A stereo 16-bit playback stream, set up and ready.
pub struct Pcm {
    fd: Fd,
    /// Which of the device's streams it is.
    pub subdevice: u32,
    pub period: usize,
    pub buffer: usize,
}

impl Pcm {
    /// Opens `path` for `rate`, with the first of `shapes` (period and count of periods) it can
    /// do.
    pub fn open(
        kernel: &Arc<dyn Kernel>,
        path: &str,
        rate: u32,
        shapes: &[(usize, usize)],
    ) -> io::Result<Pcm> {
        let fd = Fd::open(kernel, path)?;
        // SAFETY: a plain structure, and the request that fills it.
        let mut info: PcmInfo = unsafe { zeroed() };
        unsafe { fd.call(PCM_INFO, &mut info) }?;
        // A name can lead to a microphone, which would take the same parameters.
        if info.stream != STREAM_PLAYBACK {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not a playback device",
            ));
        }
        let mut last = io::Error::other("no buffer size to ask for");
        for &(period, periods) in shapes {
            // SAFETY: the structure the request takes, with no pointers in it.
            match unsafe { fd.call(PCM_HW_PARAMS, &mut hw_params(rate, period, periods)) } {
                Ok(_) => {
                    let pcm = Pcm {
                        fd,
                        subdevice: info.subdevice,
                        period,
                        buffer: period * periods,
                    };
                    pcm.sw_params()?;
                    pcm.fd.poke(PCM_PREPARE)?;
                    return Ok(pcm);
                }
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    fn sw_params(&self) -> io::Result<()> {
        // SAFETY: a plain structure.
        let mut p: SwParams = unsafe { zeroed() };
        p.period_step = 1;
        p.avail_min = self.period as c_ulong;
        // Only `start` starts it. The kernel compares this as a signed number.
        p.start_threshold = c_long::MAX as c_ulong;
        p.stop_threshold = self.buffer as c_ulong;
        // SAFETY: the structure the request takes.
        unsafe { self.fd.call(PCM_SW_PARAMS, &mut p) }?;
        Ok(())
    }

    /// Makes `other` start and stop with this one.
    pub fn link(&self, other: &Pcm) -> io::Result<()> {
        // The number itself is the argument, not a pointer to it.
        let arg = other.fd.fd as usize as *mut c_void;
        // SAFETY: the request takes a descriptor by value.
        unsafe { self.fd.kernel.ioctl(self.fd.fd, PCM_LINK, arg) }?;
        Ok(())
    }

    pub fn start(&self) -> io::Result<()> {
        self.fd.poke(PCM_START).map(drop)
    }

    pub fn drop_all(&self) -> io::Result<()> {
        self.fd.poke(PCM_DROP).map(drop)
    }

    pub fn prepare(&self) -> io::Result<()> {
        self.fd.poke(PCM_PREPARE).map(drop)
    }

    /// Frames written and not yet heard.
    pub fn delay(&self) -> io::Result<i64> {
        let mut d: c_long = 0;
        // SAFETY: the request fills a long.
        unsafe { self.fd.call(PCM_DELAY, &mut d) }?;
        Ok(d as i64)
    }

    /// Writes all of `x`, interleaved, waiting for room.
    pub fn write(&self, mut x: &[i16]) -> io::Result<()> {
        while x.len() >= 2 {
            let mut t = Xferi {
                result: 0,
                buf: x.as_ptr().cast_mut().cast(),
                frames: (x.len() / 2) as c_ulong,
            };
            // SAFETY: `buf` holds `frames` stereo frames, which the kernel only reads.
            match unsafe { self.fd.call(PCM_WRITEI, &mut t) } {
                // Some of it at least, and no more than there was.
                Ok(_) => match usize::try_from(t.result) {
                    Ok(n @ 1..) if n <= x.len() / 2 => x = &x[2 * n..],
                    _ => {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            format!("{} of {} frames written", t.result, x.len() / 2),
                        ));
                    }
                },
                Err(e) if e.raw_os_error() == Some(EINTR) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}

/// Stereo, interleaved, 16-bit, `rate`, and exactly this shape; anything else is the kernel's.
fn hw_params(rate: u32, period: usize, periods: usize) -> HwParams {
    // SAFETY: a plain structure.
    let mut p: HwParams = unsafe { zeroed() };
    p.masks = [[u32::MAX; 8]; 3];
    p.mres = [[u32::MAX; 8]; 5];
    let any = Interval {
        min: 0,
        max: u32::MAX,
        flags: 0,
    };
    p.intervals = [any; 12];
    p.ires = [any; 9];
    for (mask, bit) in [
        (ACCESS, ACCESS_RW_INTERLEAVED),
        (FORMAT, FORMAT_S16_LE),
        (SUBFORMAT, 0),
    ] {
        p.masks[mask] = [0; 8];
        p.masks[mask][0] = 1 << bit;
    }
    for (at, v) in [
        (SAMPLE_BITS, 16),
        (FRAME_BITS, 32),
        (CHANNELS, 2),
        (RATE, rate),
        (PERIOD_SIZE, period as u32),
        (PERIODS, periods as u32),
        (BUFFER_SIZE, (period * periods) as u32),
    ] {
        p.intervals[at] = Interval {
            min: v,
            max: v,
            flags: 4,
        };
    }
    p.rmask = u32::MAX;
    p.info = u32::MAX;
    p
}

/// Streams that play together: filled side by side, started and restarted at once.
pub struct Bank {
    pcms: Vec<Pcm>,
    started: bool,
    queued: usize,
    /// How often it ran dry.
    pub xruns: u32,
}

impl Bank {
    pub fn new(pcms: Vec<Pcm>) -> io::Result<Bank> {
        let (first, rest) = pcms.split_first().expect("a stream");
        for p in rest {
            first.link(p)?;
        }
        Ok(Bank {
            pcms,
            started: false,
            queued: 0,
            xruns: 0,
        })
    }

    pub fn period(&self) -> usize {
        self.pcms[0].period
    }

    pub fn buffer(&self) -> usize {
        self.pcms[0].buffer
    }

    pub fn delay(&self) -> io::Result<i64> {
        self.pcms[0].delay()
    }

    /// Writes a period to each, and starts them once they are full. When they ran dry they are
    /// filled and started afresh.
    pub fn write<X: AsRef<[i16]>>(&mut self, x: &[X]) -> io::Result<()> {
        // A stream that fails twice over without a sound in between is broken, not late.
        for _ in 0..3 {
            match self.try_write(x) {
                Err(e) if matches!(e.raw_os_error(), Some(EPIPE | ESTRPIPE)) => {
                    self.xruns += 1;
                    // Linked, so one stands for all; not every state lets itself be dropped.
                    let _ = self.pcms[0].drop_all();
                    self.pcms[0].prepare()?;
                    self.started = false;
                    self.queued = 0;
                }
                r => return r,
            }
        }
        Err(io::Error::from_raw_os_error(EPIPE))
    }

    fn try_write<X: AsRef<[i16]>>(&mut self, x: &[X]) -> io::Result<()> {
        for (p, x) in self.pcms.iter().zip(x) {
            p.write(x.as_ref())?;
        }
        if !self.started {
            self.queued += x[0].as_ref().len() / 2;
            if self.queued + self.period() > self.buffer() {
                self.pcms[0].start()?;
                self.started = true;
            }
        }
        Ok(())
    }

    /// Stops at once.
    pub fn stop(&mut self) {
        let _ = self.pcms[0].drop_all();
    }
}

/// The sizes and offsets that matter, for `scripts/check-abi.sh`.
pub fn abi() -> Vec<(&'static str, usize)> {
    use std::mem::offset_of;
    vec![
        ("sizeof snd_pcm_info", size_of::<PcmInfo>()),
        (
            "offsetof snd_pcm_info.subdevices_count",
            offset_of!(PcmInfo, subdevices_count),
        ),
        ("sizeof snd_pcm_hw_params", size_of::<HwParams>()),
        (
            "offsetof snd_pcm_hw_params.intervals",
            offset_of!(HwParams, intervals),
        ),
        (
            "offsetof snd_pcm_hw_params.rmask",
            offset_of!(HwParams, rmask),
        ),
        (
            "offsetof snd_pcm_hw_params.fifo_size",
            offset_of!(HwParams, fifo_size),
        ),
        ("sizeof snd_pcm_sw_params", size_of::<SwParams>()),
        (
            "offsetof snd_pcm_sw_params.start_threshold",
            offset_of!(SwParams, start_threshold),
        ),
        (
            "offsetof snd_pcm_sw_params.boundary",
            offset_of!(SwParams, boundary),
        ),
        (
            "offsetof snd_pcm_sw_params.proto",
            offset_of!(SwParams, proto),
        ),
        ("sizeof snd_xferi", size_of::<Xferi>()),
        ("sizeof snd_ctl_card_info", size_of::<CardInfo>()),
        (
            "offsetof snd_ctl_card_info.name",
            offset_of!(CardInfo, name),
        ),
        ("sizeof snd_ctl_elem_id", size_of::<ElemId>()),
        ("sizeof snd_ctl_elem_value", size_of::<ElemValue>()),
        (
            "offsetof snd_ctl_elem_value.value",
            offset_of!(ElemValue, value),
        ),
        ("SNDRV_PCM_IOCTL_INFO", PCM_INFO as usize),
        ("SNDRV_PCM_IOCTL_HW_PARAMS", PCM_HW_PARAMS as usize),
        ("SNDRV_PCM_IOCTL_SW_PARAMS", PCM_SW_PARAMS as usize),
        ("SNDRV_PCM_IOCTL_DELAY", PCM_DELAY as usize),
        ("SNDRV_PCM_IOCTL_PREPARE", PCM_PREPARE as usize),
        ("SNDRV_PCM_IOCTL_START", PCM_START as usize),
        ("SNDRV_PCM_IOCTL_DROP", PCM_DROP as usize),
        ("SNDRV_PCM_IOCTL_WRITEI_FRAMES", PCM_WRITEI as usize),
        ("SNDRV_PCM_IOCTL_LINK", PCM_LINK as usize),
        ("SNDRV_CTL_IOCTL_CARD_INFO", CTL_CARD_INFO as usize),
        ("SNDRV_CTL_IOCTL_ELEM_READ", CTL_ELEM_READ as usize),
        ("SNDRV_CTL_IOCTL_ELEM_WRITE", CTL_ELEM_WRITE as usize),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audigy::{SHAPES, mock::Card};

    #[test]
    fn only_what_plays_is_opened_to_play() {
        let kernel: Arc<dyn Kernel> = Card::new(11);
        let open = |path| Pcm::open(&kernel, path, 48_000, SHAPES);
        assert!(open("/dev/snd/pcmC1D0p").is_ok());
        let e = open("/dev/snd/pcmC1D0c").err().unwrap();
        assert!(e.to_string().contains("not a playback device"), "{e}");
    }

    #[test]
    fn a_write_that_makes_no_sense_ends_it() {
        let card = Card::new(11);
        let kernel: Arc<dyn Kernel> = card.clone();
        let pcm = Pcm::open(&kernel, "/dev/snd/pcmC1D0p", 48_000, SHAPES).unwrap();
        let x = vec![0i16; 2 * pcm.period];
        // (Half of it at a time is the test card's ordinary way.)
        pcm.write(&x).unwrap();
        assert_eq!(card.s.lock().unwrap().streams[0].data.len(), x.len());
        for n in [0, -5, pcm.period as c_long + 1, c_long::MAX] {
            card.s.lock().unwrap().wrote = Some(n);
            let e = pcm.write(&x).unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::InvalidData, "{e}");
        }
    }
}
