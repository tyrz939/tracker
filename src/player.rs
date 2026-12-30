//! The player a front end holds: songs, commands in, and a [`PlayerSnapshot`] out, with the
//! engine and the sound card on a thread of their own that never waits for either.
//!
//! Commands go through a ring and snapshots through three buffers that change places, with
//! nothing but atomics between the threads: no lock, and nothing to allocate. The snapshot is
//! plain C (`include/rt93.h`), so a renderer in C can read it as it is.

use crate::alsa_raw::{Bank, Kernel, Linux, Pcm, cards, text};
use crate::audigy::{Audigy, Master, SHAPES, find, state_file};
use crate::engine::{Engine, SongBank, library};
use crate::fx8010::{LOOK, Settings};
use crate::seq::LoopMode;
use crate::simd::FlushToZero;
use std::cell::UnsafeCell;
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const RATE: u32 = 48_000;
/// The most tracks a snapshot tells of.
pub const TRACKS: usize = 32;
/// Frames of oscilloscope.
pub const SCOPE: usize = 1024;

/// Where the effects run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub enum AudioMode {
    /// Mixed by the processor, played by any card.
    CpuSw = 0,
    /// Mixed and given its effects by the Audigy's DSP.
    AudigyFx = 1,
    /// Played to nobody.
    Silent = 2,
}

impl AudioMode {
    pub fn label(self) -> &'static str {
        match self {
            AudioMode::CpuSw => "CPU SW",
            AudioMode::AudigyFx => "AUDIGY FX8010",
            AudioMode::Silent => "SILENT",
        }
    }
}

/// What to play through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub enum AudioChoice {
    /// The Audigy's effects if there is an Audigy that takes them, or else the processor.
    Auto = 0,
    AudigyFx = 1,
    AlsaSw = 2,
    /// No card: the time passes and nobody hears.
    Null = 3,
}

/// The player at one moment, about ninety times a second.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PlayerSnapshot {
    /// Goes up by one with each.
    pub serial: u32,
    /// The song in front, or -1.
    pub song: i32,
    /// Its bank, a place in [`Player::banks`], or -1.
    pub bank: i32,
    /// An [`AudioMode`].
    pub audio: u32,
    pub playing: u32,
    pub paused: u32,
    /// Where in the song's form it is, which pattern (section) that is, and the step of it.
    pub form_pos: u32,
    pub form_len: u32,
    pub section: u32,
    pub step: u32,
    pub steps: u32,
    pub loops: u32,
    pub voices: u32,
    pub tracks: u32,
    pub elapsed_s: f32,
    /// How much of its time the audio thread spent on commands, voices and any effects of its own:
    /// lately, and at worst in the last second or so, in percent.
    pub cpu_load: f32,
    pub cpu_peak: f32,
    /// Times the card ran dry.
    pub xruns: u32,
    /// Frames between what is being made and what is being heard: the card's buffer and the
    /// limiter's look-ahead.
    pub latency: u32,
    /// How far the limiter is holding the mix down, 0 to 1. The card's own is not seen.
    pub reduction: f32,
    pub master: f32,
    /// A bit a track.
    pub muted: u32,
    pub soloed: u32,
    /// Each track's level, falling back over a third of a second, and its last hit's glow.
    pub vu: [f32; TRACKS],
    pub flash: [f32; TRACKS],
    /// The last frames made, left and right, full scale 32767: a ring whose oldest is at
    /// `scope_at`. With the card's effects it is the dry mix, which is all the processor has.
    pub scope: [[i16; 2]; SCOPE],
    pub scope_at: u32,
}

impl PlayerSnapshot {
    fn new(audio: AudioMode) -> PlayerSnapshot {
        PlayerSnapshot {
            serial: 0,
            song: -1,
            bank: -1,
            audio: audio as u32,
            playing: 0,
            paused: 0,
            form_pos: 0,
            form_len: 0,
            section: 0,
            step: 0,
            steps: 0,
            loops: 0,
            voices: 0,
            tracks: 0,
            elapsed_s: 0.0,
            cpu_load: 0.0,
            cpu_peak: 0.0,
            xruns: 0,
            latency: 0,
            reduction: 0.0,
            master: 0.0,
            muted: 0,
            soloed: 0,
            vu: [0.0; TRACKS],
            flash: [0.0; TRACKS],
            scope: [[0; 2]; SCOPE],
            scope_at: 0,
        }
    }

    pub fn audio_mode(&self) -> AudioMode {
        match self.audio {
            0 => AudioMode::CpuSw,
            1 => AudioMode::AudigyFx,
            _ => AudioMode::Silent,
        }
    }
}

/// What a front end can ask for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Play {
        song: u32,
    },
    Stop,
    Pause(bool),
    Seek {
        form_pos: u32,
        step: u32,
    },
    Master(f32),
    /// Mutes a track, or lets it be heard again.
    ToggleMute(u32),
    ToggleSolo(u32),
    ClearMuteSolo,
    Loop(LoopMode),
    Tempo(f32),
    Transpose(i32),
}

/// The sizes and offsets that matter, for `scripts/check-abi.sh`.
pub fn abi() -> Vec<(&'static str, usize)> {
    use std::mem::offset_of;
    vec![
        ("sizeof rt93_snapshot", size_of::<PlayerSnapshot>()),
        (
            "offsetof rt93_snapshot.elapsed_s",
            offset_of!(PlayerSnapshot, elapsed_s),
        ),
        (
            "offsetof rt93_snapshot.soloed",
            offset_of!(PlayerSnapshot, soloed),
        ),
        ("offsetof rt93_snapshot.vu", offset_of!(PlayerSnapshot, vu)),
        (
            "offsetof rt93_snapshot.scope",
            offset_of!(PlayerSnapshot, scope),
        ),
        (
            "offsetof rt93_snapshot.scope_at",
            offset_of!(PlayerSnapshot, scope_at),
        ),
    ]
}

// --- Between the threads -------------------------------------------------------------------

/// Three snapshots: one being written, one being read, one in between. Each side swaps its own
/// for the middle one, so neither ever waits and neither sees half a write.
struct Triple {
    slots: [UnsafeCell<PlayerSnapshot>; 3],
    /// Which slot is in the middle, and [`Triple::FRESH`] if it has not been read.
    middle: AtomicU32,
}

// SAFETY: a slot belongs to one side at a time, handed over by `middle`.
unsafe impl Sync for Triple {}

impl Triple {
    const FRESH: u32 = 4;
}

struct Writer {
    shared: Arc<Triple>,
    slot: u32,
}

impl Writer {
    fn publish(&mut self, s: &PlayerSnapshot) {
        // SAFETY: `slot` is the writer's alone until the swap.
        unsafe { *self.shared.slots[self.slot as usize].get() = *s };
        let old = self
            .shared
            .middle
            .swap(self.slot | Triple::FRESH, Ordering::AcqRel);
        self.slot = old & 3;
    }
}

struct Reader {
    shared: Arc<Triple>,
    slot: u32,
}

impl Reader {
    fn latest(&mut self) -> &PlayerSnapshot {
        if self.shared.middle.load(Ordering::Relaxed) & Triple::FRESH != 0 {
            let old = self.shared.middle.swap(self.slot, Ordering::AcqRel);
            self.slot = old & 3;
        }
        // SAFETY: `slot` is the reader's alone until the next swap, which needs `&mut self`.
        unsafe { &*self.shared.slots[self.slot as usize].get() }
    }
}

fn triple(first: PlayerSnapshot) -> (Writer, Reader) {
    let shared = Arc::new(Triple {
        slots: [first; 3].map(UnsafeCell::new),
        middle: AtomicU32::new(1),
    });
    let writer = Writer {
        shared: shared.clone(),
        slot: 0,
    };
    (writer, Reader { shared, slot: 2 })
}

const RING: usize = 64;

/// Commands, from one thread to one other.
struct Ring {
    slots: [UnsafeCell<Command>; RING],
    /// Counts of commands put in and taken out.
    head: AtomicU32,
    tail: AtomicU32,
}

// SAFETY: a slot is the sender's until `head` passes it and the receiver's until `tail` does.
unsafe impl Sync for Ring {}

struct Sender(Arc<Ring>);
struct Receiver(Arc<Ring>);

impl Sender {
    fn send(&mut self, c: Command) -> bool {
        let head = self.0.head.load(Ordering::Relaxed);
        if head.wrapping_sub(self.0.tail.load(Ordering::Acquire)) as usize == RING {
            return false;
        }
        // SAFETY: not full, so the receiver is done with this slot.
        unsafe { *self.0.slots[head as usize % RING].get() = c };
        self.0.head.store(head.wrapping_add(1), Ordering::Release);
        true
    }
}

impl Receiver {
    fn next(&mut self) -> Option<Command> {
        let tail = self.0.tail.load(Ordering::Relaxed);
        if tail == self.0.head.load(Ordering::Acquire) {
            return None;
        }
        // SAFETY: the sender has passed this slot.
        let c = unsafe { *self.0.slots[tail as usize % RING].get() };
        self.0.tail.store(tail.wrapping_add(1), Ordering::Release);
        Some(c)
    }
}

fn ring() -> (Sender, Receiver) {
    let r = Arc::new(Ring {
        slots: std::array::from_fn(|_| UnsafeCell::new(Command::Stop)),
        head: AtomicU32::new(0),
        tail: AtomicU32::new(0),
    });
    (Sender(r.clone()), Receiver(r))
}

// --- The outputs ---------------------------------------------------------------------------

enum Output {
    Sw {
        bank: Bank,
        out: Vec<i16>,
        /// Put back when the bank is closed.
        master: Option<Master>,
    },
    Fx {
        card: Box<Audigy>,
        out: [Vec<i16>; 4],
    },
    Null {
        out: Vec<i16>,
        next: Instant,
    },
}

/// How to start a [`Player`].
#[derive(Clone, Debug)]
pub struct Options {
    pub audio: AudioChoice,
    /// The PCM device `alsa-sw` plays through, `/dev/snd/pcmC0D0p`; or the first that opens.
    pub device: Option<String>,
    pub seed: u32,
    /// The master volume to begin with, 0 to 1.
    pub volume: f32,
    /// Never lets any of the process be paged out: every mapping of it, so a front end with
    /// textures should know what it asks for.
    pub lock_memory: bool,
    /// Where what the DSP ran before is kept while ours does, and who has it: names begin with
    /// this.
    pub state: PathBuf,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            audio: AudioChoice::Auto,
            device: None,
            seed: 1,
            volume: 0.9,
            lock_memory: false,
            state: state_file(),
        }
    }
}

impl Output {
    /// `first` is what a DSP's effects begin with.
    fn open(
        kernel: &Arc<dyn Kernel>,
        o: &Options,
        first: &Settings,
        notes: &mut Vec<String>,
    ) -> io::Result<Output> {
        match o.audio {
            AudioChoice::Null => Ok(Output::Null {
                out: vec![0; 2 * SHAPES[0].0],
                next: Instant::now(),
            }),
            AudioChoice::AlsaSw => Output::sw(kernel, o, notes),
            AudioChoice::AudigyFx => Output::fx(kernel, o, first, notes),
            AudioChoice::Auto => match Output::fx(kernel, o, first, notes) {
                Ok(out) => Ok(out),
                Err(e) if e.to_string().contains("fx-restore") => Err(e),
                Err(e) => {
                    notes.push(format!("no Audigy effects: {e}"));
                    Output::sw(kernel, o, notes)
                }
            },
        }
    }

    fn fx(
        kernel: &Arc<dyn Kernel>,
        o: &Options,
        first: &Settings,
        notes: &mut Vec<String>,
    ) -> io::Result<Output> {
        let card = Audigy::open(kernel, &o.state, first)?;
        let p = card.effects.patch_info();
        notes.push(format!(
            "{}: {} of {} DSP instructions, {} + {} samples of delay",
            card.name,
            p.code.len(),
            crate::fx8010::MAX_CODE,
            p.itram_used,
            p.etram_used
        ));
        let n = card.bank.period();
        Ok(Output::Fx {
            card: Box::new(card),
            out: std::array::from_fn(|_| vec![0; 2 * n]),
        })
    }

    fn sw(kernel: &Arc<dyn Kernel>, o: &Options, notes: &mut Vec<String>) -> io::Result<Output> {
        let paths = match &o.device {
            Some(d) => vec![d.clone()],
            None => cards(kernel)
                .iter()
                .map(|(n, _)| format!("/dev/snd/pcmC{n}D0p"))
                .collect(),
        };
        let mut last = io::Error::other("no sound card");
        for path in paths {
            match Pcm::open(kernel, &path, RATE, SHAPES) {
                Ok(pcm) => {
                    let audigy =
                        find(kernel).filter(|f| path == format!("/dev/snd/pcmC{}D0p", f.card));
                    let master = audigy.and_then(|f| {
                        Master::raise(kernel, f.card).unwrap_or_else(|e| {
                            notes.push(format!("the card's master volume is as it was: {e}"));
                            None
                        })
                    });
                    let name = cards(kernel)
                        .iter()
                        .find(|(n, _)| path.starts_with(&format!("/dev/snd/pcmC{n}D")))
                        .map_or_else(String::new, |(_, i)| text(&i.name));
                    notes.push(format!("{name} ({path})"));
                    let out = vec![0; 2 * pcm.period];
                    return Ok(Output::Sw {
                        bank: Bank::new(vec![pcm])?,
                        out,
                        master,
                    });
                }
                Err(e) => last = io::Error::new(e.kind(), format!("{path}: {e}")),
            }
        }
        Err(last)
    }

    fn mode(&self) -> AudioMode {
        match self {
            Output::Sw { .. } => AudioMode::CpuSw,
            Output::Fx { .. } => AudioMode::AudigyFx,
            Output::Null { .. } => AudioMode::Silent,
        }
    }

    /// Stops the card and puts back what was changed of it.
    fn close(self) -> io::Result<()> {
        match self {
            Output::Sw { bank, master, .. } => {
                drop(bank);
                master.map_or(Ok(()), |mut m| {
                    m.put_back().map_err(|e| {
                        let what = "the card's master volume was not put back";
                        io::Error::new(e.kind(), format!("{what}: {e}"))
                    })
                })
            }
            Output::Fx { card, .. } => card.close(),
            Output::Null { .. } => Ok(()),
        }
    }

    fn period(&self) -> usize {
        match self {
            Output::Sw { bank, .. } => bank.period(),
            Output::Fx { card, .. } => card.bank.period(),
            Output::Null { out, .. } => out.len() / 2,
        }
    }
}

// --- The player ----------------------------------------------------------------------------

/// A song, as a list shows it.
#[derive(Clone, Debug)]
pub struct SongInfo {
    pub name: String,
    /// What it is for, in a line.
    pub mood: String,
    pub key: String,
    /// Which of [`Player::banks`].
    pub bank: usize,
    pub tracks: Vec<String>,
}

/// The songs of the lean library and their banks.
pub fn songs(lib: &crate::model::Library) -> (Vec<SongInfo>, Vec<SongBank>) {
    let mut banks: Vec<SongBank> = Vec::new();
    let songs = lib
        .songs
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let b = SongBank::for_song(&s.name, i);
            let bank = banks.iter().position(|x| *x == b).unwrap_or_else(|| {
                banks.push(b);
                banks.len() - 1
            });
            SongInfo {
                name: s.name.clone(),
                mood: s.mood.clone(),
                key: s.key.clone(),
                bank,
                tracks: s.tracks.iter().map(|t| t.name.clone()).collect(),
            }
        })
        .collect();
    (songs, banks)
}

/// The front end's end: what there is to play, a way to ask for it and a way to watch.
/// Dropping it fades the music out, stops the card and puts its DSP back.
pub struct Player {
    songs: Vec<SongInfo>,
    banks: Vec<SongBank>,
    mode: AudioMode,
    /// What was found out on the way to a sound card.
    pub notes: Vec<String>,
    commands: Sender,
    snapshots: Reader,
    quit: Arc<AtomicBool>,
    thread: Option<JoinHandle<io::Result<()>>>,
}

impl Player {
    pub fn start(o: &Options) -> io::Result<Player> {
        let linux: Arc<dyn Kernel> = Arc::new(Linux);
        Player::start_on(&linux, o)
    }

    pub fn start_on(kernel: &Arc<dyn Kernel>, o: &Options) -> io::Result<Player> {
        let lib = library();
        let (songs, banks) = songs(&lib);
        let mut engine = Engine::new(&lib, RATE as f32, o.seed);
        engine.set_fast(true);
        // Before there is a card to play the first sound at another volume.
        engine.start_master(o.volume);
        drop(lib);
        let mut notes = Vec::new();
        // Last, so the card is not kept waiting for the engine.
        let output = Output::open(kernel, o, &engine.fx_settings(), &mut notes)?;
        let mode = output.mode();
        let first = PlayerSnapshot::new(mode);
        let (writer, snapshots) = triple(first);
        let (commands, receiver) = ring();
        let quit = Arc::new(AtomicBool::new(false));
        let banks_of = songs.iter().map(|s| s.bank as i32).collect();
        let mut deck = Deck {
            engine,
            output,
            snap: first,
            writer,
            commands: receiver,
            banks_of,
            quit: quit.clone(),
            sounded: false,
        };
        let lock = o.lock_memory;
        let (tell, told) = std::sync::mpsc::sync_channel(1);
        let thread = std::thread::Builder::new()
            .name("rt93-audio".into())
            .spawn(move || {
                let _ = tell.send(realtime(lock));
                let _tails = FlushToZero::on();
                let played = deck.run();
                // Both, if both went wrong: how it ended, and how the card is left.
                match (played, deck.output.close()) {
                    (Err(a), Err(b)) => Err(io::Error::new(a.kind(), format!("{a}; and {b}"))),
                    (a, b) => a.and(b),
                }
            })?;
        notes.extend(told.recv().unwrap_or_default());
        Ok(Player {
            songs,
            banks,
            mode,
            notes,
            commands,
            snapshots,
            quit,
            thread: Some(thread),
        })
    }

    pub fn songs(&self) -> &[SongInfo] {
        &self.songs
    }

    pub fn banks(&self) -> &[SongBank] {
        &self.banks
    }

    pub fn mode(&self) -> AudioMode {
        self.mode
    }

    /// Asks for something; it happens within a period or so. False if sixty-four other things
    /// are still waiting.
    pub fn send(&mut self, c: Command) -> bool {
        self.commands.send(c)
    }

    /// The newest snapshot.
    pub fn snapshot(&mut self) -> &PlayerSnapshot {
        self.snapshots.latest()
    }

    /// Whether the audio thread is still there: it ends by itself only when the card fails, and
    /// [`Player::close`] says how.
    pub fn alive(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }

    /// Fades out, stops the card and puts back what its DSP ran.
    pub fn close(mut self) -> io::Result<()> {
        self.finish()
    }

    fn finish(&mut self) -> io::Result<()> {
        self.quit.store(true, Ordering::Relaxed);
        match self.thread.take() {
            Some(t) => t
                .join()
                .unwrap_or_else(|_| Err(io::Error::other("the audio thread panicked"))),
            None => Ok(()),
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        if let Err(e) = self.finish() {
            // Not `eprintln`, which panics where nobody listens.
            let _ = writeln!(io::stderr(), "audio: {e}");
        }
    }
}

/// The audio thread's end.
struct Deck {
    engine: Engine,
    output: Output,
    snap: PlayerSnapshot,
    writer: Writer,
    commands: Receiver,
    banks_of: Vec<i32>,
    quit: Arc<AtomicBool>,
    /// Whether any song has.
    sounded: bool,
}

impl Deck {
    fn run(&mut self) -> io::Result<()> {
        let n = self.output.period();
        let mut mix = vec![0.0f32; 2 * n];
        let period_s = n as f32 / RATE as f32;
        // Once it is time to go, the periods left of a quarter of a second to fade out in.
        let mut left = None;
        loop {
            let began = Instant::now();
            if self.quit.load(Ordering::Relaxed) {
                match &mut left {
                    None => {
                        left = Some(RATE as usize / 4 / n);
                        self.engine.stop();
                        self.engine.set_master(0.0);
                    }
                    Some(0) => return Ok(()),
                    Some(n) => *n -= 1,
                }
            }
            while let Some(c) = self.commands.next() {
                self.obey(c);
            }
            self.sounded |= self.engine.playing();
            match &mut self.output {
                Output::Fx { card, out } => {
                    self.engine.render_sends(out);
                    let mut s = self.engine.fx_settings();
                    if left.is_some() {
                        // The card's tails are the card's to fade.
                        s.level = 0.0;
                    }
                    card.effects.set(s)?;
                    self.load(began.elapsed(), period_s);
                    self.play()?;
                }
                Output::Sw { out, .. } => {
                    self.engine.render(&mut mix);
                    crate::simd::to_pcm(&mix, out);
                    self.load(began.elapsed(), period_s);
                    self.play()?;
                }
                Output::Null { out, next } => {
                    self.engine.render(&mut mix);
                    crate::simd::to_pcm(&mix, out);
                    *next += Duration::from_secs_f32(period_s);
                    let wait = next.saturating_duration_since(Instant::now());
                    self.load(began.elapsed(), period_s);
                    std::thread::sleep(wait);
                }
            }
            // With this period in the card, so that what is told of it, and its latency, are of
            // one moment.
            self.watch();
        }
    }

    fn play(&mut self) -> io::Result<()> {
        let bank = match &mut self.output {
            Output::Fx { card, out } => {
                card.bank.write(out)?;
                &card.bank
            }
            Output::Sw { bank, out, .. } => {
                bank.write(std::slice::from_ref(out))?;
                &*bank
            }
            Output::Null { .. } => return Ok(()),
        };
        self.snap.xruns = bank.xruns;
        self.snap.latency = bank.delay().unwrap_or(0).max(0) as u32 + LOOK as u32;
        Ok(())
    }

    fn obey(&mut self, c: Command) {
        let e = &mut self.engine;
        match c {
            Command::Play { song } => e.play(song as usize),
            Command::Stop => e.stop(),
            Command::Pause(p) => e.set_paused(p),
            Command::Seek { form_pos, step } => e.seek(form_pos as usize, step),
            // Nothing to hear yet, so nothing to glide.
            Command::Master(v) if !self.sounded => e.start_master(v),
            Command::Master(v) => e.set_master(v),
            Command::ToggleMute(t) => e.toggle_mute(t as usize),
            Command::ToggleSolo(t) => e.toggle_solo(t as usize),
            Command::ClearMuteSolo => e.clear_mute_solo(),
            Command::Loop(m) => e.set_loop_mode(m),
            Command::Tempo(t) => e.set_tempo_scale(t),
            Command::Transpose(t) => e.set_transpose(t),
        }
    }

    fn load(&mut self, used: Duration, period_s: f32) {
        let now = used.as_secs_f32() / period_s * 100.0;
        let s = &mut self.snap;
        s.cpu_load += (now - s.cpu_load) * 0.05;
        // The worst of the last second or so.
        s.cpu_peak = now.max(s.cpu_peak * 0.99);
    }

    /// Takes a snapshot and leaves it to be read.
    fn watch(&mut self) {
        let s = &mut self.snap;
        let (x, doubled): (&[i16], bool) = match &self.output {
            // The dry stream is down 6 dB so that more fits: back up for the scope.
            Output::Fx { out, .. } => (&out[0], true),
            Output::Sw { out, .. } | Output::Null { out, .. } => (out, false),
        };
        for f in x.as_chunks::<2>().0 {
            s.scope[s.scope_at as usize] = if doubled {
                f.map(|x| x.saturating_mul(2))
            } else {
                *f
            };
            s.scope_at = (s.scope_at + 1) % SCOPE as u32;
        }
        s.serial = s.serial.wrapping_add(1);
        s.master = self.engine.master();
        s.reduction = self.engine.take_reduction();
        self.engine.fill_snapshot(s);
        s.bank = usize::try_from(s.song).map_or(-1, |i| self.banks_of[i]);
        self.writer.publish(s);
    }
}

// --- The system ----------------------------------------------------------------------------

unsafe extern "C" {
    fn syscall(n: std::ffi::c_long, ...) -> std::ffi::c_long;
    fn mlockall(flags: i32) -> i32;
    fn prctl(option: i32, ...) -> i32;
    fn signal(n: i32, handler: usize) -> usize;
}

/// Asks for this thread to run before everything else and to be woken when it said, and with
/// `lock` for the process never to be paged out. A user that may not has the ordinary schedule,
/// and the buffer to make up for it. Says what was refused.
fn realtime(lock: bool) -> Vec<String> {
    let mut refused = Vec::new();
    let mut check = |ok: bool, what: &str| {
        if !ok {
            refused.push(format!("{what}: {}", io::Error::last_os_error()));
        }
    };
    // musl's own `sched_setscheduler` does nothing but refuse.
    #[cfg(target_arch = "x86")]
    const SET_SCHEDULER: std::ffi::c_long = 156;
    #[cfg(target_arch = "x86_64")]
    const SET_SCHEDULER: std::ffi::c_long = 144;
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    // SAFETY: SCHED_FIFO (1) for this thread, with the one int the structure is.
    unsafe {
        let priority = 50i32;
        let r = syscall(SET_SCHEDULER, 0, 1, &raw const priority);
        check(r == 0, "no real-time schedule for the sound");
    }
    // SAFETY: PR_SET_TIMERSLACK, one nanosecond, for this thread. No pointers.
    let r = unsafe { prctl(29, 1 as std::ffi::c_ulong) };
    check(r == 0, "sleeps end late");
    if lock {
        // SAFETY: MCL_CURRENT, no pointers.
        let r = unsafe { mlockall(1) };
        check(r == 0, "memory is not locked");
    }
    refused
}

static STOPPED: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: i32) {
    STOPPED.store(true, Ordering::Relaxed);
}

/// Makes an interrupt, a hang-up or a request to end set [`stopped`] and no more, so a player is
/// closed as it should be.
pub fn catch_signals() {
    // SIGHUP, SIGINT, SIGQUIT, SIGPIPE, SIGTERM.
    for n in [1, 2, 3, 13, 15] {
        // SAFETY: the handler only stores to an atomic.
        unsafe { signal(n, on_signal as *const () as usize) };
    }
}

/// Lets a program that prints into a closed pipe end quietly, as others do.
pub fn end_with_the_pipe() {
    // SAFETY: SIGPIPE gets its default action (SIG_DFL, 0) back, which Rust took.
    unsafe { signal(13, 0) };
}

/// Whether a signal has asked the program to end.
pub fn stopped() -> bool {
    STOPPED.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audigy::mock::{Card, stock};

    fn wait(p: &mut Player, what: &str, mut f: impl FnMut(&PlayerSnapshot) -> bool) {
        let from = Instant::now();
        while !f(p.snapshot()) {
            assert!(
                from.elapsed() < Duration::from_secs(20),
                "waiting for {what}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_snapshot_is_never_half_of_two() {
        let (mut w, mut r) = triple(PlayerSnapshot::new(AudioMode::Silent));
        let t = std::thread::spawn(move || {
            let mut s = PlayerSnapshot::new(AudioMode::Silent);
            for i in 1..=100_000u32 {
                s.serial = i;
                s.scope_at = i;
                s.scope[SCOPE - 1][1] = i as i16;
                w.publish(&s);
            }
        });
        let mut last = 0;
        while last < 100_000 {
            let s = r.latest();
            assert!(s.serial >= last && s.scope_at == s.serial);
            assert_eq!(s.scope[SCOPE - 1][1], s.serial as i16);
            last = s.serial;
        }
        t.join().unwrap();
    }

    #[test]
    fn commands_come_in_order_and_a_full_ring_says_so() {
        let (mut s, mut r) = ring();
        for i in 0..RING as u32 {
            assert!(s.send(Command::Play { song: i }));
        }
        assert!(!s.send(Command::Stop));
        assert_eq!(r.next(), Some(Command::Play { song: 0 }));
        assert!(s.send(Command::Stop));
        for i in 1..RING as u32 {
            assert_eq!(r.next(), Some(Command::Play { song: i }));
        }
        assert_eq!((r.next(), r.next()), (Some(Command::Stop), None));
    }

    #[test]
    fn a_player_plays_pauses_and_says_so() {
        let o = Options {
            audio: AudioChoice::Null,
            ..Options::default()
        };
        let mut p = Player::start(&o).unwrap();
        assert!(p.songs().len() >= 40);
        assert!(!p.songs().iter().any(|s| s.name.starts_with("orch")) || cfg!(feature = "orch"));
        let song = p.songs().iter().position(|s| s.name == "jane-7").unwrap();
        assert!(p.send(Command::Play { song: song as u32 }));
        wait(&mut p, "a sound", |s| s.vu.iter().any(|v| *v > 0.0));
        let bank = p.songs()[song].bank as i32;
        wait(&mut p, "the scope", |s| s.scope.iter().any(|x| x[0] != 0));
        let s = *p.snapshot();
        assert_eq!(
            (s.song, s.bank, s.playing, s.paused),
            (song as i32, bank, 1, 0)
        );
        assert!(s.tracks > 0 && s.steps > 0 && s.form_len > 0);
        assert_eq!(s.audio_mode().label(), "SILENT");
        p.send(Command::Pause(true));
        wait(&mut p, "the pause", |s| s.paused == 1);
        p.send(Command::ToggleMute(1));
        wait(&mut p, "the mute", |s| s.muted == 2);
        p.send(Command::Stop);
        wait(&mut p, "the end", |s| s.song == -1);
        // Nothing is left standing of a song that is not there.
        let s = *p.snapshot();
        assert_eq!(
            (s.bank, s.playing, s.paused, s.tracks, s.muted),
            (-1, 0, 0, 0, 0)
        );
        assert_eq!((s.form_pos, s.form_len, s.section, s.steps), (0, 0, 0, 0));
        assert!(s.elapsed_s == 0.0 && s.vu.iter().chain(&s.flash).all(|x| *x == 0.0));
        p.close().unwrap();
    }

    #[test]
    fn auto_takes_the_audigy_and_gives_it_back() {
        let card = Card::new(11);
        let state = std::env::temp_dir().join(format!("rt93-test-{}-player", std::process::id()));
        let o = Options {
            state: state.clone(),
            ..Options::default()
        };
        let kernel: Arc<dyn Kernel> = card.clone();
        let mut p = Player::start_on(&kernel, &o).unwrap();
        assert_eq!(p.mode().label(), "AUDIGY FX8010");
        p.send(Command::Play { song: 12 });
        wait(&mut p, "the scope", |s| s.scope.iter().any(|x| x[0] != 0));
        p.close().unwrap();
        assert_eq!(card.s.lock().unwrap().image, stock());
        assert_eq!(card.open_devices(), 0);
        // And without one that takes a program, or whose program is someone's own, mixes for
        // itself.
        let mut refusing = Card::new(11);
        Arc::get_mut(&mut refusing).unwrap().refuse = true;
        let mut own = stock();
        own.name = "by hand".into();
        for card in [refusing, Card::with(own)] {
            let before = card.s.lock().unwrap().image.clone();
            let kernel: Arc<dyn Kernel> = card.clone();
            let mut p = Player::start_on(&kernel, &o).unwrap();
            assert_eq!(p.mode().label(), "CPU SW");
            assert!(p.notes[0].contains("no Audigy effects"), "{:?}", p.notes);
            assert_eq!(card.s.lock().unwrap().master, 100);
            p.send(Command::Play { song: 12 });
            wait(&mut p, "the scope", |s| s.scope.iter().any(|x| x[0] != 0));
            // What the card has, and the limiter over it.
            let s = p.snapshot();
            assert!(s.latency as usize > LOOK, "{}", s.latency);
            p.close().unwrap();
            let s = card.s.lock().unwrap();
            assert!(s.image == before && s.master == 0);
        }
    }

    #[test]
    fn silence_from_the_start_is_silence() {
        let state = std::env::temp_dir().join(format!("rt93-test-{}-silent", std::process::id()));
        // Asked for before there is a player, or of it before there is a song.
        for (volume, then) in [(0.0, None), (0.9, Some(0.0))] {
            for audio in [AudioChoice::AudigyFx, AudioChoice::AlsaSw] {
                let card = Card::new(11);
                let o = Options {
                    audio,
                    volume,
                    state: state.clone(),
                    ..Options::default()
                };
                let kernel: Arc<dyn Kernel> = card.clone();
                let mut p = Player::start_on(&kernel, &o).unwrap();
                if let Some(v) = then {
                    p.send(Command::Master(v));
                }
                p.send(Command::Play { song: 12 });
                wait(&mut p, "some of it", |s| s.elapsed_s > 1.0);
                assert_eq!(p.snapshot().master, 0.0);
                if audio == AudioChoice::AudigyFx {
                    // The voices go to the card, and nothing comes out of it.
                    let heard = card.listen();
                    assert!(heard.len() > 48_000);
                    assert!(heard.iter().all(|x| *x == (0.0, 0.0)));
                }
                p.close().unwrap();
                let s = card.s.lock().unwrap();
                let loud = s.streams.iter().any(|s| s.data.iter().any(|x| *x != 0));
                assert_eq!(loud, audio == AudioChoice::AudigyFx);
            }
        }
    }

    #[test]
    fn a_card_that_is_not_left_as_it_was_is_told_of() {
        let state = std::env::temp_dir().join(format!("rt93-test-{}-left", std::process::id()));
        let card = Card::new(11);
        let o = Options {
            state: state.clone(),
            ..Options::default()
        };
        let kernel: Arc<dyn Kernel> = card.clone();
        let p = Player::start_on(&kernel, &o).unwrap();
        card.s.lock().unwrap().fail = Some((0, 14));
        let e = p.close().unwrap_err();
        assert!(e.to_string().contains("fx-restore"), "{e}");
        assert!(crate::audigy::restore(&kernel, &state).unwrap());
        assert_eq!(card.s.lock().unwrap().image, stock());
    }
}
