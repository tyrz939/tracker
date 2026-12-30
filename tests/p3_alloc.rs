//! What the audio thread asks for memory for: a note that begins, and nothing else.
#![cfg(feature = "p3")]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::Duration;
use tracker::engine::{self, Engine};
use tracker::fx8010::{ETRAMS, Live, Patch, Settings};

struct Counting;

thread_local! {
    static ASKED: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: the system's, counted.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        ASKED.with(|n| n.set(n.get() + 1));
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

#[test]
fn only_a_step_s_new_notes_ask_for_memory() {
    let lib = engine::library();
    let mut e = Engine::new(&lib, 48_000.0, 1);
    e.set_fast(true);
    let mut mix = vec![0.0f32; 1024];
    let mut sends: [Vec<i16>; 4] = std::array::from_fn(|_| vec![0; 1024]);
    let mut worst = Vec::new();
    for (i, song) in lib.songs.iter().enumerate() {
        if song.name.starts_with("orch") {
            continue;
        }
        for fx in [false, true] {
            e.reset_for_render();
            e.play(i);
            let step = |e: &Engine| e.playhead().map(|p| (p.loop_n, p.form_pos, p.step));
            // Eight seconds, of which the first may set things up.
            for k in 0..750 {
                let was = step(&e);
                let before = ASKED.with(Cell::get);
                if fx {
                    e.set_master(0.5 + k as f32 * 1e-4);
                    e.render_sends(&mut sends);
                    std::hint::black_box(e.fx_settings());
                } else {
                    e.render(&mut mix);
                }
                let n = ASKED.with(Cell::get) - before;
                if n > 0 && k > 94 && step(&e) == was {
                    worst.push(format!("{} fx {fx}: {n} in period {k}", song.name));
                }
            }
        }
    }
    assert!(worst.is_empty(), "{} {worst:#?}", worst.len());
}

#[test]
fn a_dsp_s_settings_ask_for_none() {
    let patch = Patch::new(ETRAMS[0], true);
    let room = Settings::default();
    let space = Settings {
        space: true,
        reverb_s: 6.0,
        echo_s: 0.5,
        ..room
    };
    let mut live = Live::new(&patch, &room);
    let before = ASKED.with(Cell::get);
    let mut writes = 0;
    // To the space and back, through every step of a change, and with the volume moving.
    for k in 0..400u32 {
        let want = Settings {
            level: k as f32 / 400.0,
            ..if (100..250).contains(&k) { space } else { room }
        };
        let clock = Duration::from_micros(10_667) * k;
        writes += usize::from(live.next(&patch, &want, clock).is_some());
        std::hint::black_box(patch.live_values(&want));
    }
    assert_eq!(ASKED.with(Cell::get) - before, 0);
    assert!(writes > 390, "{writes}");
}
