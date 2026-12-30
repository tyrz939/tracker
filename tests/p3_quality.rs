//! What the Pentium III's voices and effects lose against the desktop's, in numbers.
#![cfg(feature = "p3")]

use tracker::engine::{self, CEILING, Engine};
use tracker::measure;

const RATE: f32 = 48_000.0;

/// A song by the plain engine and by the fast one.
fn both(e: &mut Engine, song: usize, secs: f32) -> (Vec<f32>, Vec<f32>) {
    let mut mix = |fast| {
        e.reset_for_render();
        e.set_fast(fast);
        e.play(song);
        e.render_secs(secs)
    };
    (mix(false), mix(true))
}

#[test]
fn the_fast_engine_is_the_engine_to_the_ear() {
    let lib = engine::library();
    let mut e = Engine::new(&lib, RATE, 1);
    // One or two of every bank, and every kind of voice between them. demo-4's choir is the
    // tenderest: its vibrato's phase has to round as the plain voice's does, or it is 20 dB.
    for (name, least, spectrum) in [
        ("jane-1", 65.0, 65.0),
        ("jane-7", 65.0, 65.0),
        ("demo-1", 85.0, 90.0),
        ("demo-4", 65.0, 65.0),
        ("night-side", 62.0, 62.0),
        ("max-q", 65.0, 65.0),
        ("terminator", 62.0, 62.0),
        ("space-01-orbit-sunrise", 65.0, 65.0),
        ("synth-02-launch-anthem", 65.0, 65.0),
        ("dwarf-02-mountain-hearth", 62.0, 65.0),
        ("boot2-05-lantern", 65.0, 65.0),
        ("boot2-16-solar-sail", 65.0, 65.0),
    ] {
        let song = lib.songs.iter().position(|s| s.name == name).unwrap();
        let (want, got) = both(&mut e, song, 15.0);
        let d = measure::difference(&want, &got);
        println!(
            "{name}: snr {:.1} dB, spectrum {:.1} dB, level {:+.4} dB, peak {:+.4} dB",
            d.snr_db, d.spectral_db, d.rms_db, d.peak_db
        );
        assert!(d.snr_db > least, "{name}: {:.1} dB", d.snr_db);
        assert!(
            d.spectral_db > spectrum,
            "{name}: spectrum {:.1} dB",
            d.spectral_db
        );
        assert!(d.rms_db.abs() < 0.01 && d.peak_db.abs() < 0.05, "{name}");
        assert_eq!(d.clipped, 0, "{name}");
    }
}

#[test]
fn every_lean_song_plays_fast_and_under_the_ceiling() {
    let lib = engine::library();
    let mut e = Engine::new(&lib, RATE, 1);
    e.set_fast(true);
    for (i, song) in lib.songs.iter().enumerate() {
        if song.name.starts_with("orch") {
            continue;
        }
        e.reset_for_render();
        e.play(i);
        let x = e.render_secs(4.0);
        let peak = x.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(x.iter().all(|x| x.is_finite()), "{}", song.name);
        assert!(
            peak > 0.005 && peak <= CEILING + 1e-3,
            "{}: {peak}",
            song.name
        );
    }
}

#[test]
fn the_same_seed_is_the_same_song() {
    let lib = engine::library();
    let song = lib.songs.iter().position(|s| s.name == "max-q").unwrap();
    let play = || {
        let mut e = Engine::new(&lib, RATE, 7);
        e.set_fast(true);
        e.play(song);
        e.render_secs(3.0)
    };
    assert_eq!(play(), play());
}

#[test]
fn changing_voices_in_a_song_is_safe() {
    let lib = engine::library();
    let song = lib.songs.iter().position(|s| s.name == "max-q").unwrap();
    let mut e = Engine::new(&lib, RATE, 1);
    e.play(song);
    let plain = e.render_secs(3.0);
    e.reset_for_render();
    // A second of each kind in turn, or the sends an Audigy gets.
    e.play(song);
    let mut sends: [Vec<i16>; 4] = std::array::from_fn(|_| vec![0; 9600]);
    let mut stretch = 1.0;
    for i in 0..9 {
        e.set_fast(i % 3 == 1);
        if i % 3 == 2 {
            for _ in 0..10 {
                e.render_sends(&mut sends);
            }
            assert!(sends[0].iter().any(|x| *x != 0));
            continue;
        }
        let x = e.render_secs(stretch);
        let peak = x.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(x.iter().all(|x| x.is_finite()));
        assert!(peak > 0.005 && peak <= CEILING + 1e-3, "{i}: {peak}");
        stretch += 0.013;
    }
    // And nothing of it is left for the next: the desktop's song is the same to the bit.
    e.set_fast(false);
    e.reset_for_render();
    e.play(song);
    assert!(e.render_secs(3.0) == plain);
}

#[test]
fn a_note_struck_after_the_change_is_heard() {
    let lib = engine::library();
    let mut e = Engine::new(&lib, RATE, 1);
    for fast in [true, false] {
        e.set_fast(fast);
        e.audition_on(0, 60, 1.0);
        let x = e.render_secs(0.5);
        assert!(x.iter().any(|x| x.abs() > 1e-3), "{fast}");
    }
}
