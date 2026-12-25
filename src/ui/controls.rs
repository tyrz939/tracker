//! Playback choices and keyboard routing shared by the workspaces.
use super::*;

#[derive(Default)]
pub(super) struct Interaction {
    pub switches: BTreeMap<usize, HashSet<(usize, bool)>>,
    pub restore_loop: Option<(usize, LoopMode)>,
    pub row_reveal: bool,
    // Keep the actual song selected until the user settles on a destination.
    pub pending: Option<(usize, Instant)>,
    pub audition_until: Option<Instant>,
    pub preview: bool,
    pub stage_activity: Option<Instant>,
    pub restore_fullscreen: bool,
    pub column_reveal: bool,
    pub hex: bool,
    pub focused: Option<egui::Id>,
    pub order_pos: Option<usize>,
    pub highlight: Option<usize>,
    pub track_reveal: bool,
    pub navigation: bool,
    pub export_folder: Option<PathBuf>,
    pub window_size: Option<[f32; 2]>,
    pub save_error: Option<String>,
}

pub(super) fn preview_mode(value: &str) -> Option<&str> {
    matches!(
        value,
        "listen" | "playing" | "stage" | "pattern" | "mixer" | "instruments" | "help" | "empty"
    )
    .then_some(value)
}

pub(super) fn pressed(input: &egui::InputState, key: Key) -> bool {
    input.events.iter().any(
        |event| matches!(event,egui::Event::Key{key:k,pressed:true,repeat:false,..} if *k==key),
    )
}
impl App {
    pub(super) fn active_form(&self, v: &View) -> usize {
        let song = &self.songs[self.selected];
        let last = song.forms.len().saturating_sub(1);
        v.snap
            .as_ref()
            .filter(|s| v.playing && s.song == self.selected)
            .map_or_else(
                || {
                    crate::dsp::Rng::new(v.seed ^ crate::model::hash_name(&song.name))
                        .range(0, last as u32) as usize
                },
                |s| s.form.min(last),
            )
    }
    pub(super) fn play_selected(&mut self) {
        self.interaction.pending = None;
        self.interaction.highlight = None;
        if !self.edit_mode {
            self.follow = true;
            self.browse = None;
        }
        self.start_at(0, 0);
    }
    pub(super) fn flush_navigation(&mut self) -> bool {
        if let Some((i, _)) = self.interaction.pending.take() {
            self.select_song(i);
            true
        } else {
            false
        }
    }
    pub(super) fn playing_selected(&self, v: &View) -> bool {
        v.playing && v.snap.as_ref().is_some_and(|s| s.song == self.selected)
    }
    pub(super) fn play_pause(&mut self, v: &View) {
        if !self.flush_navigation() && self.playing_selected(v) {
            self.with_engine(|e| e.toggle_pause());
        } else {
            self.play_selected();
        }
    }
    pub(super) fn stop(&mut self) {
        if self.tab == WorkspaceTab::Pattern
            && self.follow
            && let Some(s) = self.view().snap.filter(|s| s.song == self.selected)
        {
            self.browse = Some(s.section);
            self.interaction.order_pos = Some(s.form_pos);
            self.follow = false;
        }
        self.restore_loop();
        self.interaction.pending = None;
        self.with_engine(|e| {
            e.stop();
            e.audition_panic();
        });
        self.held_midi.clear();
    }
    pub(super) fn change_seed(&mut self, seed: u32, play: bool) {
        self.with_engine(|e| e.set_seed(seed));
        self.form_buf_key.0 = usize::MAX;
        self.browse = None;
        if play {
            self.play_selected();
        }
    }
    pub(super) fn navigate(&mut self, i: usize, v: &View) {
        self.reveal = true;
        self.interaction.highlight = None;
        if v.playing {
            self.interaction.pending = Some((i, Instant::now() + Duration::from_millis(320)));
        } else {
            self.interaction.pending = None;
            self.select_song(i);
        }
    }
    pub(super) fn step_song(&mut self, delta: isize, v: &View) {
        let from = self.interaction.pending.map_or(self.selected, |p| p.0);
        let rows = self.matches();
        if rows.is_empty() {
            return;
        }
        let i = rows
            .iter()
            .position(|&i| i == from)
            .map_or(if delta > 0 { 0 } else { rows.len() - 1 }, |i| {
                (i as isize + delta).rem_euclid(rows.len() as isize) as usize
            });
        self.navigate(rows[i], v);
    }
    pub(super) fn settle_navigation(&mut self, ctx: &egui::Context, now: Instant) {
        if let Some((i, deadline)) = self.interaction.pending {
            if now < deadline {
                ctx.request_repaint_after(deadline - now);
                return;
            }
            self.interaction.pending = None;
            if i != self.selected {
                let paused = self
                    .live
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .engine
                    .paused();
                self.select_song(i);
                self.play_selected();
                if paused {
                    self.with_engine(|e| e.set_paused(true));
                }
            }
        }
    }
    pub(super) fn audition(&mut self, inst: usize, midi: i32, velocity: f32, ms: f32) {
        self.interaction.audition_until =
            Some(Instant::now() + Duration::from_millis(ms as u64 + 250));
        self.with_engine(|e| e.audition_hit(inst, midi, velocity, ms));
    }
    pub(super) fn animate(&self, v: &View, now: Instant) -> bool {
        self.audio_error.is_none()
            && (v.playing && !v.paused
                || !self.held_midi.is_empty()
                || self.mouse_piano_midi.is_some()
                || self
                    .interaction
                    .audition_until
                    .is_some_and(|until| now < until)
                || v.vu_l.max(v.vu_r) > 0.00001
                || v.peak_l.max(v.peak_r) > 0.015
                || self
                    .demo
                    .bands
                    .iter()
                    .chain(&self.demo.band_peaks)
                    .any(|&b| b > 0.001))
    }
    pub(super) fn escape(&mut self, ctx: &egui::Context) -> bool {
        if !ctx.input(|i| pressed(i, Key::Escape))
            || !ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
        {
            return false;
        }
        // egui drops the focused widget at the beginning of an Escape frame.
        let search = egui::Id::new("library-search");
        if egui::Popup::is_any_open(ctx) {
            egui::Popup::close_all(ctx);
        } else if let Some(id) = self
            .interaction
            .focused
            .take()
            .filter(|&id| ctx.memory(|m| m.had_focus_last_frame(id) || m.has_focus(id)))
        {
            ctx.memory_mut(|m| m.surrender_focus(id));
        } else if self.dialog.is_some() {
            self.dialog = None;
        } else if self.interaction.navigation {
            self.interaction.navigation = false;
            ctx.memory_mut(|m| m.stop_text_input());
            self.set_status("Tracker shortcuts active", CYAN);
        } else if ctx.memory(|m| m.has_focus(search) || m.had_focus_last_frame(search)) {
            ctx.memory_mut(|m| m.surrender_focus(search));
        } else if self.stage_mode {
            self.toggle_stage(ctx);
        } else {
            self.stop();
        }
        true
    }
    pub(super) fn save_and_close(&mut self, ctx: &egui::Context) {
        let mut pending: Vec<_> = self.dirty_songs.iter().copied().collect();
        pending.sort_unstable();
        let mut failures = Vec::new();
        for i in pending {
            if let Err(err) = self.save_song(i) {
                failures.push(format!("{} — {err}", player::title(&self.songs[i].name)));
            }
        }
        if failures.is_empty() {
            self.finish_close(ctx);
        } else {
            let message = failures.join("\n");
            self.interaction.save_error = Some(message.clone());
            self.set_status(message, RED_LED);
        }
    }
    pub(super) fn finish_close(&mut self, ctx: &egui::Context) {
        self.dialog = None;
        self.closing = true;
        self.remember();
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

impl App {
    pub(super) fn switch_on(&self, snap: Option<&Snap>, track: usize, solo: bool) -> bool {
        if let Some(s) = snap.filter(|s| s.song == self.selected) {
            return (if solo { &s.solo } else { &s.muted }).get(track) == Some(&true);
        }
        self.interaction
            .switches
            .get(&self.selected)
            .is_some_and(|set| set.contains(&(track, solo)))
    }
    pub(super) fn any_solo(&self, snap: Option<&Snap>) -> bool {
        if let Some(s) = snap.filter(|s| s.song == self.selected) {
            return s.solo.contains(&true);
        }
        self.interaction
            .switches
            .get(&self.selected)
            .is_some_and(|set| set.iter().any(|(_, solo)| *solo))
    }
    pub(super) fn toggle_track(&mut self, v: &View, t: usize, solo: bool) {
        if t >= self.songs[self.selected].tracks.len() {
            return;
        }
        if self.playing_selected(v) {
            self.with_engine(|e| {
                if solo {
                    e.toggle_solo(t)
                } else {
                    e.toggle_mute(t)
                }
            });
        } else {
            let set = self.interaction.switches.entry(self.selected).or_default();
            if !set.insert((t, solo)) {
                set.remove(&(t, solo));
            }
        }
    }
    pub(super) fn restore_loop(&mut self) {
        if let Some((_, mode)) = self.interaction.restore_loop.take() {
            self.with_engine(|e| e.set_loop_mode(mode));
        }
    }
    pub(super) fn start_at(&mut self, pos: usize, row: u32) {
        if self
            .interaction
            .restore_loop
            .is_some_and(|(i, _)| i != self.selected)
        {
            self.restore_loop();
        }
        let pending = self.interaction.switches.remove(&self.selected);
        self.with_engine(|e| {
            e.play_from(self.selected, pos, row);
            if let Some(set) = &pending {
                e.clear_mute_solo();
                for &(t, solo) in set {
                    if solo {
                        e.toggle_solo(t)
                    } else {
                        e.toggle_mute(t)
                    }
                }
            }
        });
    }
    pub(super) fn repeat_part(&mut self) {
        let old = self
            .interaction
            .restore_loop
            .map(|(_, m)| m)
            .unwrap_or_else(|| self.view().loop_mode);
        self.interaction.restore_loop = Some((self.selected, old));
        self.with_engine(|e| e.set_loop_mode(LoopMode::LoopSection));
    }

    pub(super) fn loop_shown(&mut self, v: &View) {
        let pos = self.order_pos_for_section(v, self.shown_section(v));
        let current = self.playing_selected(v);
        let same = current && v.snap.as_ref().is_some_and(|s| s.form_pos == pos);
        self.interaction.pending = None;
        if same && v.loop_mode == LoopMode::LoopSection {
            if self.interaction.restore_loop.is_some() {
                self.restore_loop();
            } else {
                self.with_engine(|e| e.set_loop_mode(LoopMode::SongDefault));
            }
            return;
        }
        if !current {
            self.start_at(pos, 0);
        } else if !same {
            self.with_engine(|e| e.seek(pos, 0));
        }
        self.with_engine(|e| e.set_paused(false));
        self.repeat_part();
    }
    pub(super) fn save_focused(&mut self, ctx: &egui::Context, v: &View) {
        let focused = ctx.memory(|m| m.focused());
        if focused.is_some_and(|id| {
            ctx.data(|d| d.get_temp::<bool>(id.with("invalid-number")) == Some(true))
        }) {
            self.set_status("Not saved. Enter a valid number.", RED_LED);
            return;
        }
        let i = self.selected;
        let sec = self.shown_section(v);
        let song = &self.songs[i];
        let form = self.active_form(v);
        let before = self.lib.songs[i].clone();
        let edit = if self.tab == WorkspaceTab::Pattern {
            if focused == Some(egui::Id::new("order-field")) {
                Some(editor::set_form(
                    &mut self.lib.songs[i],
                    form,
                    &self.form_buf,
                ))
            } else if focused == Some(egui::Id::new("chord-field")) {
                if self.chords_buf_key != (i, sec) {
                    self.set_status("Not saved. The section changed.", RED_LED);
                    return;
                }
                Some(editor::set_section_chords(
                    &mut self.lib.songs[i],
                    &song.sections[sec].name,
                    &self.chords_buf,
                ))
            } else if focused == Some(egui::Id::new("note-field")) {
                let (_, s, t, r, alt) = self.cell_buf_key;
                if self.cell_buf_key.0 != i
                    || s != sec
                    || t != self.cursor_track
                    || r != self.cursor_row
                    || alt
                        != v.snap
                            .as_ref()
                            .filter(|s| s.song == i && v.playing)
                            .and_then(|s| s.choice.get(sec)?.get(t))
                            .copied()
                            .unwrap_or(0)
                {
                    self.set_status(
                        "The selected cell changed. Check it before saving.",
                        RED_LED,
                    );
                    return;
                }
                Some(editor::set_cell(
                    &mut self.lib.songs[i],
                    &song.sections[s].name,
                    &song.tracks[t].name,
                    alt,
                    r,
                    &self.cell_buf,
                ))
            } else {
                None
            }
        } else {
            None
        };
        if let Some(result) = edit {
            if let Err(err) = result {
                self.set_status(format!("Not saved. {err}"), RED_LED);
                return;
            }
            self.history.push(before);
            self.commit_song_edit(i);
        }
        self.save_current_song();
    }
}
