//! The mixer: the song's voices into one stereo stream, through the shared reverb, a DC blocker
//! and the limiter.

use std::collections::BTreeMap;

use crate::dsp::{Chorus, DcBlock, Echo, Limiter, Reverb};
use crate::model::{Instrument, Library, Song};
use crate::seq::{Player, Snap, SongData};
use crate::voice::Prepared;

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

fn read_song(text: &str) -> Result<Song, String> {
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
pub fn library_live(dir: &std::path::Path) -> Result<Library, String> {
    let mut lib = library();
    let built_in = SKETCH_SONGS.len();
    lib.songs.truncate(lib.songs.len() - built_in);
    let sketch: InstrumentFile = toml::from_str(SKETCH_INST).map_err(|e| e.to_string())?;
    lib.instruments
        .retain(|i| sketch.instrument.iter().all(|s| s.name != i.name));
    let read = |p: &std::path::Path| {
        std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))
    };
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

pub struct Engine {
    pub sr: f32,
    seed: u32,
    insts: Vec<Prepared>,
    songs: Vec<SongData>,
    players: Vec<Player>,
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

    /// Starts `song` from the top. A song already ringing fades out under it.
    pub fn play(&mut self, song: usize) {
        if song >= self.songs.len() {
            return;
        }
        for p in &mut self.players {
            if p.target() > 0.0 {
                p.fade(0.0, 90.0, self.sr);
            }
        }
        let p = Player::new(song, &self.songs[song], self.seed, self.now, self.sr);
        self.players.push(p);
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
        let p = self.players.iter().rev().find(|p| p.target() > 0.0)?;
        Some(p.snapshot(&self.songs[p.song]))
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
                    song.fx.echo_steps * song.step_ticks as f32 / 60.0,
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
            p.render(
                &self.songs[p.song],
                &self.insts,
                self.now,
                self.sr,
                [ml, mr, msl, msr, mel, mer, mcl, mcr],
            );
        }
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
}
