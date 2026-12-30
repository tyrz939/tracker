//! `include/rt93.h`: [`Player`] for a front end in C.

use crate::player::{AudioChoice, Command, Options, Player, PlayerSnapshot};
use crate::seq::LoopMode;
use std::ffi::{CStr, CString, c_char, c_float, c_int};

/// A player and its names as C has them.
pub struct Handle {
    player: Player,
    songs: Vec<Names>,
    banks: Vec<CString>,
    audio: CString,
}

struct Names {
    name: CString,
    mood: CString,
    bank: c_int,
    tracks: Vec<CString>,
}

fn c(s: &str) -> CString {
    CString::new(s.replace('\0', " ")).unwrap_or_default()
}

/// Puts `s` in a C buffer, cut to fit.
///
/// # Safety
/// `to` is null or has room for `size`.
unsafe fn tell(s: &str, to: *mut c_char, size: usize) {
    if to.is_null() || size == 0 {
        return;
    }
    let n = s.len().min(size - 1);
    // SAFETY: the caller's; `n` is less than `size`.
    unsafe {
        std::ptr::copy_nonoverlapping(s.as_ptr().cast(), to, n);
        *to.add(n) = 0;
    }
}

/// # Safety
/// `device` is null or a C string; `error` is null or has room for `size`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rt93_start(
    audio: c_int,
    device: *const c_char,
    error: *mut c_char,
    size: usize,
) -> *mut Handle {
    let o = Options {
        audio: match audio {
            1 => AudioChoice::AudigyFx,
            2 => AudioChoice::AlsaSw,
            3 => AudioChoice::Null,
            _ => AudioChoice::Auto,
        },
        // SAFETY: the caller's.
        device: (!device.is_null()).then(|| {
            unsafe { CStr::from_ptr(device) }
                .to_string_lossy()
                .into_owned()
        }),
        ..Options::default()
    };
    match Player::start(&o) {
        Ok(player) => Box::into_raw(Box::new(Handle {
            songs: player
                .songs()
                .iter()
                .map(|s| Names {
                    name: c(&s.name),
                    mood: c(&s.mood),
                    bank: s.bank as c_int,
                    tracks: s.tracks.iter().map(|t| c(t)).collect(),
                })
                .collect(),
            banks: player.banks().iter().map(|b| c(b.title())).collect(),
            audio: c(player.mode().label()),
            player,
        })),
        Err(e) => {
            // SAFETY: the caller's.
            unsafe { tell(&e.to_string(), error, size) };
            std::ptr::null_mut()
        }
    }
}

/// # Safety
/// `p` is null or from [`rt93_start`], and not used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rt93_close(p: *mut Handle) {
    if !p.is_null() {
        // SAFETY: the caller's.
        drop(unsafe { Box::from_raw(p) });
    }
}

/// # Safety
/// As [`rt93_close`]'s; `error` is null or has room for `size`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rt93_close_checked(
    p: *mut Handle,
    error: *mut c_char,
    size: usize,
) -> c_int {
    if p.is_null() {
        return 0;
    }
    // SAFETY: the caller's.
    match unsafe { Box::from_raw(p) }.player.close() {
        Ok(()) => 0,
        Err(e) => {
            // SAFETY: the caller's.
            unsafe { tell(&e.to_string(), error, size) };
            -1
        }
    }
}

/// Functions of a player that is not null: C is given nothing for one that is.
macro_rules! of {
    ($($name:ident($p:ident $(, $arg:ident: $t:ty)*) -> $r:ty = $or:expr, $body:expr;)*) => {$(
        /// # Safety
        /// The player is null or from [`rt93_start`], and used by one thread at a time.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name($p: *mut Handle $(, $arg: $t)*) -> $r {
            // SAFETY: the caller's.
            match unsafe { $p.as_mut() } {
                Some($p) => $body,
                None => $or,
            }
        }
    )*};
}

const NONE: *const c_char = std::ptr::null();

fn at<T>(x: &[T], i: c_int) -> Option<&T> {
    x.get(usize::try_from(i).ok()?)
}

fn send(p: &mut Handle, c: Option<Command>) -> c_int {
    c_int::from(c.is_some_and(|c| p.player.send(c)))
}

fn index(i: c_int) -> Option<u32> {
    u32::try_from(i).ok()
}

of! {
    rt93_alive(p) -> c_int = 0, c_int::from(p.player.alive());
    rt93_songs(p) -> c_int = 0, p.songs.len() as c_int;
    rt93_banks(p) -> c_int = 0, p.banks.len() as c_int;
    rt93_song_name(p, song: c_int) -> *const c_char = NONE,
        at(&p.songs, song).map_or(NONE, |s| s.name.as_ptr());
    rt93_song_mood(p, song: c_int) -> *const c_char = NONE,
        at(&p.songs, song).map_or(NONE, |s| s.mood.as_ptr());
    rt93_song_bank(p, song: c_int) -> c_int = -1, at(&p.songs, song).map_or(-1, |s| s.bank);
    rt93_track_name(p, song: c_int, track: c_int) -> *const c_char = NONE,
        at(&p.songs, song).and_then(|s| at(&s.tracks, track)).map_or(NONE, |t| t.as_ptr());
    rt93_bank_name(p, bank: c_int) -> *const c_char = NONE,
        at(&p.banks, bank).map_or(NONE, |b| b.as_ptr());
    rt93_audio_name(p) -> *const c_char = NONE, p.audio.as_ptr();
    rt93_look(p) -> *const PlayerSnapshot = std::ptr::null(),
        std::ptr::from_ref(p.player.snapshot());
    rt93_play(p, song: c_int) -> c_int = 0,
        { let c = at(&p.songs, song).map(|_| Command::Play { song: song as u32 }); send(p, c) };
    rt93_stop(p) -> c_int = 0, send(p, Some(Command::Stop));
    rt93_pause(p, paused: c_int) -> c_int = 0, send(p, Some(Command::Pause(paused != 0)));
    rt93_seek(p, form_pos: c_int, step: c_int) -> c_int = 0, {
        let to = index(form_pos).zip(index(step));
        send(p, to.map(|(form_pos, step)| Command::Seek { form_pos, step }))
    };
    rt93_volume(p, master: c_float) -> c_int = 0,
        send(p, master.is_finite().then_some(Command::Master(master)));
    rt93_mute(p, track: c_int) -> c_int = 0, send(p, index(track).map(Command::ToggleMute));
    rt93_solo(p, track: c_int) -> c_int = 0, send(p, index(track).map(Command::ToggleSolo));
    rt93_loop(p, mode: c_int) -> c_int = 0, send(p, Some(Command::Loop(match mode {
        1 => LoopMode::LoopSong,
        2 => LoopMode::LoopSection,
        3 => LoopMode::PlayOnce,
        _ => LoopMode::SongDefault,
    })));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// Plays a second of a song without a card, `volume` asked for before it, and says how loud
    /// the last of it was and what the master volume then is.
    fn loudest(volume: Option<f32>) -> (u16, f32) {
        // SAFETY: a player from `rt93_start`, used here only and closed once.
        unsafe {
            let p = rt93_start(3, std::ptr::null(), std::ptr::null_mut(), 0);
            assert!(!p.is_null());
            if let Some(v) = volume {
                assert_eq!(rt93_volume(p, v), 1);
            }
            assert_eq!(rt93_play(p, 12), 1);
            let from = Instant::now();
            let mut top = 0;
            loop {
                let s = &*rt93_look(p);
                top = top.max(
                    s.scope
                        .iter()
                        .flatten()
                        .map(|x| x.unsigned_abs())
                        .max()
                        .unwrap(),
                );
                if s.elapsed_s > 1.0 {
                    let master = s.master;
                    assert_eq!(rt93_close_checked(p, std::ptr::null_mut(), 0), 0);
                    return (top, master);
                }
                assert!(from.elapsed() < Duration::from_secs(20));
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    #[test]
    fn a_volume_of_nothing_before_a_song_is_silence_from_its_start() {
        assert_eq!(loudest(Some(0.0)), (0, 0.0));
        let (top, master) = loudest(None);
        assert!(top > 100 && master == 0.9, "{top} {master}");
    }
}
