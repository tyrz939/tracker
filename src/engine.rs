//! The mixer: the song's voices (and live audition voices) into one stereo stream, through
//! the shared reverb, tempo-synced echo, stereo chorus, DC blocker, and look-ahead limiter.

use std::collections::BTreeMap;
use std::path::Path;

use crate::dsp::{Chorus, DcBlock, Echo, Limiter, Reverb, Rng};
use crate::model::{Instrument, Library, Song};
use crate::seq::{LoopMode, Player, Snap, SongData};
use crate::voice::{Prepared, Voice};

/// The block size the engine mixes in.
pub const BLOCK: usize = 64;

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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SongBank {
    Jane,
    Demo,
    Bootstrap,
    Sketch,
    Custom,
}

impl SongBank {
    pub fn label(self) -> &'static str {
        match self {
            SongBank::Jane => "JANE",
            SongBank::Demo => "DEMO",
            SongBank::Bootstrap => "BOOTSTRAP",
            SongBank::Sketch => "SKETCH",
            SongBank::Custom => "CUSTOM",
        }
    }

    pub fn for_song(name: &str, idx: usize) -> SongBank {
        if name.starts_with("jane-") {
            SongBank::Jane
        } else if matches!(name, "demo-1" | "demo-2" | "demo-3" | "demo-4") {
            SongBank::Demo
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
    let sketch: Vec<String> = SKETCH_SONGS.iter().map(|s| s.to_string()).collect();
    add_sketchbook(&mut lib, SKETCH_INST, &sketch).expect("the sketchbook");
    lib
}

/// Adds the sketchbook's instruments (never over one already there) and songs.
fn add_sketchbook(lib: &mut Library, insts: &str, songs: &[String]) -> Result<(), String> {
    let extra: InstrumentFile =
        toml::from_str(insts).map_err(|e| format!("the sketchbook's instruments: {e}"))?;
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

/// The library with the sketchbook read from `dir` as it is now (its `instruments.toml`, and
/// every other `.toml` in name order as a song), not as it was built in: for writing songs
/// without a rebuild.
pub fn library_live(dir: &Path) -> Result<Library, String> {
    let mut lib = library();
    let built_in = SKETCH_SONGS.len();
    lib.songs.truncate(lib.songs.len() - built_in);
    let sketch: InstrumentFile = toml::from_str(SKETCH_INST).map_err(|e| e.to_string())?;
    lib.instruments
        .retain(|i| sketch.instrument.iter().all(|s| s.name != i.name));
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
    add_sketchbook(&mut lib, &read(&dir.join("instruments.toml"))?, &songs)?;
    Ok(lib)
}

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

pub struct Engine {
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
    reverb: Reverb,
    /// The longer tail, the ping-pong echo and the chorus the Bootstrap songs send to.
    space: Reverb,
    echo: Echo,
    chorus: Chorus,
    limiter: Limiter,
    /// The last song in front played in its own space: its tail rings out there after it ends.
    in_space: bool,
    dc: [DcBlock; 2],
    vol: [f32; 2],
    vol_want: [f32; 2],
    now: u64,
    bufs: Vec<Vec<f32>>,
}

impl Engine {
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
            sr,
            seed,
            insts,
            songs,
            players: Vec::new(),
            audition: Vec::with_capacity(16),
            audition_rng: Rng::new(seed ^ 0x51a7_cafe),
            audition_born: 0,
            loop_mode: LoopMode::SongDefault,
            tempo_scale: 1.0,
            transpose: 0,
            reverb: Reverb::new(sr, 2.4, 1.25),
            space: Reverb::space(sr, 6.0),
            echo: Echo::new(sr),
            chorus: Chorus::new(sr),
            limiter: Limiter::new(sr, CEILING),
            in_space: false,
            dc: [DcBlock::new(sr), DcBlock::new(sr)],
            vol: [0.9, 1.0],
            vol_want: [0.9, 1.0],
            now: 0,
            bufs: vec![vec![0.0; BLOCK]; 8],
        }
    }

    /// Hot-reloads all instruments and songs without dropping the audio stream.
    pub fn reload_library(&mut self, lib: &Library) {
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
    }

    /// Live-updates a single compiled song (preserving playhead & mute/solo state).
    pub fn update_song(&mut self, idx: usize, data: SongData) {
        if let Some(slot) = self.songs.get_mut(idx) {
            *slot = data;
            let sr = self.sr;
            for p in &mut self.players {
                if p.song == idx {
                    p.sync_song(slot, sr);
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
            *slot = Prepared::new(inst);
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

    fn block(&mut self, out: &mut [f32]) {
        let n = out.len() / 2;
        // The song in front sets the space. A song without one keeps the room.
        let song_fx = self
            .players
            .iter()
            .rev()
            .find(|p| p.target() > 0.0)
            .and_then(|p| {
                let song = &self.songs[p.song];
                song.space.then_some((
                    song.fx.reverb_s,
                    song.fx.echo_steps * song.step_ticks as f32 / 60.0 / self.tempo_scale,
                    song.fx.echo_feedback,
                    song.fx.echo_tone,
                ))
            });
        if let Some((rev, echo, fb, tone)) = song_fx {
            self.space.set_t60(rev);
            self.echo.set(echo, fb, tone);
        }
        // A song that has played through leaves its echoes and its tail where they were.
        if self.players.iter().any(|p| p.target() > 0.0) {
            self.in_space = song_fx.is_some();
        }
        let in_space = self.in_space;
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
            let (l, r) = if in_space {
                let (cl, cr) = self.chorus.run(mcl[k], mcr[k]);
                let (el, er) = self.echo.run(mel[k], mer[k]);
                // The echoes go into the space too, so a ping fades into the distance.
                let (wl, wr) = self.space.run(msl[k] + 0.4 * el, msr[k] + 0.4 * er);
                (
                    (ml[k] + cl + el + wl) * music * master,
                    (mr[k] + cr + er + wr) * music * master,
                )
            } else {
                let (wl, wr) = self.reverb.run(msl[k] * music, msr[k] * music);
                ((ml[k] * music + wl) * master, (mr[k] * music + wr) * master)
            };
            let (l, r) = (self.dc[0].run(l), self.dc[1].run(r));
            let (l, r) = self.limiter.run(l, r);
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
        assert_eq!(lib.songs.len(), 32);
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
}
