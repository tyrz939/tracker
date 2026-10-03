//! The mixer: the song's voices into one stereo stream, through the shared reverb, a DC blocker
//! and the limiter. Same path Junqi uses for music, without the sound effects and the beds.

use std::collections::BTreeMap;

use crate::dsp::{DcBlock, Limiter, Reverb};
use crate::model::{Library, Song};
use crate::seq::{Player, Snap, SongData};
use crate::voice::Prepared;

/// The block size the engine mixes in.
pub const BLOCK: usize = 64;

/// The loudest the mix may be: a little under full scale, so no converter clips.
pub const CEILING: f32 = 0.93;

const INSTRUMENTS_JSON: &str = include_str!("../data/instruments.json");
const SONGS_JSON: &[&str] = &[
    include_str!("../data/songs/title.json"),
    include_str!("../data/songs/lowfields_day.json"),
    include_str!("../data/songs/lowfields_night.json"),
    include_str!("../data/songs/home.json"),
    include_str!("../data/songs/forest.json"),
    include_str!("../data/songs/school.json"),
    include_str!("../data/songs/combat.json"),
];

/// The instruments and the songs shipped with the tracker.
pub fn library() -> Library {
    Library {
        instruments: serde_json::from_str(INSTRUMENTS_JSON).expect("instruments.json"),
        songs: SONGS_JSON
            .iter()
            .map(|s| serde_json::from_str::<Song>(s).expect("a song file"))
            .collect(),
    }
}

pub struct Engine {
    pub sr: f32,
    seed: u32,
    insts: Vec<Prepared>,
    songs: Vec<SongData>,
    players: Vec<Player>,
    reverb: Reverb,
    limiter: Limiter,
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
            limiter: Limiter::new(sr, CEILING),
            dc: [DcBlock::new(sr), DcBlock::new(sr)],
            vol: [0.9, 1.0],
            vol_want: [0.9, 1.0],
            now: 0,
            bufs: vec![vec![0.0; BLOCK]; 4],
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
        for b in &mut self.bufs {
            b[..n].fill(0.0);
        }
        let [ml, mr, msl, msr] = &mut self.bufs[..] else {
            unreachable!()
        };
        let (ml, mr, msl, msr) = (&mut ml[..n], &mut mr[..n], &mut msl[..n], &mut msr[..n]);
        for p in &mut self.players {
            p.render(
                &self.songs[p.song],
                &self.insts,
                self.now,
                self.sr,
                [ml, mr],
                [msl, msr],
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
            let (wl, wr) = self.reverb.run(msl[k] * music, msr[k] * music);
            let l = (ml[k] * music + wl) * master;
            let r = (mr[k] * music + wr) * master;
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
        assert_eq!(lib.songs.len(), 7);
        for i in 0..lib.songs.len() {
            let mut e = Engine::new(&lib, 48_000.0, 1);
            e.play(i);
            let v = e.render_secs(3.0);
            let peak = v.iter().map(|x| x.abs()).fold(0.0f32, f32::max);
            assert!(peak > 0.02, "{} was silent ({peak})", lib.songs[i].name);
            assert!(
                peak <= CEILING + 1e-4,
                "{} peaked at {peak}",
                lib.songs[i].name
            );
        }
    }
}
