//! Compositional feedback tools for RT scores: resolved pitch inspection (`score`),
//! ASCII orchestration density timeline (`roll`), musical and sample-zone linting (`lint`),
//! and optional `# intent:` arc checking against measured section QA.
//!
//! All pitch, form, pattern-alternative and timing resolution mirrors `src/seq.rs` directly
//! so analysis never drifts from playback.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::dsp::Rng;
use crate::model::{Instrument, Library, Mode, TrackKind, VoiceKind};
use crate::pack::{Manifest, Zone};
use crate::pattern::{self, Chord, Step};
use crate::seq::{SecData, SongData, voice_chord, voice_chord_over};
use crate::view::{chord_name, note_name};

/// One step's resolved musical event on a single track.
#[derive(Clone, Debug)]
pub struct TrackStep {
    /// True if a new attack starts on this step (not rest, not hold).
    pub attack: bool,
    /// True if sound is active on this step (attack or sustained hold).
    pub active: bool,
    /// True if this step is a run (`1_2_3`) rather than simultaneous divisi (`1+3+5`).
    pub run: bool,
    /// Resolved MIDI pitches sounding on this step (simultaneous unless `run` is true).
    pub notes: Vec<i32>,
    /// Active dynamic mark 0..=8 (`5` = mf neutral).
    pub expr: u8,
    /// True if this step explicitly carried `:eN`.
    pub expr_explicit: bool,
    /// Active articulation (`sus`, `leg`, `spic`, etc.).
    pub art: &'static str,
    /// True if this step explicitly carried `:@art`.
    pub art_explicit: bool,
    /// True if `:l` slur was written on this step.
    pub slur: bool,
    /// True if `:a` / `:k` fast chiptune arpeggio effect is active on this step.
    pub arp_fx: bool,
}

/// One occurrence of a section in the resolved form.
#[derive(Clone, Debug)]
pub struct ResolvedSec {
    pub form_pos: usize,
    pub sec_idx: usize,
    pub name: String,
    pub bars: u32,
    pub bar: u32,
    pub beat: u32,
    pub tonic: i32,
    pub mode: Mode,
    pub bpm_approx: f32,
    pub chords: Vec<Chord>,
    /// Per-step duration in seconds (exact, including tempo lane and `+N` ms breaths).
    pub step_secs: Vec<f32>,
    /// `[track][step]` resolved state.
    pub grid: Vec<Vec<TrackStep>>,
}

/// A full song resolved for a specific seed.
#[derive(Clone, Debug)]
pub struct ResolvedSong {
    pub name: String,
    pub seed: u32,
    pub form_idx: usize,
    pub orchestral: bool,
    pub track_names: Vec<String>,
    pub track_insts: Vec<usize>,
    pub track_buses: Vec<usize>,
    pub track_kinds: Vec<TrackKind>,
    pub sections: Vec<ResolvedSec>,
}

/// Optional `# intent:` declaration parsed from score header comments.
///
/// Format:
/// `# intent: <Section> lead=vln1,fl energy=7 tension=4 withhold=choir,tpt`
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SectionIntent {
    pub section: String,
    pub lead: Vec<String>,
    pub energy: Option<u8>,
    pub tension: Option<u8>,
    pub withhold: Vec<String>,
}

/// Severity of a lint diagnostic.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warn,
    Info,
}

impl Severity {
    pub fn label(self) -> &'static str {
        match self {
            Severity::Error => "ERR ",
            Severity::Warn => "WARN",
            Severity::Info => "INFO",
        }
    }
}

/// One lint finding with location and concrete suggestion.
#[derive(Clone, Debug)]
pub struct LintItem {
    pub severity: Severity,
    pub code: &'static str,
    pub section: String,
    pub bar: Option<u32>,
    pub track: Option<String>,
    pub message: String,
}

/// Full lint output for a song.
#[derive(Clone, Debug, Default)]
pub struct LintReport {
    pub items: Vec<LintItem>,
    pub suppressed: usize,
}

impl LintReport {
    pub fn errors(&self) -> usize {
        self.items
            .iter()
            .filter(|i| i.severity == Severity::Error)
            .count()
    }

    pub fn warnings(&self) -> usize {
        self.items
            .iter()
            .filter(|i| i.severity == Severity::Warn)
            .count()
    }

    pub fn format(&self, song_name: &str) -> String {
        let mut out = String::new();
        let errs = self.errors();
        let warns = self.warnings();
        let infos = self.items.len() - errs - warns;
        let _ = writeln!(
            out,
            "lint {song_name}: {errs} error(s), {warns} warning(s), {infos} observation(s){}",
            if self.suppressed > 0 {
                format!(" ({} suppressed)", self.suppressed)
            } else {
                String::new()
            }
        );
        for item in &self.items {
            let mut loc = item.section.clone();
            if let Some(b) = item.bar {
                let _ = write!(loc, " bar {b}");
            }
            if let Some(tr) = &item.track {
                let _ = write!(loc, " [{tr}]");
            }
            let _ = writeln!(
                out,
                "  {} {:<15} {:<24} {}",
                item.severity.label(),
                item.code,
                loc,
                item.message
            );
        }
        out
    }
}

/// Measured per-section metrics passed in from `render.rs` for `# intent:` comparison.
#[derive(Clone, Debug)]
pub struct SectionMetric {
    pub name: String,
    pub lufs: f64,
    /// `(track_name, rms_db)` averaged over the whole section, sorted loudest-first.
    pub track_rms_db: Vec<(String, f64)>,
    /// `(track_name, active_rms_db)` measured only during blocks where the track was sounding.
    pub track_active_db: BTreeMap<String, f64>,
    /// Tracks that actually had at least one active note in the resolved score for this section.
    pub score_active: BTreeSet<String>,
}

fn step_duration_s(sec: &SecData, idx: u32) -> f32 {
    let m = sec.tempo.get(idx as usize).copied().unwrap_or(1.0).max(0.1);
    let base = sec
        .bpm
        .map_or(sec.step_ticks.max(1) as f32 / 60.0, |b| {
            60.0 / (b.max(1.0) * sec.beat.max(1) as f32)
        });
    let pause_s = sec.pauses.get(idx as usize + 1).copied().unwrap_or(0) as f32 * 0.001;
    base / m + pause_s
}

fn approx_bpm(sec: &SecData) -> f32 {
    if let Some(b) = sec.bpm {
        return b;
    }
    let spb = match sec.bar {
        16 | 32 => 4.0,
        12 => 3.0,
        8 | 6 => 2.0,
        _ => 4.0,
    };
    3600.0 / (sec.step_ticks.max(1) as f32 * spb)
}

fn resolve_note_step(
    step: Step,
    kind: TrackKind,
    base: i32,
    sec: &SecData,
    chord: Option<Chord>,
    voices: u8,
) -> Vec<i32> {
    match (step, kind) {
        (Step::Note { deg, acc, oct, .. }, TrackKind::Melody | TrackKind::Drum) => {
            vec![base + pattern::degree(sec.mode, deg) + acc + 12 * oct]
        }
        (Step::Note { deg, acc, oct, .. }, TrackKind::Bass) => {
            let Some(c) = chord else {
                return Vec::new();
            };
            let tone = if c.bass != 0 && deg % 7 == 0 {
                let oct_off = 12 * (deg / 7) - if c.bass >= 4 { 12 } else { 0 };
                c.tone(sec.mode, c.bass) + oct_off
            } else {
                c.tone(sec.mode, deg)
            };
            vec![base + tone + acc + 12 * oct]
        }
        (Step::Note { deg, acc, oct, .. }, TrackKind::Arp) => {
            let Some(c) = chord else {
                return Vec::new();
            };
            vec![base + c.tone(sec.mode, deg) + acc + 12 * oct]
        }
        (Step::Hit { .. }, TrackKind::Chord) => {
            let Some(c) = chord else {
                return Vec::new();
            };
            let tones = c.tones(sec.mode);
            if c.bass != 0 {
                voice_chord_over(&tones, base, voices, c.tone(sec.mode, c.bass))
            } else {
                voice_chord(&tones, base, voices)
            }
        }
        (Step::Hit { .. }, TrackKind::Drum) => vec![60],
        _ => Vec::new(),
    }
}

/// Resolves a song's form, pattern choices, absolute MIDI pitches, articulations and dynamics
/// deterministically for `seed`, matching `Player::new` and `Player::pick`.
pub fn resolve_song(lib: &Library, song_idx: usize, seed: u32) -> ResolvedSong {
    let song = &lib.songs[song_idx];
    let by_name: BTreeMap<&str, usize> = lib
        .instruments
        .iter()
        .enumerate()
        .map(|(i, x)| (x.name.as_str(), i))
        .collect();
    let data = SongData::new(song, &|n: &str| by_name.get(n).copied().unwrap_or(0));

    let mut pick = Rng::new(seed ^ crate::model::hash_name(&data.name));
    let track_insts: Vec<usize> = data
        .tracks
        .iter()
        .map(|t| {
            if t.insts.is_empty() {
                0
            } else {
                t.insts[pick.range(0, t.insts.len() as u32 - 1) as usize]
            }
        })
        .collect();

    // Match Player::pick for loop_n == 0.
    let mut r = Rng::new(seed ^ crate::model::hash_name(&data.name));
    let form_idx = if data.forms.is_empty() {
        0
    } else {
        r.range(0, data.forms.len() as u32 - 1) as usize
    };
    let choice: Vec<Vec<usize>> = data
        .sections
        .iter()
        .map(|s| {
            s.pats
                .iter()
                .map(|alts| {
                    if alts.len() > 1 {
                        r.range(0, alts.len() as u32 - 1) as usize
                    } else {
                        0
                    }
                })
                .collect()
        })
        .collect();

    let form_secs = data.forms.get(form_idx).cloned().unwrap_or_default();
    let ntr = data.tracks.len();
    let mut sections = Vec::with_capacity(form_secs.len());

    for (form_pos, &sec_idx) in form_secs.iter().enumerate() {
        let sec = &data.sections[sec_idx];
        let total_steps = (sec.bars * sec.bar) as usize;
        let step_secs: Vec<f32> = (0..total_steps as u32)
            .map(|s| step_duration_s(sec, s))
            .collect();
        let mut grid = Vec::with_capacity(ntr);

        for (ti, tr) in data.tracks.iter().enumerate() {
            let inst = &lib.instruments[track_insts[ti]];
            let sampled = inst.voice == VoiceKind::Sample;
            let persist = sampled || data.hall.is_some() || data.perform.is_some();
            let default_art = tr
                .art
                .or_else(|| inst.sample.as_ref().and_then(|s| pattern::art(&s.default_art)))
                .unwrap_or("sus");
            let mut cur_art = default_art;
            let mut cur_expr: u8 = 5;
            let mut held_notes: Vec<i32> = Vec::new();
            let mut held_active = false;
            let base = 12 * (tr.octave + 1) + sec.tonic;

            let alts = &sec.pats[ti];
            let alt_ix = choice[sec_idx][ti].min(alts.len().saturating_sub(1));
            let pat = alts.get(alt_ix);
            let fxs = sec.fx[ti].get(alt_ix);
            let cells = sec.cells[ti].get(alt_ix);
            let toks = sec.tokens[ti].get(alt_ix);

            let mut row = Vec::with_capacity(total_steps);
            for s in 0..total_steps {
                let step = pat.and_then(|p| p.get(s).copied()).unwrap_or(Step::Rest);
                let fx = fxs.and_then(|f| f.get(s).copied()).unwrap_or_default();
                let cell = cells.and_then(|c| c.get(s)).map(Vec::as_slice).unwrap_or(&[]);
                let raw = toks.and_then(|t| t.get(s)).map(String::as_str).unwrap_or(".");
                let is_run = raw.split(':').next().unwrap_or("").contains('_');

                let art_explicit = fx.art.is_some();
                if let Some(a) = fx.art {
                    cur_art = a;
                } else if !persist {
                    cur_art = default_art;
                }

                let expr_explicit = fx.expr.is_some();
                if let Some(e) = fx.expr {
                    cur_expr = e;
                } else if !persist && !matches!(step, Step::Hold) {
                    cur_expr = 5;
                }

                let half_idx = (s as u32 * 2 / sec.bar.max(1)) as usize;
                let chord = sec.chords.get(half_idx).copied();

                match step {
                    Step::Rest => {
                        held_notes.clear();
                        held_active = false;
                        row.push(TrackStep {
                            attack: false,
                            active: false,
                            run: false,
                            notes: Vec::new(),
                            expr: cur_expr,
                            expr_explicit,
                            art: cur_art,
                            art_explicit,
                            slur: false,
                            arp_fx: false,
                        });
                    }
                    Step::Hold => {
                        let prev_arp = row.last().is_some_and(|p| p.arp_fx && p.active);
                        row.push(TrackStep {
                            attack: false,
                            active: held_active,
                            run: false,
                            notes: if held_active {
                                held_notes.clone()
                            } else {
                                Vec::new()
                            },
                            expr: cur_expr,
                            expr_explicit,
                            art: cur_art,
                            art_explicit,
                            slur: false,
                            arp_fx: held_active && prev_arp,
                        });
                    }
                    _ => {
                        let notes = if !cell.is_empty() {
                            cell.iter()
                                .flat_map(|&sub| {
                                    resolve_note_step(sub, tr.kind, base, sec, chord, tr.voices)
                                })
                                .collect()
                        } else {
                            resolve_note_step(step, tr.kind, base, sec, chord, tr.voices)
                        };
                        let active = !notes.is_empty();
                        held_notes = if is_run {
                            notes.last().copied().into_iter().collect()
                        } else {
                            notes.clone()
                        };
                        held_active = active;
                        row.push(TrackStep {
                            attack: active,
                            active,
                            run: is_run,
                            notes,
                            expr: cur_expr,
                            expr_explicit,
                            art: cur_art,
                            art_explicit,
                            slur: fx.slur.is_some(),
                            arp_fx: active && fx.arp_ticks > 0,
                        });
                    }
                }
            }
            grid.push(row);
        }

        sections.push(ResolvedSec {
            form_pos,
            sec_idx,
            name: sec.name.clone(),
            bars: sec.bars,
            bar: sec.bar,
            beat: sec.beat,
            tonic: sec.tonic,
            mode: sec.mode,
            bpm_approx: approx_bpm(sec),
            chords: sec.chords.clone(),
            step_secs,
            grid,
        });
    }

    ResolvedSong {
        name: song.name.clone(),
        seed,
        form_idx,
        orchestral: song.hall.is_some() || song.stage.is_some(),
        track_names: data.tracks.iter().map(|t| t.name.clone()).collect(),
        track_insts,
        track_buses: data.tracks.iter().map(|t| t.bus).collect(),
        track_kinds: data.tracks.iter().map(|t| t.kind).collect(),
        sections,
    }
}

fn compact_note(midi: i32) -> String {
    note_name(midi).replace('-', "")
}

/// Formats a resolved pitch score per bar, showing chords and absolute note names.
pub fn format_score(
    song: &ResolvedSong,
    sec_filter: Option<&str>,
    bars_filter: Option<(u32, u32)>,
) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# Score: {} (seed {})", song.name, song.seed);
    let mut matched_any = false;

    for sec in &song.sections {
        if let Some(f) = sec_filter
            && !sec.name.eq_ignore_ascii_case(f)
        {
            continue;
        }
        matched_any = true;
        let _ = writeln!(
            out,
            "\n=== [{}] {} ({} {:?}, {:.0} bpm, {} bars x {} steps) ===",
            sec.form_pos,
            sec.name,
            compact_note(60 + sec.tonic).trim_end_matches(|c: char| c.is_ascii_digit()),
            sec.mode,
            sec.bpm_approx,
            sec.bars,
            sec.bar
        );

        let (lo_bar, hi_bar) = bars_filter.unwrap_or((1, sec.bars));
        for b in lo_bar.max(1)..=hi_bar.min(sec.bars) {
            let start = ((b - 1) * sec.bar) as usize;
            let end = (b * sec.bar) as usize;
            let c1 = sec
                .chords
                .get((b as usize - 1) * 2)
                .map(|&c| chord_name(sec.tonic, c, sec.mode))
                .unwrap_or_else(|| "-".into());
            let c2 = sec
                .chords
                .get((b as usize - 1) * 2 + 1)
                .map(|&c| chord_name(sec.tonic, c, sec.mode))
                .unwrap_or_else(|| c1.clone());
            let chord_str = if c1 == c2 { c1 } else { format!("{c1}/{c2}") };

            // Collect sounding tracks for this bar.
            let mut lines: Vec<(i32, String)> = Vec::new();
            for (ti, name) in song.track_names.iter().enumerate() {
                let slice = &sec.grid[ti][start..end];
                if !slice.iter().any(|st| st.active) {
                    continue;
                }
                let mut tokens = Vec::new();
                let mut sum_pitch = 0i64;
                let mut count_pitch = 0i64;

                for (off, st) in slice.iter().enumerate() {
                    if st.attack {
                        let sep = if st.run { "_" } else { "+" };
                        let pstr = st
                            .notes
                            .iter()
                            .map(|&m| compact_note(m))
                            .collect::<Vec<_>>()
                            .join(sep);
                        for &m in &st.notes {
                            sum_pitch += i64::from(m);
                            count_pitch += 1;
                        }
                        let mut tag = String::new();
                        if st.art_explicit || off == 0 {
                            let _ = write!(tag, "@{}", st.art);
                        }
                        if st.expr_explicit || (off == 0 && st.expr != 5) {
                            let _ = write!(tag, ":e{}", st.expr);
                        }
                        if st.slur {
                            tag.push_str(":l");
                        }
                        tokens.push(format!("{pstr}{tag}@{}", off + 1));
                    } else if st.active && off == 0 {
                        let pstr = st
                            .notes
                            .iter()
                            .map(|&m| compact_note(m))
                            .collect::<Vec<_>>()
                            .join("+");
                        for &m in &st.notes {
                            sum_pitch += i64::from(m);
                            count_pitch += 1;
                        }
                        tokens.push(format!("({pstr} tie)"));
                    } else if st.active && st.expr_explicit {
                        tokens.push(format!("-:e{}@{}", st.expr, off + 1));
                    }
                }
                let avg = if count_pitch > 0 {
                    (sum_pitch / count_pitch) as i32
                } else {
                    0
                };
                lines.push((avg, format!("    {name:<8} {}", tokens.join(" "))));
            }

            let _ = writeln!(out, "  Bar {:>2} | {:<10}", b, chord_str);
            if lines.is_empty() {
                let _ = writeln!(out, "    (tacet)");
            } else {
                // Highest pitch first, like an orchestral score.
                lines.sort_by_key(|a| std::cmp::Reverse(a.0));
                for (_, line) in lines {
                    let _ = writeln!(out, "{line}");
                }
            }
        }
    }

    if !matched_any {
        let _ = writeln!(
            out,
            "(no section matched {:?}; available: {})",
            sec_filter.unwrap_or(""),
            song.sections
                .iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    out
}

fn cell_glyph(steps: &[TrackStep], kind: TrackKind) -> char {
    let active: Vec<&TrackStep> = steps.iter().filter(|s| s.active).collect();
    if active.is_empty() {
        return '.';
    }
    let short_art = active.iter().all(|s| {
        matches!(s.art, "spic" | "stac" | "pizz") || kind == TrackKind::Drum
    });
    let max_expr = active.iter().map(|s| s.expr).max().unwrap_or(5);
    if short_art {
        return if max_expr >= 6 { 'X' } else { 'x' };
    }
    match max_expr {
        0..=2 => ',',
        3..=4 => '-',
        5..=6 => '=',
        _ => '#',
    }
}

/// Formats a compact ASCII orchestration density timeline.
///
/// Full song: 1 column per bar. Single section (`sec_filter = Some(...)`): 1 column per beat.
pub fn format_roll(song: &ResolvedSong, sec_filter: Option<&str>) -> String {
    let mut out = String::new();
    let by_beat = sec_filter.is_some();
    let _ = writeln!(
        out,
        "# Roll: {} (seed {}, {})  legend: . rest  , pp/p  - mp  = mf/f  # ff/fff  x/X short/perc",
        song.name,
        song.seed,
        if by_beat { "1 col = 1 beat" } else { "1 col = 1 bar" }
    );

    let secs: Vec<&ResolvedSec> = song
        .sections
        .iter()
        .filter(|s| sec_filter.is_none_or(|f| s.name.eq_ignore_ascii_case(f)))
        .collect();
    if secs.is_empty() {
        let _ = writeln!(out, "(no matching section)");
        return out;
    }

    // Build column spans: (sec_idx_in_slice, start_step, end_step, is_sec_start)
    let mut cols: Vec<(usize, usize, usize, bool)> = Vec::new();
    let mut header = String::from("             ");
    let mut ruler = String::from("             ");

    for (si, sec) in secs.iter().enumerate() {
        if si > 0 {
            header.push(' ');
            ruler.push('|');
        }
        let step_per_col = if by_beat {
            sec.beat.max(1) as usize
        } else {
            sec.bar.max(1) as usize
        };
        let total = (sec.bars * sec.bar) as usize;
        let ncols = total.div_ceil(step_per_col);

        let mut lbl: String = sec.name.chars().take(ncols.max(1)).collect();
        while lbl.len() < ncols {
            lbl.push(' ');
        }
        header.push_str(&lbl[..ncols]);

        for c in 0..ncols {
            let start = c * step_per_col;
            let end = ((c + 1) * step_per_col).min(total);
            cols.push((si, start, end, c == 0 && si > 0));
            let mark = if by_beat {
                let bar_n = start / sec.bar.max(1) as usize + 1;
                if start.is_multiple_of(sec.bar.max(1) as usize) {
                    char::from_digit((bar_n % 10) as u32, 10).unwrap_or('+')
                } else {
                    '.'
                }
            } else {
                let n = (c + 1) % 10;
                char::from_digit(n as u32, 10).unwrap_or('0')
            };
            ruler.push(mark);
        }
    }

    let _ = writeln!(out, "{header}");
    let _ = writeln!(out, "{ruler}");

    for (ti, name) in song.track_names.iter().enumerate() {
        let mut line = format!("{name:<12} ");
        for &(si, start, end, sep) in &cols {
            if sep {
                line.push('|');
            }
            let ch = cell_glyph(&secs[si].grid[ti][start..end], song.track_kinds[ti]);
            line.push(ch);
        }
        let _ = writeln!(out, "{line}");
    }

    // Active track count + overall pitch floor/ceiling summary.
    let mut active_line = format!("{:<12} ", "active(hex)");
    let mut lo_all = i32::MAX;
    let mut hi_all = i32::MIN;
    for &(si, start, end, sep) in &cols {
        if sep {
            active_line.push('|');
        }
        let mut cnt = 0usize;
        for ti in 0..song.track_names.len() {
            let slice = &secs[si].grid[ti][start..end];
            if slice.iter().any(|s| s.active) {
                cnt += 1;
                for st in slice {
                    for &m in &st.notes {
                        if song.track_kinds[ti] != TrackKind::Drum {
                            lo_all = lo_all.min(m);
                            hi_all = hi_all.max(m);
                        }
                    }
                }
            }
        }
        let ch = if cnt == 0 {
            '.'
        } else if cnt < 16 {
            char::from_digit(cnt as u32, 16)
                .unwrap_or('+')
                .to_ascii_uppercase()
        } else {
            '+'
        };
        active_line.push(ch);
    }
    let _ = writeln!(out, "{active_line}");
    if lo_all <= hi_all {
        let _ = writeln!(
            out,
            "pitch span: {} .. {} (MIDI {lo_all}..{hi_all})",
            compact_note(lo_all),
            compact_note(hi_all)
        );
    }
    out
}

/// Parses `# intent:` lines from raw TOML source.
///
/// Example:
/// `# intent: Vista lead=vln1,fl energy=8 tension=4 withhold=choir,cymbals`
pub fn parse_intents(raw_toml: &str) -> BTreeMap<String, SectionIntent> {
    let mut out = BTreeMap::new();
    for line in raw_toml.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed
            .strip_prefix("# intent:")
            .or_else(|| trimmed.strip_prefix("#intent:"))
        else {
            continue;
        };
        let mut parts = rest.split_whitespace();
        let Some(sec_name) = parts.next() else {
            continue;
        };
        let mut intent = SectionIntent {
            section: sec_name.to_string(),
            ..Default::default()
        };
        for kv in parts {
            let Some((k, v)) = kv.split_once('=') else {
                continue;
            };
            match k {
                "lead" | "foreground" => {
                    intent.lead = v
                        .split(',')
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect();
                }
                "withhold" => {
                    intent.withhold = v
                        .split(',')
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect();
                }
                "energy" => {
                    intent.energy = v.parse::<u8>().ok();
                }
                "tension" => {
                    intent.tension = v.parse::<u8>().ok();
                }
                _ => {}
            }
        }
        out.insert(sec_name.to_lowercase(), intent);
    }
    out
}

/// A parsed `# lint: ok [CODE [SECTION[:BAR]]]` suppression rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suppression {
    pub code: String,
    pub section: Option<String>,
    pub bar: Option<u32>,
}

impl Suppression {
    fn matches(&self, item: &LintItem) -> bool {
        if self.code != "*" && self.code != item.code {
            return false;
        }
        if let Some(sec) = &self.section
            && !sec.eq_ignore_ascii_case(&item.section)
        {
            return false;
        }
        if let Some(b) = self.bar
            && item.bar != Some(b)
        {
            return false;
        }
        true
    }
}

/// Parses inline `# lint: ok [CODE [SECTION[:BAR]]]` suppressions from raw TOML text.
pub fn parse_suppressions(raw_toml: &str) -> Vec<Suppression> {
    let mut rules = Vec::new();
    for line in raw_toml.lines() {
        if let Some((_, rest)) = line.split_once("# lint: ok") {
            let mut parts = rest.split_whitespace();
            let code = parts.next().unwrap_or("*").to_uppercase();
            let (section, bar) = match parts.next() {
                None => (None, None),
                Some(scope) => match scope.split_once(':') {
                    Some((s, b)) => (Some(s.to_string()), b.parse::<u32>().ok()),
                    None => (Some(scope.to_string()), None),
                },
            };
            rules.push(Suppression { code, section, bar });
        }
    }
    rules
}

fn map_sample_art(art: &str) -> &str {
    match art {
        "leg" | "marc" | "sfz" => "sus",
        _ => art,
    }
}

fn nearest_zone_shift(zones: &[Zone], id: &str, art: &str, midi: i32) -> Option<(i32, i32)> {
    let key = map_sample_art(art);
    let mut best: Option<(i32, i32)> = None;
    for z in zones
        .iter()
        .filter(|z| !z.release && z.id == id && z.art == key && (z.lo..=z.hi).contains(&midi))
    {
        if z.unpitched {
            return Some((midi, 0));
        }
        let shift = (midi - z.root).abs();
        if best.is_none_or(|(_, b)| shift < b) {
            best = Some((z.root, shift));
        }
    }
    best
}

fn check_sample_zones(
    inst: &Instrument,
    manifests: &BTreeMap<String, Manifest>,
    sec: &ResolvedSec,
    ti: usize,
    track_name: &str,
    items: &mut Vec<LintItem>,
) {
    let Some(spec) = &inst.sample else {
        return;
    };
    let manifest = manifests.get(&spec.pack);
    let mut sparse_seen: BTreeSet<(u32, i32, &str)> = BTreeSet::new();
    let mut range_seen: BTreeSet<(u32, i32, &str)> = BTreeSet::new();

    for (s, st) in sec.grid[ti].iter().enumerate() {
        if !st.attack {
            continue;
        }
        let bar = s as u32 / sec.bar.max(1) + 1;
        let mapped = map_sample_art(st.art);
        if !spec.arts.is_empty() && !spec.arts.iter().any(|a| a == mapped) {
            if range_seen.insert((bar, -1, st.art)) {
                items.push(LintItem {
                    severity: Severity::Error,
                    code: "SAMPLE_ART",
                    section: sec.name.clone(),
                    bar: Some(bar),
                    track: Some(track_name.to_string()),
                    message: format!(
                        "{}: articulation @{} (maps to @{mapped}) is not in recorded arts {:?}",
                        inst.name, st.art, spec.arts
                    ),
                });
            }
            continue;
        }
        for &midi in &st.notes {
            if midi < spec.range[0] || midi > spec.range[1] {
                if range_seen.insert((bar, midi, st.art)) {
                    items.push(LintItem {
                        severity: Severity::Error,
                        code: "SAMPLE_RANGE",
                        section: sec.name.clone(),
                        bar: Some(bar),
                        track: Some(track_name.to_string()),
                        message: format!(
                            "{} {} (MIDI {midi}) @{} outside range {}..{}",
                            inst.name,
                            compact_note(midi),
                            st.art,
                            spec.range[0],
                            spec.range[1]
                        ),
                    });
                }
                continue;
            }
            if let Some(m) = manifest {
                match nearest_zone_shift(&m.zone, &spec.id, st.art, midi) {
                    None => {
                        if range_seen.insert((bar, midi, st.art)) {
                            items.push(LintItem {
                                severity: Severity::Error,
                                code: "SAMPLE_RANGE",
                                section: sec.name.clone(),
                                bar: Some(bar),
                                track: Some(track_name.to_string()),
                                message: format!(
                                    "{} {} (MIDI {midi}) @{}: no recorded zone in pack {}",
                                    inst.name,
                                    compact_note(midi),
                                    st.art,
                                    spec.pack
                                ),
                            });
                        }
                    }
                    Some((root, shift)) if shift > 2 => {
                        if sparse_seen.insert((bar, midi, st.art)) {
                            let dir = if midi > root { "+" } else { "-" };
                            items.push(LintItem {
                                severity: Severity::Warn,
                                code: "SAMPLE_SPARSE",
                                section: sec.name.clone(),
                                bar: Some(bar),
                                track: Some(track_name.to_string()),
                                message: format!(
                                    "{} {} (MIDI {midi}) @{} shifts {dir}{shift} st from recorded root {} (MIDI {root})",
                                    inst.name,
                                    compact_note(midi),
                                    st.art,
                                    compact_note(root)
                                ),
                            });
                        }
                    }
                    Some(_) => {}
                }
            }
        }
    }
}

/// Runs sample-zone and musical heuristics on a resolved song.
///
/// Warnings are advisory and never gate playback; inline `# lint: ok [CODE]` suppresses matching
/// warnings/observations.
pub fn lint_song(
    lib: &Library,
    song_idx: usize,
    song: &ResolvedSong,
    raw_toml: Option<&str>,
) -> LintReport {
    let song_model = &lib.songs[song_idx];
    let suppressions = raw_toml.map(parse_suppressions).unwrap_or_default();

    // Open unique sample pack manifests once (metadata only, zero WAV reads).
    let mut manifests: BTreeMap<String, Manifest> = BTreeMap::new();
    for &inst_idx in &song.track_insts {
        if let Some(spec) = &lib.instruments[inst_idx].sample
            && !manifests.contains_key(&spec.pack)
            && let Ok((_, m)) = Manifest::open(&spec.pack)
        {
            manifests.insert(spec.pack.clone(), m);
        }
    }

    let mut raw_items: Vec<LintItem> = Vec::new();
    let ntr = song.track_names.len();
    let mut track_ever_active = vec![false; ntr];

    for sec in &song.sections {
        let total_steps = (sec.bars * sec.bar) as usize;
        if total_steps == 0 {
            continue;
        }

        // 1. Per-track checks: sample zones, wind/brass breath gaps, flat dynamics.
        for (ti, used) in track_ever_active.iter_mut().enumerate().take(ntr) {
            let inst = &lib.instruments[song.track_insts[ti]];
            let tname = &song.track_names[ti];
            let row = &sec.grid[ti];
            if row.iter().any(|s| s.active) {
                *used = true;
            }
            check_sample_zones(inst, &manifests, sec, ti, tname, &mut raw_items);

            // Wind/brass continuous phrase without a real breath (>= 0.25s of rest) over 9.5 s.
            let is_breath_inst = matches!(song.track_buses[ti], 1 | 2);
            if song.orchestral && is_breath_inst {
                let mut run_s = 0.0f32;
                let mut rest_s = 0.0f32;
                let mut run_start_bar = 1u32;
                let mut reported = false;
                for (s, st) in row.iter().enumerate() {
                    if st.active {
                        if run_s == 0.0 {
                            run_start_bar = s as u32 / sec.bar.max(1) + 1;
                        }
                        rest_s = 0.0;
                        run_s += sec.step_secs[s];
                        if run_s > 9.5 && !reported {
                            raw_items.push(LintItem {
                                severity: Severity::Warn,
                                code: "WIND_BREATH",
                                section: sec.name.clone(),
                                bar: Some(run_start_bar),
                                track: Some(tname.clone()),
                                message: format!(
                                    "continuous wind/brass phrase lasts {run_s:.1}s with no >=0.25s rest to breathe"
                                ),
                            });
                            reported = true;
                        }
                    } else {
                        rest_s += sec.step_secs[s];
                        if rest_s >= 0.25 {
                            run_s = 0.0;
                            reported = false;
                        } else if run_s > 0.0 {
                            run_s += sec.step_secs[s];
                        }
                    }
                }
            }

            // Dense attacks into heavy [fx] ping-pong echo blur into mud.
            if song_model.space
                && song_model.fx.echo_feedback >= 0.45
                && inst.echo >= 0.25
                && sec.bar >= 8
            {
                let mut dense_bars = 0u32;
                for b in 0..sec.bars {
                    let a = (b * sec.bar) as usize;
                    let z = ((b + 1) * sec.bar) as usize;
                    let attacks = row[a..z].iter().filter(|s| s.attack).count();
                    if attacks * 100 >= sec.bar as usize * 80 {
                        dense_bars += 1;
                    }
                }
                if dense_bars >= 2 {
                    raw_items.push(LintItem {
                        severity: Severity::Warn,
                        code: "ECHO_DENSITY",
                        section: sec.name.clone(),
                        bar: Some(1),
                        track: Some(tname.clone()),
                        message: format!(
                            "dense attacks on {dense_bars} bars into heavy echo (echo={:.2}, fb={:.2}); add rests so echoes breathe",
                            inst.echo, song_model.fx.echo_feedback
                        ),
                    });
                }
            }

            // Flat dynamics on sustained orchestral tracks (>= 4 bars active with zero :eN marks).
            if song.orchestral && sec.bars >= 4 && song.track_kinds[ti] != TrackKind::Drum {
                let active_steps = row.iter().filter(|s| s.active).count();
                let explicit_marks = row.iter().filter(|s| s.expr_explicit).count();
                let sus_steps = row
                    .iter()
                    .filter(|s| s.active && matches!(s.art, "sus" | "leg" | "trem"))
                    .count();
                if active_steps >= (sec.bar * 4) as usize
                    && sus_steps * 2 >= active_steps
                    && explicit_marks == 0
                {
                    raw_items.push(LintItem {
                        severity: Severity::Warn,
                        code: "FLAT_DYNAMICS",
                        section: sec.name.clone(),
                        bar: Some(1),
                        track: Some(tname.clone()),
                        message: format!(
                            "sustained for {}+ bars with no :eN dynamic mark or hairpin",
                            active_steps / sec.bar.max(1) as usize
                        ),
                    });
                }
            }
        }

        // 2. Wall-of-sound check: >= 85% of tracks active over >= 85% of bars in a section > 8 bars.
        if song.orchestral && ntr >= 6 && sec.bars > 8 {
            let mut busy_bars = 0u32;
            for b in 0..sec.bars {
                let start = (b * sec.bar) as usize;
                let end = ((b + 1) * sec.bar) as usize;
                let active_tracks = (0..ntr)
                    .filter(|&ti| sec.grid[ti][start..end].iter().any(|s| s.active))
                    .count();
                if active_tracks * 100 >= ntr * 85 {
                    busy_bars += 1;
                }
            }
            if busy_bars * 100 >= sec.bars * 85 {
                raw_items.push(LintItem {
                    severity: Severity::Warn,
                    code: "WALL_OF_SOUND",
                    section: sec.name.clone(),
                    bar: None,
                    track: None,
                    message: format!(
                        "{busy_bars}/{} bars have >=85% of tracks active simultaneously; consider thinning or handoffs",
                        sec.bars
                    ),
                });
            }
        }

        // 3. Step-by-step vertical checks: low-interval mud, overlapping arps, voice pressure, clashes.
        let mut low_mud_pairs: BTreeSet<(u32, usize, usize)> = BTreeSet::new();
        let mut arp_overlap_bars: BTreeSet<u32> = BTreeSet::new();
        let mut voice_cap_warned = false;
        let mut clash_streak: BTreeMap<(usize, usize, i32, i32), (u32, u32)> = BTreeMap::new();
        let mut reported_clashes: BTreeSet<(u32, usize, usize)> = BTreeSet::new();

        for s in 0..total_steps {
            let bar = s as u32 / sec.bar.max(1) + 1;
            let mut pitched: Vec<(usize, i32)> = Vec::new();
            let mut arp_tracks: Vec<usize> = Vec::new();
            let mut est_voices = 0usize;
            for ti in 0..ntr {
                let st = &sec.grid[ti][s];
                if st.active {
                    let inst = &lib.instruments[song.track_insts[ti]];
                    // Rough estimate of concurrent voices including long-release tails.
                    let mult = if inst.env.r >= 1500.0 { 3 } else if inst.env.r >= 600.0 { 2 } else { 1 };
                    est_voices += st.notes.len().max(1) * mult;
                    if st.arp_fx {
                        arp_tracks.push(ti);
                    }
                }
                if song.track_kinds[ti] == TrackKind::Drum {
                    continue;
                }
                if st.active && !st.run {
                    let inst = &lib.instruments[song.track_insts[ti]];
                    let unpitched = matches!(inst.voice, VoiceKind::Drum | VoiceKind::Noise)
                        || inst
                            .sample
                            .as_ref()
                            .is_some_and(|sp| matches!(sp.id.as_str(), "cymbals" | "gran_cassa"));
                    if !unpitched {
                        for &m in &st.notes {
                            pitched.push((ti, m));
                        }
                    }
                }
            }
            if song_model.polyphony.is_none() && est_voices >= 40 && !voice_cap_warned {
                voice_cap_warned = true;
                raw_items.push(LintItem {
                    severity: Severity::Warn,
                    code: "VOICE_CAP",
                    section: sec.name.clone(),
                    bar: Some(bar),
                    track: None,
                    message: format!(
                        "estimated ~{est_voices} concurrent voices with release tails; set `polyphony = 96` to avoid 48-voice stealing"
                    ),
                });
            }
            if arp_tracks.len() >= 2 && arp_overlap_bars.insert(bar) {
                let names = arp_tracks
                    .iter()
                    .map(|&ti| song.track_names[ti].as_str())
                    .collect::<Vec<_>>()
                    .join("+");
                raw_items.push(LintItem {
                    severity: Severity::Warn,
                    code: "ARP_OVERLAP",
                    section: sec.name.clone(),
                    bar: Some(bar),
                    track: Some(names),
                    message: "multiple tracks running fast :a/:k arpeggios simultaneously".into(),
                });
            }
            pitched.sort_by_key(|&(_, m)| m);

            // Low-interval limit check: report every distinct muddy pair per bar (all pitched songs).
            for w in pitched.windows(2) {
                let (t1, m1) = w[0];
                let (t2, m2) = w[1];
                let iv = m2 - m1;
                let muddy =
                    (m1 < 40 && (1..=6).contains(&iv)) || (m1 < 48 && (1..=4).contains(&iv));
                let pair = (bar, t1.min(t2), t1.max(t2));
                if muddy && low_mud_pairs.insert(pair) {
                    raw_items.push(LintItem {
                        severity: Severity::Warn,
                        code: "LOW_INTERVAL",
                        section: sec.name.clone(),
                        bar: Some(bar),
                        track: Some(format!("{}+{}", song.track_names[t1], song.track_names[t2])),
                        message: format!(
                            "close low interval {} + {} ({iv} st below C3); wide intervals (5ths/8ves) stay cleaner",
                            compact_note(m1),
                            compact_note(m2)
                        ),
                    });
                }
            }

            // Sustained non-chord minor-2nd (1 st) or tritone (6 st) between distinct tracks.
            let half_idx = (s as u32 * 2 / sec.bar.max(1)) as usize;
            let chord_pcs: BTreeSet<i32> = sec
                .chords
                .get(half_idx)
                .map(|&c| {
                    c.tones(sec.mode)
                        .into_iter()
                        .map(|t| (sec.tonic + t).rem_euclid(12))
                        .collect()
                })
                .unwrap_or_default();

            let mut active_pairs: BTreeSet<(usize, usize, i32, i32)> = BTreeSet::new();
            for i in 0..pitched.len() {
                for j in (i + 1)..pitched.len() {
                    let (t1, m1) = pitched[i];
                    let (t2, m2) = pitched[j];
                    if t1 == t2 {
                        continue;
                    }
                    let iv = (m2 - m1).rem_euclid(12);
                    if (iv == 1 || iv == 11) && (m2 - m1) <= 13 {
                        let pc1 = m1.rem_euclid(12);
                        let pc2 = m2.rem_euclid(12);
                        let both_chord = chord_pcs.contains(&pc1) && chord_pcs.contains(&pc2);
                        if !both_chord {
                            let key = if t1 < t2 { (t1, t2, m1, m2) } else { (t2, t1, m2, m1) };
                            active_pairs.insert(key);
                            let entry = clash_streak.entry(key).or_insert((0, bar));
                            entry.0 += 1;
                            if entry.0 == 3
                                && reported_clashes.insert((entry.1, key.0, key.1))
                            {
                                raw_items.push(LintItem {
                                    severity: Severity::Info,
                                    code: "HARMONIC_CLASH",
                                    section: sec.name.clone(),
                                    bar: Some(entry.1),
                                    track: Some(format!(
                                        "{}/{}",
                                        song.track_names[key.0], song.track_names[key.1]
                                    )),
                                    message: format!(
                                        "sustained semitone clash {} vs {} (check if intentional suspension)",
                                        compact_note(key.2),
                                        compact_note(key.3)
                                    ),
                                });
                            }
                        }
                    }
                }
            }
            clash_streak.retain(|k, _| active_pairs.contains(k));
        }
    }

    // Unused tracks across the entire resolved form (Drift generates notes at runtime).
    for (ti, &used) in track_ever_active.iter().enumerate() {
        if !used && song.track_kinds[ti] != TrackKind::Drift {
            raw_items.push(LintItem {
                severity: Severity::Info,
                code: "UNUSED_TRACK",
                section: "(song)".into(),
                bar: None,
                track: Some(song.track_names[ti].clone()),
                message: "track never plays in the resolved form".into(),
            });
        }
    }

    // Apply suppressions (never suppress Errors).
    let mut items = Vec::with_capacity(raw_items.len());
    let mut suppressed = 0usize;
    for item in raw_items {
        if item.severity != Severity::Error && suppressions.iter().any(|r| r.matches(&item)) {
            suppressed += 1;
        } else {
            items.push(item);
        }
    }
    items.sort_by_key(|a| a.severity);
    LintReport { items, suppressed }
}

/// Evaluates declared `# intent:` entries against measured per-section audio metrics.
pub fn check_intents(
    intents: &BTreeMap<String, SectionIntent>,
    metrics: &[SectionMetric],
) -> Vec<String> {
    if intents.is_empty() {
        return Vec::new();
    }
    let mut notes = Vec::new();
    let mut energy_pairs: Vec<(String, u8, f64)> = Vec::new();

    for m in metrics {
        let Some(intent) = intents.get(&m.name.to_lowercase()) else {
            continue;
        };
        if let Some(e) = intent.energy {
            energy_pairs.push((m.name.clone(), e, m.lufs));
        }
        // Check declared lead tracks using active-only RMS (so brief solos aren't penalized for rests).
        let top_db = m
            .track_rms_db
            .first()
            .map(|(_, db)| *db)
            .unwrap_or(-120.0);
        for lead in &intent.lead {
            let active_db = m.track_active_db.get(lead).copied();
            let whole_db = m
                .track_rms_db
                .iter()
                .find(|(n, _)| n == lead)
                .map(|(_, d)| *d);
            match active_db.or(whole_db) {
                None => notes.push(format!(
                    "  INTENT {}: declared lead `{lead}` is silent",
                    m.name
                )),
                Some(db) if db < top_db - 6.0 => notes.push(format!(
                    "  INTENT {}: declared lead `{lead}` ({db:.1} dB active) sits {:.1} dB under loudest track `{}` ({top_db:.1} dB)",
                    m.name,
                    top_db - db,
                    m.track_rms_db[0].0
                )),
                Some(db) => notes.push(format!(
                    "  OK     {}: lead `{lead}` audible ({db:.1} dB active)",
                    m.name
                )),
            }
        }
        // Check withheld tracks against actual score notes (not hall reverb tail bleeding from prior section).
        for w in &intent.withhold {
            if m.score_active.contains(w) {
                let db = m
                    .track_rms_db
                    .iter()
                    .find(|(n, _)| n == w)
                    .map(|(_, d)| *d)
                    .unwrap_or(-120.0);
                notes.push(format!(
                    "  INTENT {}: withheld track `{w}` plays in score ({db:.1} dB)",
                    m.name
                ));
            }
        }
    }

    // Check monotonic relative energy ordering for distinct targets (>= 2 points apart).
    for i in 0..energy_pairs.len() {
        for j in (i + 1)..energy_pairs.len() {
            let (n1, e1, l1) = &energy_pairs[i];
            let (n2, e2, l2) = &energy_pairs[j];
            if *e2 >= *e1 + 2 && *l2 < *l1 - 0.5 {
                notes.push(format!(
                    "  INTENT arc: `{n2}` (energy={e2}, {l2:.1} LUFS) is quieter than `{n1}` (energy={e1}, {l1:.1} LUFS)"
                ));
            } else if *e1 >= *e2 + 2 && *l1 < *l2 - 0.5 {
                notes.push(format!(
                    "  INTENT arc: `{n1}` (energy={e1}, {l1:.1} LUFS) is quieter than `{n2}` (energy={e2}, {l2:.1} LUFS)"
                ));
            }
        }
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{library, read_song};

    #[test]
    fn score_resolves_builtin_orch2_pitches_and_divisi() {
        let lib = library();
        let idx = lib
            .songs
            .iter()
            .position(|s| s.name == "orch2-00-throne-bench")
            .unwrap();
        let resolved = resolve_song(&lib, idx, 1);
        assert_eq!(resolved.sections[0].name, "Omen");
        let text = format_score(&resolved, Some("Omen"), Some((1, 2)));
        assert!(text.contains("Bar  1"), "{text}");
        assert!(text.contains("C2@sus:e4@1"), "bassoon should resolve to C2: {text}");
        assert!(text.contains("G#2@sus:e3@1"), "celli bar 2 should resolve to G#2: {text}");

        let roll = format_roll(&resolved, None);
        assert!(roll.contains("Omen"), "{roll}");
        assert!(roll.contains("active(hex)"), "{roll}");
    }

    #[test]
    fn lint_catches_low_interval_mud_and_honors_suppression() {
        let mut lib = library();
        let raw = r#"
name = "lint-fixture"
mood = "lint test"
key = "C"
mode = "major"
bar = 8
bpm = 96
beat = 2
forms = ["A"]

[hall]
size = 1.0

[[tracks]]
name = "vc"
inst = "o2_celli"
seat = "vc"
kind = "melody"
octave = 2
vel = 0.7

[[tracks]]
name = "bn"
inst = "o2_bassoon"
seat = "bn"
kind = "melody"
octave = 2
vel = 0.7

[sections.A]
bars = 4
chords = "1 1 1 1"
[sections.A.play]
vc = "1 - - - - - - - | % | % | %"
bn = "2 - - - - - - - | % | % | %"
"#;
        let song = read_song(raw).unwrap();
        let idx = lib.songs.len();
        lib.songs.push(song);
        let resolved = resolve_song(&lib, idx, 1);

        let report = lint_song(&lib, idx, &resolved, Some(raw));
        assert!(
            report.items.iter().any(|i| i.code == "LOW_INTERVAL"),
            "expected LOW_INTERVAL warning: {:?}",
            report.items
        );
        assert!(
            report.items.iter().any(|i| i.code == "WIND_BREATH"),
            "expected WIND_BREATH warning for 10s nonstop bassoon: {:?}",
            report.items
        );
        assert!(
            report.items.iter().any(|i| i.code == "FLAT_DYNAMICS"),
            "expected FLAT_DYNAMICS warning: {:?}",
            report.items
        );

        let suppressed_raw = format!("# lint: ok LOW_INTERVAL A:1\n{raw}");
        let report2 = lint_song(&lib, idx, &resolved, Some(&suppressed_raw));
        assert!(
            !report2
                .items
                .iter()
                .any(|i| i.code == "LOW_INTERVAL" && i.bar == Some(1)),
            "bar-scoped suppression failed: {:?}",
            report2.items
        );
        assert!(
            report2
                .items
                .iter()
                .any(|i| i.code == "LOW_INTERVAL" && i.bar == Some(2)),
            "bar-scoped suppression should not suppress bar 2: {:?}",
            report2.items
        );
        assert_eq!(report2.suppressed, 1);
    }

    #[test]
    fn intent_parser_and_checker_detect_mismatches() {
        let raw = r#"
# intent: Quiet lead=fl energy=2 tension=3 withhold=choir
# intent: Climax lead=vln1 energy=8 tension=5
"#;
        let intents = parse_intents(raw);
        assert_eq!(intents.len(), 2);
        let metrics = vec![
            SectionMetric {
                name: "Quiet".into(),
                lufs: -16.0,
                track_rms_db: vec![("choir".into(), -22.0), ("fl".into(), -34.0)],
                track_active_db: [("choir".into(), -22.0), ("fl".into(), -34.0)].into(),
                score_active: ["choir".into(), "fl".into()].into(),
            },
            SectionMetric {
                name: "Climax".into(),
                lufs: -21.0,
                track_rms_db: vec![("vln1".into(), -18.0)],
                track_active_db: [("vln1".into(), -18.0)].into(),
                score_active: ["vln1".into()].into(),
            },
        ];
        let notes = check_intents(&intents, &metrics);
        assert!(notes.iter().any(|n| n.contains("withheld track `choir`")));
        assert!(notes.iter().any(|n| n.contains("declared lead `fl`")));
        assert!(notes.iter().any(|n| n.contains("INTENT arc")));
    }
}
