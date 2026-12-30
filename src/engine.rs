//! The mixer: the song's voices (and live audition voices) into one stereo stream, through
//! the shared reverb, tempo-synced echo, stereo chorus, DC blocker, and look-ahead limiter.

use std::collections::BTreeMap;
#[cfg(feature = "orch")]
use std::path::Path;

use crate::dsp::{Chorus, DcBlock, Echo, Limiter, Reverb, Rng};
#[cfg(feature = "orch")]
use crate::hall::Hall;
use crate::model::{Instrument, Library, Song};
use crate::seq::{LoopMode, Player, Snap, SongData};
use crate::voice::{Prepared, Voice};

/// The block size the engine mixes in.
pub const BLOCK: usize = 64;

/// What the fast voices leave for the effects: the dry pair, and what each effect is sent. The
/// sends are mono, the mean of the two sides, since that is all any of the effects reads. Each is
/// a whole number of cache lines, and begins on one.
#[cfg(feature = "p3")]
#[repr(C, align(32))]
pub struct Sends {
    pub l: [f32; BLOCK],
    pub r: [f32; BLOCK],
    pub reverb: [f32; BLOCK],
    pub echo: [f32; BLOCK],
    pub chorus: [f32; BLOCK],
}

#[cfg(feature = "p3")]
impl Sends {
    const ZERO: Sends = Sends {
        l: [0.0; BLOCK],
        r: [0.0; BLOCK],
        reverb: [0.0; BLOCK],
        echo: [0.0; BLOCK],
        chorus: [0.0; BLOCK],
    };

    /// Adds a track's bus at a gain that goes from `ramp.0` to `ramp.1` across the block.
    /// Returns its peak before the gain.
    pub(crate) fn add(
        &mut self,
        b: &crate::voice::fast::Bus,
        i: &Instrument,
        ramp: (f32, f32),
        n: usize,
    ) -> f32 {
        use crate::simd::peak;
        let mut loudest = 0.0f32;
        if b.mono {
            let m = &b.m[..n];
            let (gl, gr) = b.pan;
            loudest = peak(m) * gl.max(gr);
            let mid = 0.5 * (gl + gr);
            for (y, g) in [
                (&mut self.l, gl),
                (&mut self.r, gr),
                (&mut self.reverb, mid * i.send),
                (&mut self.echo, mid * i.echo),
                (&mut self.chorus, mid * i.chorus),
            ] {
                add_ramped(&mut y[..n], m, g, ramp);
            }
        }
        if b.wide {
            for (x, dry) in [(&b.l, &mut self.l), (&b.r, &mut self.r)] {
                loudest = loudest.max(peak(&x[..n]));
                add_ramped(&mut dry[..n], &x[..n], 1.0, ramp);
            }
            let mut m = crate::simd::Lined::<BLOCK>::ZERO;
            for (m, (l, r)) in m.iter_mut().zip(b.l.iter().zip(&b.r)) {
                *m = 0.5 * (l + r);
            }
            for (y, g) in [
                (&mut self.reverb, i.send),
                (&mut self.echo, i.echo),
                (&mut self.chorus, i.chorus),
            ] {
                add_ramped(&mut y[..n], &m[..n], g, ramp);
            }
        }
        loudest
    }

    /// The same for the eight buses the plain voice renderer fills.
    pub(crate) fn add_slow(&mut self, b: &[Vec<f32>; 8], ramp: (f32, f32), n: usize) {
        for (y, pair) in [
            (&mut self.reverb, &b[2..4]),
            (&mut self.echo, &b[4..6]),
            (&mut self.chorus, &b[6..8]),
        ] {
            for x in pair {
                add_ramped(&mut y[..n], &x[..n], 0.5, ramp);
            }
        }
        add_ramped(&mut self.l[..n], &b[0][..n], 1.0, ramp);
        add_ramped(&mut self.r[..n], &b[1][..n], 1.0, ramp);
    }
}

#[cfg(feature = "p3")]
fn add_ramped(y: &mut [f32], x: &[f32], g: f32, ramp: (f32, f32)) {
    if g == 0.0 {
        return;
    }
    if ramp.0 == ramp.1 {
        crate::simd::mix(y, x, g * ramp.0);
        return;
    }
    let by = (ramp.1 - ramp.0) * g / x.len() as f32;
    let mut a = ramp.0 * g;
    for (y, x) in y.iter_mut().zip(x) {
        a += by;
        *y += x * a;
    }
}

#[cfg(feature = "p3")]
fn scale(y: &mut [f32], ramp: (f32, f32)) {
    let by = (ramp.1 - ramp.0) / y.len() as f32;
    let mut a = ramp.0;
    for y in y {
        *y *= a;
        a += by;
    }
}

/// The loudest the mix may be: a little under full scale, so no converter clips.
pub const CEILING: f32 = 0.93;

const INSTRUMENTS_JSON: &str = include_str!("../data/instruments.json");
const SONGS_JSON: &[&str] = &[
    include_str!("../data/songs/jane-1.json"),
    include_str!("../data/songs/jane-2.json"),
    include_str!("../data/songs/jane-3.json"),
    include_str!("../data/songs/jane-4.json"),
    include_str!("../data/songs/jane-5.json"),
    include_str!("../data/songs/jane-6.json"),
    include_str!("../data/songs/jane-7.json"),
    include_str!("../data/songs/demo-1.json"),
    include_str!("../data/songs/demo-2.json"),
    include_str!("../data/songs/demo-3.json"),
    include_str!("../data/songs/demo-4.json"),
];

const MUSIC_INST: &str = include_str!("../data/music/instruments.toml");
const MUSIC_SONGS: &[&str] = &[
    include_str!("../data/music/1-hearthlight.toml"),
    include_str!("../data/music/2-assembly-hall.toml"),
    include_str!("../data/music/3-max-q.toml"),
    include_str!("../data/music/4-terminator.toml"),
    include_str!("../data/music/5-lantern.toml"),
    include_str!("../data/music/6-outpost.toml"),
    include_str!("../data/music/7-transfer-window.toml"),
    include_str!("../data/music/8-long-coast.toml"),
    include_str!("../data/music/9-night-side.toml"),
    include_str!("../data/music/10-iron-and-apogee.toml"),
    include_str!("../data/music/11-foundry-shift.toml"),
];

const BOOT2_INST: &str = "";
const BOOT2_SONGS: &[&str] = &[
    include_str!("../data/boot2/boot2-01-hearthlight.toml"),
    include_str!("../data/boot2/boot2-02-assembly-hall.toml"),
    include_str!("../data/boot2/boot2-03-max-q.toml"),
    include_str!("../data/boot2/boot2-04-terminator.toml"),
    include_str!("../data/boot2/boot2-05-lantern.toml"),
    include_str!("../data/boot2/boot2-06-outpost.toml"),
    include_str!("../data/boot2/boot2-07-transfer-window.toml"),
    include_str!("../data/boot2/boot2-08-long-coast.toml"),
    include_str!("../data/boot2/boot2-09-night-side.toml"),
    include_str!("../data/boot2/boot2-10-iron-and-apogee.toml"),
    include_str!("../data/boot2/boot2-11-foundry-shift.toml"),
    include_str!("../data/boot2/boot2-12-ratchet-seven.toml"),
    include_str!("../data/boot2/boot2-13-gravity-turn.toml"),
    include_str!("../data/boot2/boot2-14-the-small-blue-window.toml"),
    include_str!("../data/boot2/boot2-15-first-touchdown.toml"),
    include_str!("../data/boot2/boot2-16-solar-sail.toml"),
];

// The orchestral bank: `ens` ensembles, `body` resonances, and the stereo concert hall (`[stage]`).
#[cfg(feature = "orch")]
const O2_INST: &str = include_str!("../data/orch2/instruments.toml");
#[cfg(feature = "orch")]
const ORCH2_SONGS: &[&str] = &[
    include_str!("../data/orch2/orch2-00-throne-bench.toml"),
    include_str!("../data/orch2/orch2-01-the-long-road-home.toml"),
    include_str!("../data/orch2/orch2-02-the-windward-vale.toml"),
    include_str!("../data/orch2/orch2-03-the-high-bastion.toml"),
    include_str!("../data/orch2/orch2-04-throne-of-the-drowned-king.toml"),
    include_str!("../data/orch2/orch2-05-evening-divertimento.toml"),
    include_str!("../data/orch2/orch2-06-hearthlight.toml"),
    include_str!("../data/orch2/orch2-07-max-q.toml"),
    include_str!("../data/orch2/orch2-08-iron-and-apogee.toml"),
    include_str!("../data/orch2/orch2-09-the-small-blue-window.toml"),
    include_str!("../data/orch2/orch2-10-the-copper-flagon.toml"),
    include_str!("../data/orch2/orch2-11-the-ember-and-lute.toml"),
    include_str!("../data/orch2/orch2-12-first-touchdown.toml"),
    include_str!("../data/orch2/orch2-13-solar-sail.toml"),
];
// Instruments only: what the sampled bank plays where a recording is missing.
#[cfg(feature = "orch")]
const ORCH_INST: &str = include_str!("../data/orch/instruments.toml");

// The sketchbook: the `dx` and `va` voices and the pieces written for them.
const SKETCH_INST: &str = include_str!("../data/sketch/instruments.toml");
const SKETCH_SONGS: &[&str] = &[
    include_str!("../data/sketch/space-01-orbit-sunrise.toml"),
    include_str!("../data/sketch/space-02-lonely-relay.toml"),
    include_str!("../data/sketch/space-03-reentry.toml"),
    include_str!("../data/sketch/dwarf-01-forge-work-song.toml"),
    include_str!("../data/sketch/dwarf-02-mountain-hearth.toml"),
    include_str!("../data/sketch/demo-01-cracktro.toml"),
    include_str!("../data/sketch/demo-02-chip-arpeggio.toml"),
    include_str!("../data/sketch/demo-03-part-two.toml"),
    include_str!("../data/sketch/synth-01-night-shift-ballad.toml"),
    include_str!("../data/sketch/synth-02-launch-anthem.toml"),
];

#[derive(serde::Deserialize)]
struct InstrumentFile {
    #[serde(default)]
    instrument: Vec<Instrument>,
}

/// A Bootstrap song plays once unless it says `looped`. The songs already here loop.
fn music_song(text: &str) -> Song {
    read_song(text).unwrap_or_else(|e| panic!("a music file: {e}"))
}

pub fn read_song(text: &str) -> Result<Song, String> {
    let mut song: Song = toml::from_str(text).map_err(|e| e.to_string())?;
    let wrote_loop = text.lines().any(|l| {
        let t = l.trim();
        !t.starts_with('#') && t.starts_with("looped")
    });
    if !wrote_loop {
        song.looped = false;
    }
    song.space = text.lines().any(|l| l.trim() == "[fx]");
    Ok(song)
}

/// Which collection a song belongs to, for UI grouping.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SongBank {
    Jane,
    Demo,
    Bootstrap,
    Boot2,
    Orch,
    Orch2,
    Sketch,
    Custom,
}

impl SongBank {
    pub fn label(self) -> &'static str {
        match self {
            SongBank::Jane => "JANE",
            SongBank::Demo => "DEMO",
            SongBank::Bootstrap => "BOOT",
            SongBank::Boot2 => "BOOT2",
            SongBank::Orch => "ORCH1",
            SongBank::Orch2 => "ORCH2",
            SongBank::Sketch => "SKETCH",
            SongBank::Custom => "CUSTOM",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            SongBank::Orch2 => "ORCHESTRA v2 (SAMPLED)",
            SongBank::Boot2 => "BOOTSTRAP v2 (TUNED)",
            SongBank::Bootstrap => "PROJECT BOOTSTRAP",
            SongBank::Sketch => "SKETCHBOOK (DX / VA)",
            SongBank::Orch => "ORCHESTRA v1 (SYNTH)",
            SongBank::Demo => "DEMO SET",
            SongBank::Jane => "JANE SET",
            SongBank::Custom => "CUSTOM",
        }
    }

    pub fn for_song(name: &str, idx: usize) -> SongBank {
        if name.starts_with("jane-") {
            SongBank::Jane
        } else if matches!(name, "demo-1" | "demo-2" | "demo-3" | "demo-4") {
            SongBank::Demo
        } else if name.starts_with("orch2-") {
            SongBank::Orch2
        } else if name.starts_with("orch-") {
            SongBank::Orch
        } else if name.starts_with("boot2-") {
            SongBank::Boot2
        } else if idx < SONGS_JSON.len() + MUSIC_SONGS.len() {
            SongBank::Bootstrap
        } else if name.starts_with("space-")
            || name.starts_with("dwarf-")
            || name.starts_with("demo-")
            || name.starts_with("synth-")
        {
            SongBank::Sketch
        } else {
            SongBank::Custom
        }
    }
}

/// The instruments and the songs shipped with the tracker.
pub fn library() -> Library {
    let mut instruments: Vec<Instrument> =
        serde_json::from_str(INSTRUMENTS_JSON).expect("instruments.json");
    let extra: InstrumentFile = toml::from_str(MUSIC_INST).expect("instruments.toml");
    for inst in extra.instrument {
        if instruments.iter().all(|i| i.name != inst.name) {
            instruments.push(inst);
        }
    }
    let mut songs: Vec<Song> = SONGS_JSON
        .iter()
        .map(|s| serde_json::from_str::<Song>(s).expect("a song file"))
        .collect();
    songs.extend(MUSIC_SONGS.iter().copied().map(music_song));
    let mut lib = Library { instruments, songs };
    #[cfg(feature = "orch")]
    add_bank(&mut lib, ORCH_INST, &[]).expect("the orchestral bank");
    let sketch: Vec<String> = SKETCH_SONGS.iter().map(|s| s.to_string()).collect();
    add_bank(&mut lib, SKETCH_INST, &sketch).expect("the sketchbook");
    #[cfg(feature = "orch")]
    {
        let orch2: Vec<String> = ORCH2_SONGS.iter().map(|s| s.to_string()).collect();
        add_bank(&mut lib, O2_INST, &orch2).expect("sample bank");
    }
    if !BOOT2_SONGS.is_empty() || !BOOT2_INST.is_empty() {
        let boot2: Vec<String> = BOOT2_SONGS.iter().map(|s| s.to_string()).collect();
        add_bank(&mut lib, BOOT2_INST, &boot2).expect("bootstrap v2 bank");
    }
    lib
}

/// Adds a bank's instruments (never over one already there) and songs.
fn add_bank(lib: &mut Library, insts: &str, songs: &[String]) -> Result<(), String> {
    let extra: InstrumentFile =
        toml::from_str(insts).map_err(|e| format!("bank instruments: {e}"))?;
    for inst in extra.instrument {
        if lib.instruments.iter().all(|i| i.name != inst.name) {
            lib.instruments.push(inst);
        }
    }
    for text in songs {
        lib.songs.push(read_song(text)?);
    }
    Ok(())
}

#[cfg(feature = "orch")]
fn read_dir_bank_opt_insts(dir: &Path) -> Result<(String, Vec<String>), String> {
    let read = |p: &Path| std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()));
    let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension().is_some_and(|x| x == "toml")
                && p.file_name().is_some_and(|n| n != "instruments.toml")
        })
        .collect();
    files.sort();
    let mut songs = Vec::new();
    for f in &files {
        songs.push(read(f)?);
    }
    for (f, text) in files.iter().zip(&songs) {
        read_song(text).map_err(|e| format!("{}: {e}", f.display()))?;
    }
    let inst_path = dir.join("instruments.toml");
    let insts = if inst_path.is_file() {
        read(&inst_path)?
    } else {
        String::new()
    };
    Ok((insts, songs))
}

#[cfg(feature = "orch")]
fn read_dir_bank(dir: &Path) -> Result<(String, Vec<String>), String> {
    let read = |p: &Path| std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()));
    let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension().is_some_and(|x| x == "toml")
                && p.file_name().is_some_and(|n| n != "instruments.toml")
        })
        .collect();
    files.sort();
    let mut songs = Vec::new();
    for f in &files {
        songs.push(read(f)?);
    }
    for (f, text) in files.iter().zip(&songs) {
        read_song(text).map_err(|e| format!("{}: {e}", f.display()))?;
    }
    let insts = read(&dir.join("instruments.toml"))?;
    Ok((insts, songs))
}

#[cfg(feature = "orch")]
/// The library with the sketchbook (and sibling `../orch` bank if present) read from `dir` as
/// they are on disk, not as built in: for writing songs without a rebuild.
pub fn library_live(dir: &Path) -> Result<Library, String> {
    let mut lib = library();
    let o2: InstrumentFile = toml::from_str(O2_INST).map_err(|e| e.to_string())?;
    lib.instruments
        .retain(|i| !o2.instrument.iter().any(|j| j.name == i.name));
    let drop_songs = ORCH2_SONGS.len() + BOOT2_SONGS.len() + SKETCH_SONGS.len();
    lib.songs
        .truncate(lib.songs.len().saturating_sub(drop_songs));
    let orch_builtin: InstrumentFile = toml::from_str(ORCH_INST).map_err(|e| e.to_string())?;
    let sketch_builtin: InstrumentFile = toml::from_str(SKETCH_INST).map_err(|e| e.to_string())?;
    lib.instruments.retain(|i| {
        orch_builtin.instrument.iter().all(|s| s.name != i.name)
            && sketch_builtin.instrument.iter().all(|s| s.name != i.name)
    });
    if let Some(orch_dir) = dir.parent().map(|p| p.join("orch"))
        && orch_dir.is_dir()
    {
        let (insts, songs) = read_dir_bank(&orch_dir)?;
        add_bank(&mut lib, &insts, &songs)?;
    } else {
        add_bank(&mut lib, ORCH_INST, &[])?;
    }
    let (insts, songs) = read_dir_bank(dir)?;
    add_bank(&mut lib, &insts, &songs)?;
    if let Some(d) = dir.parent().map(|p| p.join("orch2")).filter(|p| p.is_dir()) {
        let (insts, songs) = read_dir_bank(&d)?;
        add_bank(&mut lib, &insts, &songs)?;
    } else {
        let orch2: Vec<String> = ORCH2_SONGS.iter().map(|s| s.to_string()).collect();
        add_bank(&mut lib, O2_INST, &orch2)?;
    }
    if let Some(d) = dir.parent().map(|p| p.join("boot2")).filter(|p| p.is_dir()) {
        let (insts, songs) = read_dir_bank_opt_insts(&d)?;
        add_bank(&mut lib, &insts, &songs)?;
    } else if !BOOT2_SONGS.is_empty() || !BOOT2_INST.is_empty() {
        let boot2: Vec<String> = BOOT2_SONGS.iter().map(|s| s.to_string()).collect();
        add_bank(&mut lib, BOOT2_INST, &boot2)?;
    }
    Ok(lib)
}

#[cfg(feature = "orch")]
/// Loads the library from disk if `data/sketch` exists relative to `cwd` or the manifest dir,
/// falling back gracefully to the embedded library.
pub fn library_from_disk_or_builtin() -> (Library, Option<std::path::PathBuf>) {
    let candidates = [
        std::path::PathBuf::from("data/sketch"),
        std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/data/sketch")),
    ];
    for dir in candidates {
        if dir.is_dir()
            && let Ok(lib) = library_live(&dir)
        {
            return (lib, Some(dir));
        }
    }
    (library(), None)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Acoustic {
    Room,
    Space,
    #[cfg(feature = "orch")]
    Hall,
    #[cfg(feature = "orch")]
    Hall2,
}

pub struct Engine {
    #[cfg(feature = "orch")]
    conv: Option<crate::conv::Conv>,
    pub asset_errors: Vec<String>,
    pub reduction: f32,
    pub missing: Option<(usize, i32, &'static str)>,
    originals: Vec<Instrument>,
    pub sr: f32,
    seed: u32,
    insts: Vec<Prepared>,
    songs: Vec<SongData>,
    players: Vec<Player>,
    /// Live keyboard / instrument audition voices.
    audition: Vec<Voice>,
    audition_rng: Rng,
    audition_born: u64,
    loop_mode: LoopMode,
    tempo_scale: f32,
    transpose: i32,
    /// The effects, but for an engine that only runs the Pentium III's or the sound card's.
    plain: Option<Box<Plain>>,
    /// The stereo concert hall for songs with `[stage]`.
    #[cfg(feature = "orch")]
    hall: Hall,
    /// Which room the last front song played in: its tail rings out there after it ends.
    room: Acoustic,
    vol: [f32; 2],
    vol_want: [f32; 2],
    now: u64,
    bufs: Vec<Vec<f32>>,
    /// The Pentium III's effects and buses, once [`Engine::set_fast`] asks for them.
    #[cfg(feature = "p3")]
    fast: Option<Box<Fast>>,
    /// Whether the fast voices made the last block: what a voice remembers is laid out one way
    /// for them and another for the plain ones.
    #[cfg(feature = "p3")]
    by_fast: bool,
    #[cfg(feature = "p3")]
    fx_want: crate::fx8010::Settings,
}

/// The desktop's effects.
struct Plain {
    reverb: Reverb,
    /// The longer tail, the ping-pong echo and the chorus the Bootstrap songs send to.
    space: Reverb,
    echo: Echo,
    chorus: Chorus,
    dc: [DcBlock; 2],
    limiter: Limiter,
}

impl Plain {
    fn new(sr: f32) -> Box<Plain> {
        Box::new(Plain {
            reverb: Reverb::new(sr, 2.4, 1.25),
            space: Reverb::space(sr, 6.0),
            echo: Echo::new(sr),
            chorus: Chorus::new(sr),
            dc: [DcBlock::new(sr); 2],
            limiter: Limiter::new(sr, CEILING),
        })
    }
}

#[cfg(feature = "p3")]
struct Fast {
    sends: Sends,
    kit: crate::voice::fast::Kit,
    buses: crate::voice::fast::Buses,
    /// None until a block is mixed here: with the sound card's effects none ever is, and there
    /// is half a megabyte of delay lines in these.
    fx: Option<crate::fastfx::FastFx>,
}

#[cfg(feature = "p3")]
impl Fast {
    fn new() -> Box<Fast> {
        Box::new(Fast {
            sends: Sends::ZERO,
            kit: Default::default(),
            buses: Default::default(),
            fx: None,
        })
    }
}

impl Engine {
    fn prepare(&mut self, ids: Vec<usize>) {
        let mut manifests = BTreeMap::new();
        for i in ids {
            let Some(orig) = self.originals.get(i) else {
                continue;
            };
            let Some(spec) = &orig.sample else { continue };
            if self.insts[i].zones.is_some() {
                continue;
            }
            if let Some(zones) = self
                .insts
                .iter()
                .find(|p| {
                    p.zones.is_some()
                        && p.inst
                            .sample
                            .as_ref()
                            .is_some_and(|s| s.pack == spec.pack && s.id == spec.id)
                })
                .and_then(|p| p.zones.clone())
            {
                self.insts[i].zones = Some(zones);
                continue;
            }
            let mut prep = Prepared::new(orig.clone());
            let pack = manifests
                .entry(spec.pack.clone())
                .or_insert_with(|| crate::pack::Manifest::open(&spec.pack));
            let result = pack
                .as_ref()
                .map_err(Clone::clone)
                .and_then(|(dir, m)| m.load(dir, spec));
            match result {
                Ok(z) => prep.zones = Some(z),
                Err(e) => {
                    self.asset_errors
                        .push(format!("{}: {e}, fallback {}", orig.name, spec.fallback));
                    if let Some(f) = self.originals.iter().find(|f| f.name == spec.fallback) {
                        prep = Prepared::new(f.clone());
                        prep.inst.sample = Some(spec.clone());
                    }
                }
            }
            self.insts[i] = prep;
        }
    }
    fn setup(&mut self, song: usize) {
        self.missing = None;
        self.asset_errors.clear();
        let ids = self.songs[song]
            .tracks
            .iter()
            .flat_map(|t| t.insts.iter().copied())
            .collect();
        self.prepare(ids);
        #[cfg(feature = "orch")]
        if let Some(h) = &self.songs[song].hall {
            let c = crate::conv::Conv::hall(h, self.sr);
            if h.ir.is_some() && !c.measured {
                self.asset_errors
                    .push(format!("missing or invalid IR {:?}, procedural hall", h.ir))
            }
            self.conv = Some(c);
        }
    }

    /// Prepares every instrument and song of `lib` at `sr`. `seed` picks pattern alts, drift
    /// notes and which instrument a track uses when it has alternatives.
    pub fn new(lib: &Library, sr: f32, seed: u32) -> Engine {
        let insts: Vec<Prepared> = lib.instruments.iter().cloned().map(Prepared::new).collect();
        let by_name: BTreeMap<&str, usize> = lib
            .instruments
            .iter()
            .enumerate()
            .map(|(i, x)| (x.name.as_str(), i))
            .collect();
        let songs: Vec<SongData> = lib
            .songs
            .iter()
            .map(|s| SongData::new(s, &|n: &str| by_name.get(n).copied().unwrap_or(0)))
            .collect();
        Engine {
            #[cfg(feature = "orch")]
            conv: None,
            asset_errors: vec![],
            originals: lib.instruments.clone(),
            reduction: 0.,
            missing: None,
            sr,
            seed,
            insts,
            songs,
            players: Vec::with_capacity(8),
            audition: Vec::with_capacity(16),
            audition_rng: Rng::new(seed ^ 0x51a7_cafe),
            audition_born: 0,
            loop_mode: LoopMode::SongDefault,
            tempo_scale: 1.0,
            transpose: 0,
            plain: Some(Plain::new(sr)),
            #[cfg(feature = "orch")]
            hall: Hall::new(sr),
            room: Acoustic::Room,
            vol: [0.9, 1.0],
            vol_want: [0.9, 1.0],
            now: 0,
            bufs: vec![vec![0.0; BLOCK]; 8],
            #[cfg(feature = "p3")]
            fast: None,
            #[cfg(feature = "p3")]
            by_fast: false,
            #[cfg(feature = "p3")]
            fx_want: Default::default(),
        }
    }

    /// Hot-reloads all instruments and songs without dropping the audio stream.
    pub fn reload_library(&mut self, lib: &Library) {
        self.originals = lib.instruments.clone();
        self.insts = lib.instruments.iter().cloned().map(Prepared::new).collect();
        let by_name: BTreeMap<&str, usize> = lib
            .instruments
            .iter()
            .enumerate()
            .map(|(i, x)| (x.name.as_str(), i))
            .collect();
        self.songs = lib
            .songs
            .iter()
            .map(|s| SongData::new(s, &|n: &str| by_name.get(n).copied().unwrap_or(0)))
            .collect();
        for p in &mut self.players {
            if let Some(sd) = self.songs.get(p.song) {
                p.sync_song(sd, self.sr);
            } else {
                p.fade(0.0, 40.0, self.sr);
            }
        }
        self.audition.clear();
        if let Some(i) = self.front_player().map(|p| p.song) {
            self.setup(i)
        }
    }

    /// Live-updates a single compiled song (preserving playhead & mute/solo state).
    pub fn update_song(&mut self, idx: usize, data: SongData) {
        if let Some(slot) = self.songs.get_mut(idx) {
            let hall_changed = slot.hall != data.hall;
            *slot = data;
            let sr = self.sr;
            for p in &mut self.players {
                if p.song == idx {
                    p.sync_song(slot, sr);
                }
            }
            if self.front_player().is_some_and(|p| p.song == idx) {
                if hall_changed {
                    self.setup(idx)
                } else {
                    let ids = self.songs[idx]
                        .tracks
                        .iter()
                        .flat_map(|t| t.insts.iter().copied())
                        .collect();
                    self.prepare(ids);
                }
            }
        }
    }

    /// Appends a new compiled song to the engine and returns its index.
    pub fn add_song(&mut self, data: SongData) -> usize {
        let idx = self.songs.len();
        self.songs.push(data);
        idx
    }

    /// Live-updates an instrument (rebuilds its tables cleanly).
    pub fn update_instrument(&mut self, idx: usize, inst: Instrument) {
        if let Some(slot) = self.insts.get_mut(idx) {
            self.originals[idx] = inst.clone();
            *slot = Prepared::new(inst);
            self.prepare(vec![idx]);
        }
    }

    pub fn set_seed(&mut self, seed: u32) {
        self.seed = seed;
    }

    pub fn seed(&self) -> u32 {
        self.seed
    }

    pub fn master(&self) -> f32 {
        self.vol_want[0]
    }

    pub fn set_master(&mut self, v: f32) {
        self.vol_want[0] = v.clamp(0.0, 1.0);
    }

    pub fn loop_mode(&self) -> LoopMode {
        self.loop_mode
    }

    pub fn set_loop_mode(&mut self, mode: LoopMode) {
        self.loop_mode = mode;
        if let Some(p) = self.front_player_mut() {
            p.set_loop_mode(mode);
        }
    }

    pub fn tempo_scale(&self) -> f32 {
        self.tempo_scale
    }

    pub fn set_tempo_scale(&mut self, scale: f32) {
        let clamped = scale.clamp(0.5, 2.0);
        self.tempo_scale = clamped;
        if let Some(p) = self.front_player_mut() {
            p.set_tempo_scale(clamped);
        }
    }

    pub fn transpose(&self) -> i32 {
        self.transpose
    }

    pub fn set_transpose(&mut self, semis: i32) {
        let clamped = semis.clamp(-12, 12);
        self.transpose = clamped;
        if let Some(p) = self.front_player_mut() {
            p.set_transpose(clamped);
        }
    }

    fn front_player(&self) -> Option<&Player> {
        self.players.iter().rev().find(|p| p.target() > 0.0)
    }

    fn front_player_mut(&mut self) -> Option<&mut Player> {
        self.players.iter_mut().rev().find(|p| p.target() > 0.0)
    }

    /// Resets playback and acoustic tails while keeping prepared instruments and loaded sample
    /// zones in memory (used by `stems` to avoid reloading sample packs for every track).
    pub fn reset_for_render(&mut self) {
        let sr = self.sr;
        self.players.clear();
        self.audition.clear();
        self.reduction = 0.0;
        self.missing = None;
        self.now = 0;
        self.plain = self.plain.is_some().then(|| Plain::new(sr));
        #[cfg(feature = "orch")]
        {
            self.hall = Hall::new(sr);
        }
        #[cfg(feature = "p3")]
        if let Some(fast) = &mut self.fast {
            *fast = Fast::new();
        }
    }

    /// Renders with the Pentium III's voices and effects (`docs/p3.md`) from here on, or with
    /// the desktop's. The same notes either way.
    ///
    /// The effects it changes to begin empty, and the voices that are sounding are cut (see
    /// [`Engine::voices_by`]): change before a song, not in it.
    #[cfg(feature = "p3")]
    pub fn set_fast(&mut self, on: bool) {
        if on == self.fast.is_some() {
            return;
        }
        self.fast = on.then(Fast::new);
        self.plain = (!on).then(|| Plain::new(self.sr));
        // Now, and not at the next block, so that a note struck in between is kept.
        self.voices_by(on);
    }

    /// Before a block: says which voices are to make it. A half-band filter's history, and the
    /// place in the stereo field a filter's state is for, are not the same thing to the fast and
    /// the plain ones, so a voice begun by either is not handed to the other but ended. The songs
    /// go on, and their next notes are the new kind's.
    #[cfg(feature = "p3")]
    fn voices_by(&mut self, fast: bool) {
        if self.by_fast != fast {
            self.by_fast = fast;
            for p in &mut self.players {
                p.cut();
            }
            self.audition.clear();
        }
    }

    /// The master volume at once, without the glide of [`Engine::set_master`]: for before there
    /// is anything to hear.
    #[cfg(feature = "p3")]
    pub fn start_master(&mut self, v: f32) {
        self.set_master(v);
        self.vol[0] = self.vol_want[0];
    }

    #[cfg(feature = "p3")]
    pub fn fast(&self) -> bool {
        self.fast.is_some()
    }

    /// Starts `song` from the top. A song already ringing fades out under it.
    pub fn play(&mut self, song: usize) {
        self.play_from(song, 0, 0);
    }

    /// Starts `song` at `(form_pos, step)`. If the same song is already in front, preserves its
    /// mute/solo state while restarting cleanly.
    pub fn play_from(&mut self, song: usize, form_pos: usize, step: u32) {
        if song >= self.songs.len() {
            return;
        }
        self.setup(song);
        let prev_ms = self
            .front_player()
            .filter(|p| p.song == song)
            .map(|p| (p.muted.clone(), p.solo.clone()));
        for p in &mut self.players {
            if p.target() > 0.0 {
                p.fade(0.0, 90.0, self.sr);
            }
        }
        let mut p = Player::new(song, &self.songs[song], self.seed, self.now, self.sr);
        p.set_loop_mode(self.loop_mode);
        p.set_tempo_scale(self.tempo_scale);
        p.set_transpose(self.transpose);
        if let Some((m, s)) = prev_ms {
            for (i, v) in m.into_iter().enumerate() {
                if let Some(dst) = p.muted.get_mut(i) {
                    *dst = v;
                }
            }
            for (i, v) in s.into_iter().enumerate() {
                if let Some(dst) = p.solo.get_mut(i) {
                    *dst = v;
                }
            }
        }
        if form_pos > 0 || step > 0 {
            p.seek(&self.songs[song], form_pos, step, self.now, self.sr);
        }
        self.players.push(p);
    }

    /// Seeks the currently active song to `(form_pos, step)`.
    pub fn seek(&mut self, form_pos: usize, step: u32) {
        let now = self.now;
        let sr = self.sr;
        if let Some(p) = self.players.iter_mut().rev().find(|p| p.target() > 0.0)
            && let Some(data) = self.songs.get(p.song)
        {
            p.seek(data, form_pos, step, now, sr);
        }
    }

    pub fn set_paused(&mut self, paused: bool) {
        let now = self.now;
        let sr = self.sr;
        if let Some(p) = self.front_player_mut() {
            p.set_paused(paused, now, sr);
        }
    }

    pub fn toggle_pause(&mut self) {
        let paused = self.paused();
        self.set_paused(!paused);
    }

    pub fn paused(&self) -> bool {
        self.front_player().is_some_and(|p| p.paused)
    }

    pub fn toggle_mute(&mut self, track: usize) {
        let sr = self.sr;
        if let Some(p) = self.front_player_mut() {
            let cur = p.muted.get(track).copied().unwrap_or(false);
            p.set_track_mute(track, !cur, sr);
        }
    }

    pub fn toggle_solo(&mut self, track: usize) {
        if let Some(p) = self.front_player_mut() {
            let cur = p.solo.get(track).copied().unwrap_or(false);
            p.set_track_solo(track, !cur);
        }
    }

    pub fn clear_mute_solo(&mut self) {
        if let Some(p) = self.front_player_mut() {
            p.clear_mute_solo();
        }
    }

    /// Enables per-track squared-energy metering on the active player (used by `qa --sections`
    /// and `balance` for single-pass per-section stem balance).
    pub fn enable_track_meters(&mut self) {
        if let Some(p) = self.front_player_mut() {
            let n = p.track_peaks.len();
            p.track_energy = Some(vec![0.0; n]);
        }
    }

    /// Drains and resets the active player's per-track squared-energy counters since the last call.
    pub fn take_track_energy(&mut self) -> Vec<f64> {
        if let Some(p) = self.front_player_mut()
            && let Some(e) = &mut p.track_energy
        {
            let out = e.clone();
            e.fill(0.0);
            return out;
        }
        Vec::new()
    }

    /// Returns and resets the peak limiter gain reduction since the last call.
    pub fn take_reduction(&mut self) -> f32 {
        let r = self.reduction;
        self.reduction = 0.0;
        r
    }

    /// Triggers a live audition note on `inst` (for QWERTY keyboard jamming & Synth Lab).
    pub fn audition_on(&mut self, inst: usize, midi: i32, vel: f32) {
        if inst >= self.insts.len() {
            return;
        }
        // Release any previous held voice on the same MIDI pitch.
        for v in &mut self.audition {
            if v.midi == midi && !v.is_stolen() {
                v.release();
            }
        }
        if self.audition.iter().filter(|v| !v.is_stolen()).count() >= 16
            && let Some(old) = self
                .audition
                .iter_mut()
                .filter(|v| !v.is_stolen())
                .min_by_key(|v| v.born)
        {
            old.steal(self.sr);
        }
        self.audition_born += 1;
        self.prepare(vec![inst]);
        let prep = &self.insts[inst];
        let is_drum = matches!(
            prep.inst.voice,
            crate::model::VoiceKind::Drum | crate::model::VoiceKind::Noise
        );
        let hz = if is_drum && midi == 60 {
            prep.inst.hz.max(30.0)
        } else {
            crate::dsp::midi_hz(midi as f32)
        };
        let seed = self.audition_rng.next_u32();
        let song_s = self.now as f32 / self.sr;
        let gate = if is_drum {
            Some((0.35 * self.sr) as u32)
        } else {
            None
        };
        let voice = Voice::new(
            prep,
            inst,
            self.audition_born,
            hz,
            vel.clamp(0.1, 1.3),
            0.0,
            0,
            gate,
            self.sr,
            seed,
            song_s,
        )
        .with_midi(midi);
        self.audition.push(voice);
    }

    /// Releases a held audition note by MIDI pitch.
    pub fn audition_off(&mut self, midi: i32) {
        for v in &mut self.audition {
            if v.midi == midi {
                v.release();
            }
        }
    }

    /// Triggers a short preview note (auto-gated after `ms`) for clicking pattern cells or pads.
    pub fn audition_hit(&mut self, inst: usize, midi: i32, vel: f32, ms: f32) {
        if inst >= self.insts.len() {
            return;
        }
        if self.audition.iter().filter(|v| !v.is_stolen()).count() >= 16
            && let Some(old) = self
                .audition
                .iter_mut()
                .filter(|v| !v.is_stolen())
                .min_by_key(|v| v.born)
        {
            old.steal(self.sr);
        }
        self.audition_born += 1;
        self.prepare(vec![inst]);
        let prep = &self.insts[inst];
        let hz = crate::dsp::midi_hz(midi as f32);
        let seed = self.audition_rng.next_u32();
        let song_s = self.now as f32 / self.sr;
        let gate = Some(((ms.max(40.0) * 0.001 * self.sr) as u32).max(64));
        let voice = Voice::new(
            prep,
            inst,
            self.audition_born,
            hz,
            vel.clamp(0.1, 1.3),
            0.0,
            0,
            gate,
            self.sr,
            seed,
            song_s,
        )
        .with_midi(midi);
        self.audition.push(voice);
    }

    /// Cuts all live audition notes cleanly.
    pub fn audition_panic(&mut self) {
        for v in &mut self.audition {
            v.steal(self.sr);
        }
    }

    /// Fades the music out.
    pub fn stop(&mut self) {
        for p in &mut self.players {
            if p.target() > 0.0 {
                p.fade(0.0, 220.0, self.sr);
            }
        }
    }

    pub fn playing(&self) -> bool {
        self.players.iter().any(|p| p.target() > 0.0)
    }

    /// The audible song's playhead.
    pub fn playhead(&self) -> Option<Snap> {
        let p = self.front_player()?;
        Some(p.snapshot(&self.songs[p.song], self.sr))
    }

    /// The song in front as a snapshot tells of it; with none, no song and nothing of the last
    /// but the voices still ringing.
    #[cfg(feature = "p3")]
    pub fn fill_snapshot(&self, s: &mut crate::player::PlayerSnapshot) {
        match self.front_player() {
            Some(p) => p.fill(&self.songs[p.song], self.sr, s),
            None => {
                s.song = -1;
                s.playing = 0;
                s.paused = 0;
                (s.form_pos, s.form_len, s.section) = (0, 0, 0);
                (s.step, s.steps, s.loops) = (0, 0, 0);
                s.voices = self.players.iter().map(|p| p.sounding() as u32).sum();
                s.tracks = 0;
                s.elapsed_s = 0.0;
                (s.muted, s.soloed) = (0, 0);
                s.vu.fill(0.0);
                s.flash.fill(0.0);
            }
        }
    }

    /// Fills `out`, interleaved stereo.
    pub fn render(&mut self, out: &mut [f32]) {
        for chunk in out.chunks_mut(BLOCK * 2) {
            self.block(chunk);
        }
    }

    /// Renders `secs` of whatever is playing, interleaved stereo.
    pub fn render_secs(&mut self, secs: f32) -> Vec<f32> {
        let mut v = vec![0.0; (secs * self.sr) as usize * 2];
        self.render(&mut v);
        v
    }

    /// Every voice of a block into the dry pair and the sends, the volumes applied.
    #[cfg(feature = "p3")]
    fn gather(&mut self, n: usize) {
        let Some(fast) = &mut self.fast else { return };
        fast.sends = Sends::ZERO;
        for p in &mut self.players {
            if let Some(song) = self.songs.get(p.song) {
                let desk = (&mut fast.kit, &mut fast.buses);
                p.render_fast(song, &self.insts, self.now, n, &mut fast.sends, desk);
            }
        }
        if !self.audition.is_empty() {
            fast.buses.clear();
            for v in &mut self.audition {
                if let Some(prep) = self.insts.get(v.inst) {
                    v.render_fast(prep, self.sr, n, &mut fast.kit, &mut fast.buses);
                }
            }
            for b in fast.buses.used() {
                fast.sends.add(b, &self.insts[b.inst].inst, (1.0, 1.0), n);
            }
            let sends = &mut fast.sends;
            fast.kit.take_slow(n, |b| sends.add_slow(b, (1.0, 1.0), n));
            self.audition.retain(|v| !v.done());
        }
        self.players.retain(|p| !p.finished());
        self.now += n as u64;
    }

    /// Moves the volumes on by a block: what they were and what they are.
    #[cfg(feature = "p3")]
    fn volumes(&mut self) -> [(f32, f32); 2] {
        let prev = self.vol;
        for i in 0..2 {
            self.vol[i] += (self.vol_want[i] - self.vol[i]) * 0.05;
        }
        [(prev[0], self.vol[0]), (prev[1], self.vol[1])]
    }

    /// [`Engine::block`] by the fast voices and effects.
    #[cfg(feature = "p3")]
    fn block_fast(&mut self, out: &mut [f32]) {
        let n = out.len() / 2;
        let space = self.front_space();
        self.gather(n);
        let [master, music] = self.volumes();
        let sr = self.sr;
        let Some(fast) = &mut self.fast else { return };
        let (fx, s) = (&mut fast.fx, &mut fast.sends);
        let fx = fx.get_or_insert_with(|| crate::fastfx::FastFx::new(sr));
        let (l, r) = (&mut s.l[..n], &mut s.r[..n]);
        if space {
            fx.chorus.run(&s.chorus[..n], l, r);
            let mut el = crate::simd::Lined::<BLOCK>::ZERO;
            let mut er = el;
            fx.echo.run(&s.echo[..n], &mut el[..n], &mut er[..n]);
            for i in 0..n {
                l[i] += el[i];
                r[i] += er[i];
                // The echoes go into the space too, so a ping fades into the distance.
                s.reverb[i] += 0.2 * (el[i] + er[i]);
            }
            fx.space.run(&s.reverb[..n], 1.0, l, r);
            let g = (music.0 * master.0, music.1 * master.1);
            scale(l, g);
            scale(r, g);
        } else {
            for x in [&mut *l, &mut *r, &mut s.reverb[..n]] {
                scale(x, music);
            }
            fx.room.run(&s.reverb[..n], 1.0, l, r);
            scale(l, master);
            scale(r, master);
        }
        for (x, dc) in [&mut *l, &mut *r].into_iter().zip(&mut fx.dc) {
            for x in x.iter_mut() {
                *x = dc.run(*x);
            }
        }
        fx.limiter.run(l, r);
        self.reduction = self.reduction.max(1.0 - fx.limiter.gain());
        for ((o, l), r) in out.chunks_exact_mut(2).zip(l).zip(r) {
            o[0] = *l;
            o[1] = *r;
        }
    }

    /// Fills the four stereo streams the sound card's own effects play (`fx8010`): dry, reverb,
    /// echo and chorus, interleaved, `frames` of each. No effect runs here, and the master volume
    /// is not in them: it is the card's to apply, after the tails its effects make
    /// ([`Engine::fx_settings`]).
    #[cfg(feature = "p3")]
    pub fn render_sends(&mut self, out: &mut [Vec<i16>; 4]) {
        use crate::fx8010::{DRY_SCALE, SEND_SCALE};
        use crate::simd::to_i16;
        self.set_fast(true);
        self.voices_by(true);
        let frames = out[0].len() / 2;
        let mut at = 0;
        while at < frames {
            let n = BLOCK.min(frames - at);
            let space = self.settle_room();
            self.gather(n);
            let [_, music] = self.volumes();
            let g = |scale: f32| {
                let k = 32_768.0 * scale;
                (music.0 * k, music.1 * k)
            };
            let Some(fast) = &mut self.fast else { return };
            let s = &mut fast.sends;
            if !space {
                // The room has no echo and no chorus.
                s.echo[..n].fill(0.0);
                s.chorus[..n].fill(0.0);
            }
            let to = 2 * at..2 * (at + n);
            for x in [&mut s.l, &mut s.r] {
                scale(&mut x[..n], g(DRY_SCALE));
            }
            for x in [&mut s.reverb, &mut s.echo, &mut s.chorus] {
                scale(&mut x[..n], g(SEND_SCALE));
            }
            let [dry, rest @ ..] = out;
            to_i16(&s.l[..n], &s.r[..n], &mut dry[to.clone()]);
            for (out, x) in rest.iter_mut().zip([&s.reverb, &s.echo, &s.chorus]) {
                to_i16(&x[..n], &x[..n], &mut out[to.clone()]);
            }
            at += n;
        }
    }

    /// What the card's effects are to be set to for the song in front, and the master volume.
    #[cfg(feature = "p3")]
    pub fn fx_settings(&self) -> crate::fx8010::Settings {
        crate::fx8010::Settings {
            level: self.vol_want[0],
            ..self.fx_want
        }
    }

    /// Takes the room of the last song in front, and says whether it is the space.
    #[cfg(feature = "p3")]
    fn settle_room(&mut self) -> bool {
        if let Some(p) = self.players.iter().rev().find(|p| p.target() > 0.0) {
            let song = &self.songs[p.song];
            let w = &mut self.fx_want;
            w.space = song.space;
            self.room = if song.space {
                w.reverb_s = song.fx.reverb_s;
                w.echo_s = song.fx.echo_steps * song.step_ticks as f32 / 60.0 / self.tempo_scale;
                w.echo_feedback = song.fx.echo_feedback;
                w.echo_tone = song.fx.echo_tone;
                Acoustic::Space
            } else {
                Acoustic::Room
            };
        }
        self.room == Acoustic::Space
    }

    /// Whether the last song in front plays in the space, its echo and space set as it asks.
    #[cfg(feature = "p3")]
    fn front_space(&mut self) -> bool {
        let space = self.settle_room();
        let w = self.fx_want;
        if space && let Some(fast) = &mut self.fast {
            let sr = self.sr;
            let fx = &mut fast.fx;
            let fx = fx.get_or_insert_with(|| crate::fastfx::FastFx::new(sr));
            fx.space.set_t60(w.reverb_s);
            fx.echo.set(w.echo_s, w.echo_feedback, w.echo_tone);
        }
        space
    }

    /// Whether everything playing is something the fast path plays.
    #[cfg(feature = "p3")]
    fn all_fast(&self) -> bool {
        self.fast.is_some()
            && self
                .players
                .iter()
                .all(|p| p.fast() && self.songs.get(p.song).is_none_or(|s| s.stage.is_none()))
    }

    fn block(&mut self, out: &mut [f32]) {
        #[cfg(feature = "p3")]
        {
            let fast = self.all_fast();
            self.voices_by(fast);
            if fast {
                return self.block_fast(out);
            }
        }
        let n = out.len() / 2;
        let sr = self.sr;
        let fx = &mut **self.plain.get_or_insert_with(|| Plain::new(sr));
        // The song in front sets the acoustic space. A song without one keeps the room.
        if let Some(p) = self.players.iter().rev().find(|p| p.target() > 0.0) {
            let song = &self.songs[p.song];
            #[cfg(feature = "orch")]
            let concert = if song.hall.is_some() && self.conv.is_some() {
                self.room = Acoustic::Hall2;
                true
            } else if let Some(stage) = song.stage {
                self.hall.set(&stage);
                let echo_s = song.fx.echo_steps * song.step_ticks as f32 / 60.0 / self.tempo_scale;
                fx.echo
                    .set(echo_s, song.fx.echo_feedback, song.fx.echo_tone);
                self.room = Acoustic::Hall;
                true
            } else {
                false
            };
            #[cfg(not(feature = "orch"))]
            let concert = false;
            if concert {
            } else if song.space {
                fx.space.set_t60(song.fx.reverb_s);
                let echo_s = song.fx.echo_steps * song.step_ticks as f32 / 60.0 / self.tempo_scale;
                fx.echo
                    .set(echo_s, song.fx.echo_feedback, song.fx.echo_tone);
                self.room = Acoustic::Space;
            } else {
                self.room = Acoustic::Room;
            }
        }
        let room = self.room;
        for b in &mut self.bufs {
            b[..n].fill(0.0);
        }
        let [ml, mr, msl, msr, mel, mer, mcl, mcr] = &mut self.bufs[..] else {
            unreachable!()
        };
        let (ml, mr, msl, msr, mel, mer, mcl, mcr) = (
            &mut ml[..n],
            &mut mr[..n],
            &mut msl[..n],
            &mut msr[..n],
            &mut mel[..n],
            &mut mer[..n],
            &mut mcl[..n],
            &mut mcr[..n],
        );
        for p in &mut self.players {
            if let Some(song) = self.songs.get(p.song) {
                p.render(
                    song,
                    &self.insts,
                    self.now,
                    self.sr,
                    [ml, mr, msl, msr, mel, mer, mcl, mcr],
                );
                self.missing = self.missing.or(p.missing.take());
            }
        }
        for v in &mut self.audition {
            if v.inst < self.insts.len() {
                v.render(
                    &self.insts[v.inst],
                    self.sr,
                    [ml, mr, msl, msr, mel, mer, mcl, mcr],
                );
            }
        }
        self.audition.retain(|v| !v.done());
        self.players.retain(|p| !p.finished());
        let prev = self.vol;
        for i in 0..2 {
            self.vol[i] += (self.vol_want[i] - self.vol[i]) * 0.05;
        }
        for k in 0..n {
            let t = k as f32 / n as f32;
            let master = prev[0] + (self.vol[0] - prev[0]) * t;
            let music = prev[1] + (self.vol[1] - prev[1]) * t;
            let (l, r) = match room {
                #[cfg(feature = "orch")]
                Acoustic::Hall2 => {
                    let [a, b] = self.conv.as_mut().unwrap().run((msl[k] + msr[k]) * 0.5);
                    let warm = |x: f32| x / (1. + 0.06 * x * x).sqrt() * master * music;
                    (warm(ml[k] + a), warm(mr[k] + b))
                }
                #[cfg(feature = "orch")]
                Acoustic::Hall => {
                    let (cl, cr) = fx.chorus.run(mcl[k], mcr[k]);
                    let (el, er) = fx.echo.run(mel[k], mer[k]);
                    let (wl, wr) = self.hall.run(msl[k] + 0.4 * el, msr[k] + 0.4 * er);
                    (
                        (ml[k] + cl + el + wl) * music * master,
                        (mr[k] + cr + er + wr) * music * master,
                    )
                }
                Acoustic::Space => {
                    let (cl, cr) = fx.chorus.run(mcl[k], mcr[k]);
                    let (el, er) = fx.echo.run(mel[k], mer[k]);
                    // The echoes go into the space too, so a ping fades into the distance.
                    let (wl, wr) = fx.space.run(msl[k] + 0.4 * el, msr[k] + 0.4 * er);
                    (
                        (ml[k] + cl + el + wl) * music * master,
                        (mr[k] + cr + er + wr) * music * master,
                    )
                }
                Acoustic::Room => {
                    let (wl, wr) = fx.reverb.run(msl[k] * music, msr[k] * music);
                    ((ml[k] * music + wl) * master, (mr[k] * music + wr) * master)
                }
            };
            let (l, r) = (fx.dc[0].run(l), fx.dc[1].run(r));
            let (l, r) = fx.limiter.run(l, r);
            self.reduction = self.reduction.max(1. - fx.limiter.current_gain());
            out[2 * k] = l;
            out[2 * k + 1] = r;
        }
        self.now += n as u64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::check;

    #[test]
    fn the_songs_check_and_each_one_makes_a_bounded_sound() {
        let lib = library();
        let errs = check(&lib);
        assert!(errs.is_empty(), "{errs:?}");
        #[cfg(feature = "orch")]
        let orch2 = ORCH2_SONGS.len();
        #[cfg(not(feature = "orch"))]
        let orch2 = 0;
        assert_eq!(
            lib.songs.len(),
            SONGS_JSON.len() + MUSIC_SONGS.len() + SKETCH_SONGS.len() + orch2 + BOOT2_SONGS.len()
        );
        // The only orchestral pieces are the ones for the sampled bank.
        assert!(!lib.songs.iter().any(|s| s.name.starts_with("orch-")));
        assert_eq!(
            lib.songs
                .iter()
                .any(|s| s.name == "orch2-01-the-long-road-home"),
            cfg!(feature = "orch")
        );
        assert!(lib.songs.iter().any(|s| s.name == "space-01-orbit-sunrise"));
        assert!(lib.songs.iter().any(|s| s.name == "synth-02-launch-anthem"));
        assert!(lib.songs.iter().any(|s| s.name == "jane-1"));
        assert!(lib.songs.iter().any(|s| s.name == "hearthlight"));
        assert!(lib.songs.iter().any(|s| s.name == "night-side"));
        assert!(lib.songs.iter().any(|s| s.name == "iron-and-apogee"));
        assert!(lib.songs.iter().any(|s| s.name == "foundry-shift"));
        for i in 0..lib.songs.len() {
            let mut e = Engine::new(&lib, 48_000.0, 1);
            e.play(i);
            // The Bootstrap pieces open on a swell, so listen until something is there.
            let mut peak = 0.0f32;
            let mut heard = 0.0f32;
            while heard < 12.0 && peak <= 0.02 {
                let v = e.render_secs(2.0);
                peak = peak.max(v.iter().map(|x| x.abs()).fold(0.0f32, f32::max));
                heard += 2.0;
            }
            assert!(
                peak > 0.02,
                "{} was silent after {heard}s ({peak})",
                lib.songs[i].name
            );
            assert!(
                peak <= CEILING + 1e-4,
                "{} peaked at {peak}",
                lib.songs[i].name
            );
        }
    }

    #[cfg(feature = "orch")]
    #[test]
    fn a_song_with_a_stage_sounds_in_the_concert_hall() {
        let mut lib = library();
        let play = |lib: &Library| {
            let mut e = Engine::new(lib, 48_000.0, 1);
            e.play(0);
            e.render_secs(2.0)
        };
        let room = play(&lib);
        lib.songs[0].stage = Some(crate::model::Stage::default());
        let staged = play(&lib);
        assert_ne!(room, staged);
        let peak = staged.iter().map(|x| x.abs()).fold(0.0f32, f32::max);
        assert!(peak > 0.02 && peak <= CEILING + 1e-4, "peaked at {peak}");
    }

    #[test]
    fn audition_and_seek_work_cleanly() {
        let lib = library();
        let mut e = Engine::new(&lib, 48_000.0, 1);
        e.audition_on(0, 60, 1.0);
        let v = e.render_secs(0.15);
        let peak = v.iter().map(|x| x.abs()).fold(0.0f32, f32::max);
        assert!(peak > 0.01, "audition was silent: {peak}");
        e.audition_off(60);

        e.play(0);
        e.seek(0, 4);
        assert_eq!(e.playhead().unwrap().step, 4);
        e.toggle_mute(0);
        assert!(e.playhead().unwrap().muted[0]);
        e.set_paused(true);
        assert!(e.paused());
        let _ = e.render_secs(0.1);
        assert_eq!(e.playhead().unwrap().step, 4);
    }

    #[cfg(feature = "orch")]
    #[test]
    fn missing_pack_and_ir_use_procedural_fallbacks() {
        let mut lib = library();
        let i = lib
            .songs
            .iter()
            .position(|s| s.name == "orch2-00-throne-bench")
            .unwrap();
        for inst in &mut lib.instruments {
            if let Some(s) = &mut inst.sample {
                s.pack = "nonexistent-rt-test-fixture".into()
            }
        }
        lib.songs[i].hall.as_mut().unwrap().ir =
            Some("nonexistent-rt-test-fixture/tail.wav".into());
        let mut e = Engine::new(&lib, 48000., 1);
        e.play(i);
        assert!(e.asset_errors.iter().any(|e| e.contains("procedural hall")));
        assert!(
            e.asset_errors
                .iter()
                .any(|e| e.contains("fallback orch_celli"))
        );
        assert!(e.render_secs(1.).iter().any(|v| v.abs() > 0.01));
    }
}
