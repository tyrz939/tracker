//! RT // 93: the tracker's songs on a Pentium III, with the Audigy's DSP for the effects.

use std::collections::BTreeSet;
use std::io::{self, Write};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tracker::alsa_raw::{self, Kernel, Linux};
use tracker::audigy;
use tracker::engine::{self, Engine};
use tracker::measure;
use tracker::model::Library;
use tracker::player::{self, AudioChoice, Command, Options, Player};
use tracker::seq::LoopMode;
use tracker::simd::FlushToZero;

const RATE: f32 = 48_000.0;

const HELP: &str = "\
rt93-p3 list                          the songs, by bank
rt93-p3 play <song> [options]         play one (^C ends it); `all` plays every song in turn
    --audio auto|audigy-fx|alsa-sw|null   where the effects run (auto)
    --device /dev/snd/pcmC0D0p            the PCM alsa-sw plays through (the first that opens)
    --secs <n>                            stop after so long
    --volume <0-100>                      (90)
    --loop                                go round for ever
    --quiet                               no status line
    --lock-memory                         never page any of it out
rt93-p3 render <song> <out.wav>       to a file: once through, or --secs <n>
rt93-p3 bench [songs]                 what a second of each costs; --secs <n> each (10)
    --ref  the desktop's plain voices and effects   --fx  as for the Audigy: no effects
rt93-p3 quality [songs]               the fast voices and effects against the plain ones
    --tracks  each track by itself
rt93-p3 fx-restore                    put back the DSP program of a run that was killed
songs go by name or by number, and render and bench take --seed <n>";

struct Args {
    words: Vec<String>,
    audio: AudioChoice,
    device: Option<String>,
    secs: Option<f32>,
    volume: Option<f32>,
    seed: u32,
    on: BTreeSet<&'static str>,
}

const SWITCHES: [&str; 6] = [
    "--loop",
    "--quiet",
    "--lock-memory",
    "--ref",
    "--fx",
    "--tracks",
];

/// Why a command ends early.
enum Stop {
    /// Nobody reads what it prints any more, which is no fault of anyone's.
    Unread,
    Because(String),
}

impl From<String> for Stop {
    fn from(why: String) -> Stop {
        Stop::Because(why)
    }
}

impl From<&str> for Stop {
    fn from(why: &str) -> Stop {
        Stop::Because(why.into())
    }
}

impl From<io::Error> for Stop {
    fn from(e: io::Error) -> Stop {
        match e.kind() {
            io::ErrorKind::BrokenPipe => Stop::Unread,
            _ => Stop::Because(e.to_string()),
        }
    }
}

/// `println!`, but a pipe that is closed ends the command and not, by a panic, the program: there
/// may be a sound card to put back.
macro_rules! say {
    ($($what:tt)*) => {
        writeln!(io::stdout(), $($what)*)?
    };
}

fn args() -> Result<Args, String> {
    let mut a = Args {
        words: Vec::new(),
        audio: AudioChoice::Auto,
        device: None,
        secs: None,
        volume: None,
        seed: 1,
        on: BTreeSet::new(),
    };
    let mut it = std::env::args().skip(1);
    while let Some(w) = it.next() {
        if let Some(s) = SWITCHES.into_iter().find(|s| *s == w) {
            a.on.insert(s);
            continue;
        }
        if !w.starts_with("--") {
            a.words.push(w);
            continue;
        }
        let v = it.next().ok_or(format!("{w} wants a value"))?;
        let number = || {
            v.parse::<f32>()
                .ok()
                .filter(|x| x.is_finite() && *x >= 0.0)
                .ok_or(format!("{w} {v}: not a number"))
        };
        match w.as_str() {
            "--audio" => {
                a.audio = match v.as_str() {
                    "auto" => AudioChoice::Auto,
                    "audigy-fx" => AudioChoice::AudigyFx,
                    "alsa-sw" => AudioChoice::AlsaSw,
                    "null" => AudioChoice::Null,
                    _ => return Err(format!("--audio {v}: auto, audigy-fx, alsa-sw or null")),
                }
            }
            "--device" => a.device = Some(v),
            "--secs" => a.secs = Some(number()?),
            "--volume" => a.volume = Some(number()?.min(100.0) / 100.0),
            "--seed" => a.seed = number()? as u32,
            _ => return Err(format!("{w}? See rt93-p3 help")),
        }
    }
    if a.on.contains("--ref") && a.on.contains("--fx") {
        return Err("--ref or --fx: the desktop's effects are no card's".into());
    }
    Ok(a)
}

fn find(lib: &Library, name: &str) -> Result<usize, String> {
    lib.songs
        .iter()
        .position(|s| s.name == name)
        .or_else(|| {
            let n: usize = name.parse().ok()?;
            (1..=lib.songs.len()).contains(&n).then(|| n - 1)
        })
        .ok_or_else(|| format!("no song {name:?}: see rt93-p3 list"))
}

/// The songs named, or all.
fn chosen(lib: &Library, names: &[String]) -> Result<Vec<usize>, String> {
    if names.is_empty() {
        return Ok((0..lib.songs.len()).collect());
    }
    names.iter().map(|n| find(lib, n)).collect()
}

fn main() {
    player::end_with_the_pipe();
    let done = args().map_err(Stop::from).and_then(|a| {
        let command = a.words.first().map_or("help", |s| s);
        match command {
            "list" => list(),
            "play" => play(&a),
            "render" => render(&a),
            "bench" => bench(&a),
            "quality" => quality(&a),
            "fx-restore" => restore(),
            "abi" => {
                let all = [alsa_raw::abi(), audigy::abi(), player::abi()];
                for (name, value) in all.into_iter().flatten() {
                    say!("{name} {value}");
                }
                Ok(())
            }
            "help" => {
                say!("{HELP}");
                Ok(())
            }
            other => Err(format!("{other}? See rt93-p3 help").into()),
        }
    });
    if let Err(Stop::Because(e)) = done {
        let _ = writeln!(io::stderr(), "rt93-p3: {e}");
        std::process::exit(1);
    }
}

fn list() -> Result<(), Stop> {
    let (songs, banks) = player::songs(&engine::library());
    for (b, bank) in banks.iter().enumerate() {
        say!("{}", bank.title());
        for (i, s) in songs.iter().enumerate().filter(|(_, s)| s.bank == b) {
            say!(
                "  {:2}  {:30} {:2} tracks  {}",
                i + 1,
                s.name,
                s.tracks.len(),
                s.mood
            );
        }
    }
    Ok(())
}

fn play(a: &Args) -> Result<(), Stop> {
    let name = a.words.get(1).ok_or("play what? See rt93-p3 list")?;
    let lib = engine::library();
    let queue = match name.as_str() {
        "all" => chosen(&lib, &[])?,
        _ => chosen(&lib, &a.words[1..])?,
    };
    drop(lib);
    player::catch_signals();
    let mut p = Player::start(&Options {
        audio: a.audio,
        device: a.device.clone(),
        seed: a.seed,
        volume: a.volume.unwrap_or(0.9),
        lock_memory: a.on.contains("--lock-memory"),
        ..Options::default()
    })
    .map_err(|e| e.to_string())?;
    // However that goes, the card is closed as it should be, and that must be heard of first.
    let played = perform(&mut p, &queue, a);
    p.close().map_err(|e| e.to_string())?;
    played
}

fn perform(p: &mut Player, queue: &[usize], a: &Args) -> Result<(), Stop> {
    for n in &p.notes {
        say!("{n}");
    }
    say!("{}", p.mode().label());
    p.send(Command::Loop(match a.on.contains("--loop") {
        true => LoopMode::LoopSong,
        // One song goes on as it was written to; several each get their turn.
        false if queue.len() == 1 => LoopMode::SongDefault,
        false => LoopMode::PlayOnce,
    }));
    for &song in queue {
        if player::stopped() || !p.alive() {
            break;
        }
        say!("{} - {}", p.songs()[song].name, p.songs()[song].mood);
        p.send(Command::Play { song: song as u32 });
        follow(p, song, a)?;
    }
    Ok(())
}

/// Shows a song going by until it ends, its time is up or a signal comes.
fn follow(p: &mut Player, song: usize, a: &Args) -> Result<(), Stop> {
    let from = Instant::now();
    let mut heard = false;
    let mut over: Option<Instant> = None;
    while p.alive() && !player::stopped() {
        std::thread::sleep(Duration::from_millis(100));
        let s = *p.snapshot();
        let mine = s.song == song as i32 && s.playing != 0;
        heard |= mine;
        if heard && !mine {
            // The last notes are over; the room is not.
            if over.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(4) {
                break;
            }
        }
        if a.secs.is_some_and(|t| from.elapsed().as_secs_f32() > t) {
            break;
        }
        if !a.on.contains("--quiet") {
            let vu: String = s.vu[..s.tracks as usize]
                .iter()
                .map(|v| [' ', '.', ':', '-', '=', '+', '*', '#'][((v * 24.0) as usize).min(7)])
                .collect();
            let mut to = io::stdout();
            write!(
                to,
                "\r{:3}:{:02} pat {:2}/{:<2} step {:3}/{:<3} {:2} voices cpu {:4.1}% (peak \
                 {:4.1}) xruns {} [{vu}] ",
                s.elapsed_s as u32 / 60,
                s.elapsed_s as u32 % 60,
                s.form_pos + 1,
                s.form_len,
                s.step + 1,
                s.steps,
                s.voices,
                s.cpu_load,
                s.cpu_peak,
                s.xruns
            )?;
            to.flush()?;
        }
    }
    if !a.on.contains("--quiet") {
        say!();
    }
    Ok(())
}

fn render(a: &Args) -> Result<(), Stop> {
    let [_, name, path] = &a.words[..] else {
        return Err("render <song> <out.wav>".into());
    };
    let lib = engine::library();
    let song = find(&lib, name)?;
    let mut e = Engine::new(&lib, RATE, a.seed);
    e.set_fast(!a.on.contains("--ref"));
    let _tails = tails(e.fast());
    e.set_loop_mode(LoopMode::PlayOnce);
    e.play(song);
    let from = Instant::now();
    let mix = match a.secs {
        Some(s) => e.render_secs(s),
        None => {
            let mut mix = Vec::new();
            // A quarter of an hour is longer than any song.
            while e.playing() && mix.len() < 2 * 48_000 * 900 {
                mix.extend(e.render_secs(1.0));
            }
            mix.extend(e.render_secs(4.0));
            mix
        }
    };
    let took = from.elapsed().as_secs_f32();
    measure::write_wav(path.as_ref(), &mix)?;
    let secs = mix.len() as f32 / 2.0 / RATE;
    let peak = mix.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    say!(
        "{}: {secs:.1} s in {took:.1} s, peak {:.2} dBFS",
        lib.songs[song].name,
        20.0 * peak.max(1e-9).log10()
    );
    Ok(())
}

/// What the player's thread runs under, for what it would run.
fn tails(fast: bool) -> Option<FlushToZero> {
    fast.then(FlushToZero::on)
}

fn bench(a: &Args) -> Result<(), Stop> {
    let from = Instant::now();
    let lib = engine::library();
    let mut e = Engine::new(&lib, RATE, a.seed);
    say!(
        "library and engine {:.0} ms",
        from.elapsed().as_secs_f64() * 1e3
    );
    let secs = a.secs.unwrap_or(10.0).max(1.0) as usize;
    let fx = a.on.contains("--fx");
    say!(
        "{:32} {:>9} {:>9} {:>8} {:>7}",
        "ms for a second of",
        "mean",
        "worst",
        "realtime",
        "start"
    );
    let mut all = (0.0f64, 0.0f64, 0);
    for song in chosen(&lib, &a.words[1..])? {
        e.reset_for_render();
        e.set_fast(!a.on.contains("--ref"));
        let _tails = tails(e.fast());
        let from = Instant::now();
        e.play(song);
        let start = from.elapsed().as_secs_f64() * 1e3;
        let mut mix = vec![0.0f32; 4800 * 2];
        let mut sends: [Vec<i16>; 4] = std::array::from_fn(|_| vec![0; 4800 * 2]);
        // In tenths of a second, and the worst ten of them in a row.
        let tenths: Vec<f64> = (0..secs * 10)
            .map(|_| {
                let from = Instant::now();
                if fx {
                    e.render_sends(&mut sends);
                } else {
                    e.render(&mut mix);
                }
                from.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        let mean = tenths.iter().sum::<f64>() / secs as f64;
        let worst = tenths
            .windows(10)
            .map(|w| w.iter().sum())
            .fold(0.0, f64::max);
        say!(
            "{:32} {mean:9.2} {worst:9.2} {:7.2}x {start:7.2}",
            lib.songs[song].name,
            1000.0 / mean
        );
        all = (all.0 + mean, all.1.max(worst), all.2 + 1);
    }
    say!(
        "{:32} {:9.2} {:9.2}",
        "all",
        all.0 / f64::from(all.2),
        all.1
    );
    Ok(())
}

fn quality(a: &Args) -> Result<(), Stop> {
    let lib = engine::library();
    let mut e = Engine::new(&lib, RATE, a.seed);
    say!(
        "{:32} {:>6} {:>6} {:>8} {:>7} {:>8} {:>8} {:>5}",
        "dB",
        "SNR",
        "worst",
        "spectrum",
        "floor",
        "RMS",
        "peak",
        "clips"
    );
    for song in chosen(&lib, &a.words[1..])? {
        // The song, or each of its tracks alone.
        let tracks = &lib.songs[song].tracks;
        let parts: Vec<_> = match a.on.contains("--tracks") {
            true => (0..tracks.len()).map(Some).collect(),
            false => vec![None],
        };
        for part in parts {
            let mut mix = |fast| {
                e.reset_for_render();
                e.set_fast(fast);
                let _tails = tails(fast);
                e.play(song);
                if let Some(t) = part {
                    e.toggle_solo(t);
                }
                e.render_secs(a.secs.unwrap_or(20.0))
            };
            let d = measure::difference(&mix(false), &mix(true));
            say!(
                "{:32} {:6.1} {:6.1} {:8.1} {:7.1} {:+8.4} {:+8.4} {:5}",
                part.map_or(lib.songs[song].name.clone(), |t| {
                    format!("  {} ({})", tracks[t].name, tracks[t].inst)
                }),
                d.snr_db,
                d.worst_db,
                d.spectral_db,
                d.floor_db,
                d.rms_db,
                d.peak_db,
                d.clipped
            );
        }
    }
    Ok(())
}

fn restore() -> Result<(), Stop> {
    // Not to be ended half way.
    player::catch_signals();
    let kernel: Arc<dyn Kernel> = Arc::new(Linux);
    let was = audigy::restore(&kernel, &audigy::state_file()).map_err(|e| e.to_string())?;
    say!(
        "{}",
        match was {
            true => "the DSP has its own program back",
            false => "the DSP has its own program",
        }
    );
    Ok(())
}
