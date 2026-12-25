//! Pattern editor, song mutation helpers, undo/redo history, QWERTY tracker piano mapping,
//! and clean TOML serialization so songs can be authored and saved right inside RT.

use std::collections::BTreeMap;

use crate::model::{Mode, Pattern, Section, Song, SongFx, Track, TrackKind};
use crate::pattern;

/// Undo / redo history for a song being edited.
#[derive(Clone, Debug, Default)]
pub struct History {
    undo: Vec<Song>,
    redo: Vec<Song>,
}

impl History {
    pub fn push(&mut self, before: Song) {
        self.undo.push(before);
        if self.undo.len() > 64 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn undo(&mut self, current: Song) -> Option<Song> {
        let prev = self.undo.pop()?;
        self.redo.push(current);
        Some(prev)
    }

    pub fn redo(&mut self, current: Song) -> Option<Song> {
        let next = self.redo.pop()?;
        self.undo.push(current);
        Some(next)
    }

    pub fn rename(&mut self, name: &str) {
        for s in self.undo.iter_mut().chain(&mut self.redo) {
            s.name = name.to_owned();
        }
    }
    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

/// Formats an expanded list of step tokens back into a clean bar-lined pattern string.
pub fn format_pattern(tokens: &[String], bar: u32) -> String {
    let bar = bar.max(1) as usize;
    let mut out = String::new();
    for (i, tok) in tokens.iter().enumerate() {
        if i > 0 {
            if i % bar == 0 {
                out.push_str(" | ");
            } else {
                out.push(' ');
            }
        }
        out.push_str(tok);
    }
    out
}

/// Returns the expanded step tokens for `(sec_name, track_name, alt_idx)`.
pub fn expanded_tokens(
    song: &Song,
    sec_name: &str,
    track_name: &str,
    alt_idx: usize,
) -> Vec<String> {
    let Some(sec) = song.sections.get(sec_name) else {
        return Vec::new();
    };
    let total = (sec.bars * song.sec_bar(sec).max(1)) as usize;
    let Some(pat) = sec.play.get(track_name) else {
        return vec![".".into(); total];
    };
    let alts = pat.alts();
    if alts.is_empty() {
        return vec![".".into(); total];
    }
    let raw = alts[alt_idx.min(alts.len() - 1)];
    let mut toks: Vec<String> = pattern::expand(raw)
        .unwrap_or_default()
        .into_iter()
        .map(str::to_string)
        .collect();
    toks.resize(total, ".".into());
    toks
}

/// Sets a single cell's token in `song` after validating syntax for that track's kind.
pub fn set_cell(
    song: &mut Song,
    sec_name: &str,
    track_name: &str,
    alt_idx: usize,
    row: usize,
    token: &str,
) -> Result<(), String> {
    let token = token.trim();
    if token.is_empty() {
        return Err("empty token".into());
    }
    let tr_kind = song
        .tracks
        .iter()
        .find(|t| t.name == track_name)
        .map(|t| t.kind)
        .ok_or_else(|| format!("no track {track_name}"))?;
    // Validate single token & effect syntax before mutating.
    pattern::parse(token, tr_kind)?;
    pattern::parse_fx(token)?;
    let bar = song
        .sections
        .get(sec_name)
        .map(|s| song.sec_bar(s).max(1))
        .unwrap_or_else(|| song.bar.max(1));
    let mut toks = expanded_tokens(song, sec_name, track_name, alt_idx);
    if row >= toks.len() {
        return Err(format!("row {row} out of range"));
    }
    toks[row] = token.to_string();
    let formatted = format_pattern(&toks, bar);
    let sec = song
        .sections
        .get_mut(sec_name)
        .ok_or_else(|| format!("no section {sec_name}"))?;
    let all_rest = toks.iter().all(|t| t == ".");
    match sec.play.get_mut(track_name) {
        Some(Pattern::One(s)) => {
            if all_rest {
                sec.play.remove(track_name);
            } else {
                *s = formatted;
            }
        }
        Some(Pattern::Alts(v)) => {
            if v.is_empty() {
                v.push(formatted);
            } else {
                let ix = alt_idx.min(v.len() - 1);
                v[ix] = formatted;
            }
        }
        None => {
            if !all_rest {
                sec.play
                    .insert(track_name.to_string(), Pattern::One(formatted));
            }
        }
    }
    Ok(())
}

/// Replace one pitch without changing its dynamics, chance or effects.
pub fn replace_pitch(old: &str, pitch: &str) -> String {
    if matches!(pitch, "." | "-") {
        return pitch.into();
    }
    let (body, effects) = old.split_at(old.find(':').unwrap_or(old.len()));
    let marks = &body[body.trim_end_matches(['!', '?', '~']).len()..];
    format!("{pitch}{marks}{effects}")
}
fn effect_kind(fx: &str) -> char {
    match fx.chars().next().unwrap_or_default() {
        'a' | 'k' | 'A' | 'K' => 'a',
        'u' | 'd' => 'u',
        's' | 'f' => 's',
        '<' | '>' => '<',
        other => other,
    }
}
/// Appends or replaces an effect on the token at `(sec_name, track_name, alt_idx, row)`.
/// Pass `""` to strip all effects from the cell.
pub fn set_cell_fx(
    song: &mut Song,
    sec_name: &str,
    track_name: &str,
    alt_idx: usize,
    row: usize,
    fx: &str,
) -> Result<(), String> {
    let toks = expanded_tokens(song, sec_name, track_name, alt_idx);
    let cur = toks
        .get(row)
        .ok_or_else(|| format!("row {row} out of range"))?;
    let base = cur.split(':').next().unwrap_or(cur);
    let fx = fx.trim().trim_start_matches(':');
    let next = if fx.is_empty() {
        base.to_string()
    } else {
        let mut parts: Vec<_> = cur
            .split(':')
            .skip(1)
            .filter(|x| effect_kind(x) != effect_kind(fx))
            .collect();
        parts.push(fx);
        format!("{base}:{}", parts.join(":"))
    };
    set_cell(song, sec_name, track_name, alt_idx, row, &next)
}

/// Updates a section's chord progression string after validating it matches `bars`.
pub fn set_section_chords(song: &mut Song, sec_name: &str, chords: &str) -> Result<(), String> {
    let mode = song
        .sections
        .get(sec_name)
        .map(|s| song.sec_mode(s))
        .unwrap_or(song.mode);
    let sec = song
        .sections
        .get_mut(sec_name)
        .ok_or_else(|| format!("no section {sec_name}"))?;
    let parsed = pattern::chords(chords, mode)?;
    if parsed.len() as u32 != sec.bars * 2 {
        return Err(format!(
            "section {sec_name} has {} bars, but chords cover {} bars",
            sec.bars,
            parsed.len() / 2
        ));
    }
    sec.chords = chords.trim().to_string();
    Ok(())
}

/// Updates or clears a section's rubato/tempo lane after validating against `bars` and `bar`.
pub fn set_section_tempo(song: &mut Song, sec_name: &str, text: &str) -> Result<(), String> {
    let text = text.trim();
    let sec_bar = song
        .sections
        .get(sec_name)
        .map(|s| song.sec_bar(s).max(1))
        .ok_or_else(|| format!("no section {sec_name}"))?;
    let sec = song
        .sections
        .get_mut(sec_name)
        .ok_or_else(|| format!("no section {sec_name}"))?;
    if text.is_empty() {
        sec.tempo = None;
        return Ok(());
    }
    pattern::tempo(text, sec.bars, sec_bar)?;
    sec.tempo = Some(text.to_string());
    Ok(())
}

/// Resizes a section to `new_bars` (1..=32), padding or trimming chords & track patterns cleanly.
pub fn resize_section_bars(song: &mut Song, sec_name: &str, new_bars: u32) -> Result<(), String> {
    let new_bars = new_bars.clamp(1, 32);
    let bar = song
        .sections
        .get(sec_name)
        .map(|s| song.sec_bar(s).max(1))
        .unwrap_or_else(|| song.bar.max(1));
    let new_steps = (new_bars * bar) as usize;
    let sec = song
        .sections
        .get_mut(sec_name)
        .ok_or_else(|| format!("no section {sec_name}"))?;
    if sec.bars == new_bars {
        return Ok(());
    }
    if let Some(lane) = &sec.tempo {
        let mut tokens = pattern::expand(lane)?;
        tokens.resize(new_bars as usize, "100");
        let next = tokens.join(" ");
        pattern::tempo(&next, new_bars, bar)?;
        sec.tempo = Some(next);
    }
    // Expand chord bar tokens.
    let mut chord_toks: Vec<String> = pattern::expand(&sec.chords)
        .unwrap_or_default()
        .into_iter()
        .map(str::to_string)
        .collect();
    let pad_chord = chord_toks.last().cloned().unwrap_or_else(|| "1".into());
    chord_toks.resize(new_bars as usize, pad_chord);
    sec.chords = chord_toks.join(" ");
    sec.bars = new_bars;
    for pat in sec.play.values_mut() {
        match pat {
            Pattern::One(s) => {
                let mut t: Vec<String> = pattern::expand(s)
                    .unwrap_or_default()
                    .into_iter()
                    .map(str::to_string)
                    .collect();
                t.resize(new_steps, ".".into());
                *s = format_pattern(&t, bar);
            }
            Pattern::Alts(alts) => {
                for s in alts {
                    let mut t: Vec<String> = pattern::expand(s)
                        .unwrap_or_default()
                        .into_iter()
                        .map(str::to_string)
                        .collect();
                    t.resize(new_steps, ".".into());
                    *s = format_pattern(&t, bar);
                }
            }
        }
    }
    Ok(())
}

/// Duplicates an existing section under a new unique name and appends it to the chosen arrangement.
pub fn duplicate_section(song: &mut Song, src_name: &str) -> Result<String, String> {
    duplicate_in(song, src_name, 0)
}
pub fn duplicate_in(song: &mut Song, src_name: &str, form: usize) -> Result<String, String> {
    let src = song
        .sections
        .get(src_name)
        .cloned()
        .ok_or_else(|| format!("no section {src_name}"))?;
    let mut idx = 2usize;
    let new_name = loop {
        let cand = format!("{src_name}{idx}");
        if !song.sections.contains_key(&cand) {
            break cand;
        }
        idx += 1;
    };
    song.sections.insert(new_name.clone(), src);
    if let Some(f) = song.forms.get_mut(form) {
        if !f.is_empty() {
            f.push(' ');
        }
        f.push_str(&new_name);
    } else {
        song.forms.push(new_name.clone());
    }
    Ok(new_name)
}

/// Adds a fresh blank section of `bars` bars and appends it to the chosen arrangement.
pub fn add_blank_section(song: &mut Song, bars: u32) -> String {
    blank_in(song, bars, 0)
}
pub fn blank_in(song: &mut Song, bars: u32, form: usize) -> String {
    let bars = bars.clamp(1, 16);
    let mut name = String::new();
    for c in 'A'..='Z' {
        let cand = c.to_string();
        if !song.sections.contains_key(&cand) {
            name = cand;
            break;
        }
    }
    if name.is_empty() {
        let mut n = 1;
        loop {
            let cand = format!("S{n}");
            if !song.sections.contains_key(&cand) {
                name = cand;
                break;
            }
            n += 1;
        }
    }
    let chords = vec!["1"; bars as usize].join(" ");
    song.sections.insert(
        name.clone(),
        Section {
            bars,
            chords,
            play: BTreeMap::new(),
            ..Default::default()
        },
    );
    if let Some(f) = song.forms.get_mut(form) {
        if !f.is_empty() {
            f.push(' ');
        }
        f.push_str(&name);
    } else {
        song.forms.push(name.clone());
    }
    name
}

/// Validates and sets a form string (e.g. `"A A B A"`).
pub fn set_form(song: &mut Song, form_idx: usize, text: &str) -> Result<(), String> {
    let names: Vec<&str> = text.split_whitespace().collect();
    if names.is_empty() {
        return Err("form cannot be empty".into());
    }
    for n in &names {
        if !song.sections.contains_key(*n) {
            return Err(format!("unknown section {n:?}"));
        }
    }
    if form_idx < song.forms.len() {
        song.forms[form_idx] = names.join(" ");
    } else {
        song.forms.push(names.join(" "));
    }
    Ok(())
}

/// Adds a new track to the song with a unique name.
pub fn add_track(song: &mut Song, base_name: &str, inst: &str, kind: TrackKind) -> usize {
    let mut name = base_name.to_string();
    let mut n = 2;
    while song.tracks.iter().any(|t| t.name == name) {
        name = format!("{base_name}{n}");
        n += 1;
    }
    let octave = match kind {
        TrackKind::Bass => 2,
        TrackKind::Arp => 3,
        TrackKind::Melody | TrackKind::Chord | TrackKind::Drift => 4,
        TrackKind::Drum => 3,
    };
    song.tracks.push(Track {
        name,
        inst: inst.to_string(),
        alt: Vec::new(),
        kind,
        octave,
        vel: 0.72,
        pan: 0.0,
        voices: 4,
        gate: 0.9,
        drift: None,
        ..Default::default()
    });
    song.tracks.len() - 1
}

/// Removes track `idx` from the song and all section play maps.
pub fn remove_track(song: &mut Song, idx: usize) -> Result<(), String> {
    if song.tracks.len() <= 1 {
        return Err("a song needs at least one track".into());
    }
    if idx >= song.tracks.len() {
        return Err("track index out of range".into());
    }
    let name = song.tracks.remove(idx).name;
    for sec in song.sections.values_mut() {
        sec.play.remove(&name);
    }
    Ok(())
}

/// Creates a playable 90s demoscene starter song ready for live editing!
pub fn new_song_template(name: &str, inst_names: &[String]) -> Song {
    let pick = |preferred: &[&str]| -> String {
        for p in preferred {
            if inst_names.iter().any(|n| n == p) {
                return (*p).to_string();
            }
        }
        inst_names
            .first()
            .cloned()
            .unwrap_or_else(|| "lead".to_string())
    };
    let lead_inst = pick(&["va_pwm_lead", "chip_pulse", "lead_cs"]);
    let arp_inst = pick(&["chip_arp", "arp_pulse", "arp_saw"]);
    let bass_inst = pick(&["dx_bass", "bass_analog", "bass"]);
    let kick_inst = pick(&["kit_kick", "kick"]);
    let snare_inst = pick(&["kit_snare", "snare"]);
    let hat_inst = pick(&["kit_hat", "hat"]);

    let mut play_a = BTreeMap::new();
    play_a.insert(
        "lead".into(),
        Pattern::One(
            "1 - 3 - 5 - 8 - 7 - 5 - 3 - 2 - | 1 - - - 5 - - - 6 - 5 - 3 - 2 - | 4 - 6 - 8 - 10 - 9 - 8 - 6 - 5 - | 5:v46 - - - - - - - 7 - 5 - 3 - 2 -"
                .into(),
        ),
    );
    play_a.insert(
        "arp".into(),
        Pattern::One(
            "1:k24 - . 1:k24 - . 1:k24 - . 1:k24 - . 1:k24 . 1:k24 . | 1:k24 - . 1:k24 - . 1:k24 - . 1:k24 - . 1:k24 . 1:k24 . | 1:k24 - . 1:k24 - . 1:k24 - . 1:k24 - . 1:k24 . 1:k24 . | 1:k24 - . 1:k24 - . 1:k24 - . 1:k24 - . 1:k24 . 1:k24 ."
                .into(),
        ),
    );
    play_a.insert(
        "bass".into(),
        Pattern::One(
            "1 . 8 1 . 1 8 . 1 . 8 1 . 1 8 8 | 1 . 8 1 . 1 8 . 1 . 8 1 . 1 8 8 | 1 . 8 1 . 1 8 . 1 . 8 1 . 1 8 8 | 1 . 8 1 . 1 8 . 1 . 8 1 . 5 8 ."
                .into(),
        ),
    );
    play_a.insert(
        "kick".into(),
        Pattern::One(
            "X . . . x . . . X . . . x . . . | X . . . x . . . X . . . x . . . | X . . . x . . . X . . . x . . . | X . . . x . . . X . . . x . x ."
                .into(),
        ),
    );
    play_a.insert(
        "snare".into(),
        Pattern::One(
            ". . . . X . . . . . . . X . . . | . . . . X . . . . . . . X . . . | . . . . X . . . . . . . X . . . | . . . . X . . . . . x . X . x:r2 x:r2"
                .into(),
        ),
    );
    play_a.insert(
        "hat".into(),
        Pattern::One(
            ". . x . . . x . . . x . . . x . | . . x . . . x . . . x . . . x . | . . x . . . x . . . x . . . x . | . . x . . . x x . . x . . . x ."
                .into(),
        ),
    );

    let mut sections = BTreeMap::new();
    sections.insert(
        "A".into(),
        Section {
            bars: 4,
            chords: "1 6 4 5M".into(),
            play: play_a,
            ..Default::default()
        },
    );

    Song {
        name: name.to_string(),
        mood: "Custom tracker module".into(),
        scenes: Vec::new(),
        gap_s: [40.0, 120.0],
        key: "A".into(),
        mode: Mode::Minor,
        step_ticks: 7,
        bar: 16,
        gain: 1.2,
        looped: true,
        humanize_ms: 0.0,
        under: 0.0,
        tracks: vec![
            Track {
                name: "lead".into(),
                inst: lead_inst,
                alt: Vec::new(),
                kind: TrackKind::Melody,
                octave: 4,
                vel: 0.68,
                pan: 0.08,
                voices: 4,
                gate: 0.92,
                drift: None,
                ..Default::default()
            },
            Track {
                name: "arp".into(),
                inst: arp_inst,
                alt: Vec::new(),
                kind: TrackKind::Arp,
                octave: 3,
                vel: 0.72,
                pan: -0.25,
                voices: 4,
                gate: 0.92,
                drift: None,
                ..Default::default()
            },
            Track {
                name: "bass".into(),
                inst: bass_inst,
                alt: Vec::new(),
                kind: TrackKind::Bass,
                octave: 1,
                vel: 0.65,
                pan: 0.0,
                voices: 4,
                gate: 0.78,
                drift: None,
                ..Default::default()
            },
            Track {
                name: "kick".into(),
                inst: kick_inst,
                alt: Vec::new(),
                kind: TrackKind::Drum,
                octave: 3,
                vel: 0.68,
                pan: 0.0,
                voices: 4,
                gate: 0.6,
                drift: None,
                ..Default::default()
            },
            Track {
                name: "snare".into(),
                inst: snare_inst,
                alt: Vec::new(),
                kind: TrackKind::Drum,
                octave: 3,
                vel: 0.55,
                pan: -0.1,
                voices: 4,
                gate: 0.6,
                drift: None,
                ..Default::default()
            },
            Track {
                name: "hat".into(),
                inst: hat_inst,
                alt: Vec::new(),
                kind: TrackKind::Drum,
                octave: 3,
                vel: 0.42,
                pan: 0.22,
                voices: 4,
                gate: 0.5,
                drift: None,
                ..Default::default()
            },
        ],
        sections,
        forms: vec!["A".into()],
        fx: SongFx {
            reverb_s: 2.4,
            echo_steps: 3.0,
            echo_feedback: 0.35,
            echo_tone: 3600.0,
        },
        space: true,
        ..Default::default()
    }
}

fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

fn mode_toml(m: Mode) -> &'static str {
    match m {
        Mode::Major => "major",
        Mode::Minor => "minor",
        Mode::Dorian => "dorian",
        Mode::Phrygian => "phrygian",
        Mode::Lydian => "lydian",
        Mode::Mixolydian => "mixolydian",
        Mode::Harmonic => "harmonic",
        Mode::Locrian => "locrian",
    }
}

fn kind_toml(k: TrackKind) -> &'static str {
    match k {
        TrackKind::Melody => "melody",
        TrackKind::Chord => "chord",
        TrackKind::Bass => "bass",
        TrackKind::Arp => "arp",
        TrackKind::Drum => "drum",
        TrackKind::Drift => "drift",
    }
}

fn key_ident(s: &str) -> String {
    if !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        s.to_string()
    } else {
        quote(s)
    }
}

/// Serializes a `Song` into clean, readable TOML matching the sketchbook format.
pub fn song_to_toml(song: &Song) -> String {
    let mut out = String::new();
    out.push_str(&format!("name = {}\n", quote(&song.name)));
    out.push_str(&format!("mood = {}\n", quote(&song.mood)));
    if !song.scenes.is_empty() {
        let sc: Vec<String> = song.scenes.iter().map(|s| quote(s)).collect();
        out.push_str(&format!("scenes = [{}]\n", sc.join(", ")));
    }
    out.push_str(&format!(
        "gap_s = [{:.1}, {:.1}]\n",
        song.gap_s[0], song.gap_s[1]
    ));
    out.push_str(&format!("key = {}\n", quote(&song.key)));
    out.push_str(&format!("mode = {}\n", quote(mode_toml(song.mode))));
    out.push_str(&format!("step_ticks = {}\n", song.step_ticks));
    out.push_str(&format!("bar = {}\n", song.bar));
    out.push_str(&format!("gain = {:.3}\n", song.gain));
    out.push_str(&format!("looped = {}\n", song.looped));
    if song.humanize_ms > 0.0 {
        out.push_str(&format!("humanize_ms = {:.2}\n", song.humanize_ms));
    }
    if let Some(b) = song.bpm {
        out.push_str(&format!("bpm = {b}\n"))
    }
    if let Some(b) = song.beat {
        out.push_str(&format!("beat = {b}\n"))
    }
    if let Some(cap) = song.polyphony {
        out.push_str(&format!("polyphony = {cap}\n"));
    }
    let forms: Vec<String> = song.forms.iter().map(|f| quote(f)).collect();
    out.push_str(&format!("forms = [{}]\n", forms.join(", ")));

    if let Some(h) = &song.hall {
        let st = h.stage;
        out.push_str("\n[hall]\n");
        if let Some(ir) = &h.ir {
            out.push_str(&format!("ir = {}\n", quote(ir)))
        }
        for (k, v) in [
            ("size", st.size),
            ("early", st.early),
            ("wet", st.wet),
            ("predelay_ms", st.predelay_ms),
            ("width", st.width),
            ("damp_hz", st.damp_hz),
            ("reverb_s", st.reverb_s),
        ] {
            out.push_str(&format!("{k} = {v}\n"))
        }
    }
    if let Some(p) = song.perform {
        out.push_str(&format!(
            "\n[perform]\nlookahead = {}\nhuman = {}\nphrase = {}\nvibrato = {}\n",
            p.lookahead, p.human, p.phrase, p.vibrato
        ))
    }
    if song.space {
        out.push_str("\n[fx]\n");
        out.push_str(&format!("reverb_s = {:.2}\n", song.fx.reverb_s));
        out.push_str(&format!("echo_steps = {:.2}\n", song.fx.echo_steps));
        out.push_str(&format!("echo_feedback = {:.2}\n", song.fx.echo_feedback));
        out.push_str(&format!("echo_tone = {:.1}\n", song.fx.echo_tone));
    }

    if let Some(st) = song.stage {
        let def = crate::model::Stage::default();
        out.push_str("\n[stage]\n");
        if (st.reverb_s - def.reverb_s).abs() > 1e-4 {
            out.push_str(&format!("reverb_s = {:.2}\n", st.reverb_s));
        }
        if (st.size - def.size).abs() > 1e-4 {
            out.push_str(&format!("size = {:.2}\n", st.size));
        }
        if (st.predelay_ms - def.predelay_ms).abs() > 1e-4 {
            out.push_str(&format!("predelay_ms = {:.1}\n", st.predelay_ms));
        }
        if (st.early - def.early).abs() > 1e-4 {
            out.push_str(&format!("early = {:.2}\n", st.early));
        }
        if (st.wet - def.wet).abs() > 1e-4 {
            out.push_str(&format!("wet = {:.2}\n", st.wet));
        }
        if (st.damp_hz - def.damp_hz).abs() > 1e-4 {
            out.push_str(&format!("damp_hz = {:.1}\n", st.damp_hz));
        }
        if (st.width - def.width).abs() > 1e-4 {
            out.push_str(&format!("width = {:.2}\n", st.width));
        }
    }

    for tr in &song.tracks {
        out.push_str("\n[[tracks]]\n");
        out.push_str(&format!("name = {}\n", quote(&tr.name)));
        out.push_str(&format!("inst = {}\n", quote(&tr.inst)));
        for (k, v) in [("bus", &tr.bus), ("art", &tr.art)] {
            if let Some(v) = v {
                out.push_str(&format!("{k} = {}\n", quote(v)))
            }
        }
        if !tr.alt.is_empty() {
            let alts: Vec<String> = tr.alt.iter().map(|a| quote(a)).collect();
            out.push_str(&format!("alt = [{}]\n", alts.join(", ")));
        }
        out.push_str(&format!("kind = {}\n", quote(kind_toml(tr.kind))));
        out.push_str(&format!("octave = {}\n", tr.octave));
        out.push_str(&format!("vel = {:.3}\n", tr.vel));
        if tr.pan.abs() > 1e-4 {
            out.push_str(&format!("pan = {:.3}\n", tr.pan));
        }
        if tr.depth > 1e-4 {
            out.push_str(&format!("depth = {:.3}\n", tr.depth));
        }
        if let Some(seat) = &tr.seat {
            out.push_str(&format!("seat = {}\n", quote(seat)));
        }
        if tr.mono {
            out.push_str("mono = true\n");
        }
        if tr.voices != 4 {
            out.push_str(&format!("voices = {}\n", tr.voices));
        }
        out.push_str(&format!("gate = {:.3}\n", tr.gate));
        if let Some(d) = &tr.drift {
            out.push_str(&format!(
                "drift = {{ pool = {}, gap = [{}, {}], len = [{}, {}] }}\n",
                quote(&d.pool),
                d.gap[0],
                d.gap[1],
                d.len[0],
                d.len[1]
            ));
        }
    }

    for (sec_name, sec) in &song.sections {
        let sk = key_ident(sec_name);
        out.push_str(&format!("\n[sections.{sk}]\n"));
        out.push_str(&format!("bars = {}\n", sec.bars));
        if let Some(k) = &sec.key {
            out.push_str(&format!("key = {}\n", quote(k)));
        }
        if let Some(m) = sec.mode {
            out.push_str(&format!("mode = {}\n", quote(mode_toml(m))));
        }
        if let Some(b) = sec.bar {
            out.push_str(&format!("bar = {b}\n"));
        }
        if let Some(b) = sec.bpm {
            out.push_str(&format!("bpm = {b}\n"))
        }
        if let Some(b) = sec.beat {
            out.push_str(&format!("beat = {b}\n"))
        }
        if let Some(st) = sec.step_ticks {
            out.push_str(&format!("step_ticks = {st}\n"));
        }
        if let Some(t) = &sec.tempo {
            out.push_str(&format!("tempo = {}\n", quote(t)));
        }
        out.push_str(&format!("chords = {}\n", quote(&sec.chords)));
        out.push_str(&format!("[sections.{sk}.play]\n"));
        for (tr_name, pat) in &sec.play {
            let tk = key_ident(tr_name);
            match pat {
                Pattern::One(s) => out.push_str(&format!("{tk} = {}\n", quote(s))),
                Pattern::Alts(v) => {
                    let items: Vec<String> = v.iter().map(|s| quote(s)).collect();
                    out.push_str(&format!("{tk} = [{}]\n", items.join(", ")));
                }
            }
        }
    }
    out
}

/// Classic 90s Tracker QWERTY piano layout: maps egui keys to semitone offsets above `base_octave`.
/// Lower row (`Z`..`M`, `,`, `.`) = 0..16, Upper row (`Q`..`P`, `2..0`) = 12..28.
pub const QWERTY_PIANO: &[(eframe::egui::Key, i32)] = &[
    // Lower octave
    (eframe::egui::Key::Z, 0),  // C
    (eframe::egui::Key::S, 1),  // C#
    (eframe::egui::Key::X, 2),  // D
    (eframe::egui::Key::D, 3),  // D#
    (eframe::egui::Key::C, 4),  // E
    (eframe::egui::Key::V, 5),  // F
    (eframe::egui::Key::G, 6),  // F#
    (eframe::egui::Key::B, 7),  // G
    (eframe::egui::Key::H, 8),  // G#
    (eframe::egui::Key::N, 9),  // A
    (eframe::egui::Key::J, 10), // A#
    (eframe::egui::Key::M, 11), // B
    (eframe::egui::Key::Comma, 12),
    // Upper octave
    (eframe::egui::Key::Q, 12), // C+1
    (eframe::egui::Key::Num2, 13),
    (eframe::egui::Key::W, 14),
    (eframe::egui::Key::Num3, 15),
    (eframe::egui::Key::E, 16),
    (eframe::egui::Key::R, 17),
    (eframe::egui::Key::Num5, 18),
    (eframe::egui::Key::T, 19),
    (eframe::egui::Key::Num6, 20),
    (eframe::egui::Key::Y, 21),
    (eframe::egui::Key::Num7, 22),
    (eframe::egui::Key::U, 23),
    (eframe::egui::Key::I, 24),
    (eframe::egui::Key::Num9, 25),
    (eframe::egui::Key::O, 26),
    (eframe::egui::Key::Num0, 27),
    (eframe::egui::Key::P, 28),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine;
    use crate::model::{Library, check};

    #[test]
    fn every_builtin_song_round_trips_through_toml() {
        let lib = engine::library();
        for s in &lib.songs {
            let text = song_to_toml(s);
            let parsed = engine::read_song(&text)
                .unwrap_or_else(|e| panic!("round-trip parse failed for {}: {e}\n{text}", s.name));
            assert_eq!(parsed.name, s.name);
            assert_eq!(parsed.looped, s.looped, "looped mismatch for {}", s.name);
            assert_eq!(parsed.space, s.space, "space mismatch for {}", s.name);
            let check_lib = Library {
                instruments: lib.instruments.clone(),
                songs: vec![parsed],
            };
            let errs = check(&check_lib);
            assert!(errs.is_empty(), "check failed for {}: {errs:?}", s.name);
        }
    }

    #[test]
    fn new_song_template_and_edits_validate() {
        let lib = engine::library();
        let names: Vec<String> = lib.instruments.iter().map(|i| i.name.clone()).collect();
        let mut song = new_song_template("custom-demo", &names);
        set_cell(&mut song, "A", "lead", 0, 0, "5:v46").unwrap();
        set_cell_fx(&mut song, "A", "lead", 0, 2, "a47").unwrap();
        resize_section_bars(&mut song, "A", 8).unwrap();
        let dup = duplicate_section(&mut song, "A").unwrap();
        assert_eq!(dup, "A2");
        let check_lib = Library {
            instruments: lib.instruments.clone(),
            songs: vec![song.clone()],
        };
        let errs = check(&check_lib);
        assert!(errs.is_empty(), "{errs:?}");
        let toml_text = song_to_toml(&song);
        let parsed = engine::read_song(&toml_text).unwrap();
        assert_eq!(parsed.sections["A"].bars, 8);
    }

    #[test]
    fn the_showcase_keeps_its_new_fields_through_toml() {
        let lib = engine::library();
        let mut s = lib
            .songs
            .iter()
            .find(|s| s.name == "orch2-04-throne-of-the-drowned-king")
            .expect("showcase present")
            .clone();
        s.stage = Some(crate::model::Stage {
            size: 1.4,
            ..Default::default()
        });
        s.tracks[0].mono = true;
        s.tracks[0].depth = 0.35;
        let first = s.sections.values_mut().next().unwrap();
        first.step_ticks = Some(7);
        let text = song_to_toml(&s);
        let parsed = engine::read_song(&text).expect("round-trip parse");
        assert_eq!(parsed.stage, s.stage);
        assert_eq!(parsed.hall, s.hall);
        assert_eq!(parsed.polyphony, s.polyphony);
        assert_eq!(parsed.tracks.len(), s.tracks.len());
        for (a, b) in parsed.tracks.iter().zip(&s.tracks) {
            assert_eq!(a.depth, b.depth, "depth for {}", b.name);
            assert_eq!(a.seat, b.seat, "seat for {}", b.name);
            assert_eq!(a.mono, b.mono, "mono for {}", b.name);
        }
        for (name, orig) in &s.sections {
            let p = &parsed.sections[name];
            assert_eq!(p.key, orig.key, "key for {name}");
            assert_eq!(p.mode, orig.mode, "mode for {name}");
            assert_eq!(p.bar, orig.bar, "bar for {name}");
            assert_eq!(p.step_ticks, orig.step_ticks, "step_ticks for {name}");
            assert_eq!(p.tempo, orig.tempo, "tempo for {name}");
        }
    }
}
