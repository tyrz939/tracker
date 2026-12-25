//! Playback choices and keyboard routing shared by the workspaces.
use super::*;

#[derive(Default)]
pub(super) struct Interaction {
    // Keep the actual song selected until the user settles on a destination.
    pub pending: Option<(usize, Instant)>,
    pub audition_until: Option<Instant>,
    pub preview: bool,
    pub stage_activity: Option<Instant>,
    pub restore_fullscreen: bool,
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
        self.follow = true;
        self.browse = None;
        self.with_engine(|e| e.play(self.selected));
    }
    pub(super) fn play_pause(&mut self, v: &View) {
        self.interaction.pending = None;
        if v.playing {
            self.with_engine(|e| e.toggle_pause());
        } else {
            self.play_selected();
        }
    }
    pub(super) fn stop(&mut self) {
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
        self.navigate(
            (from as isize + delta).rem_euclid(self.songs.len() as isize) as usize,
            v,
        );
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
        if !ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            return false;
        }
        // egui drops the focused widget at the beginning of an Escape frame.
        let search = egui::Id::new("library-search");
        if egui::Popup::is_any_open(ctx) {
            egui::Popup::close_all(ctx);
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
        for i in self.dirty_songs.iter().copied().collect::<Vec<_>>() {
            if let Err(err) = self.save_song(i) {
                self.interaction.save_error = Some(err.clone());
                self.set_status(err, RED_LED);
                return;
            }
        }
        self.finish_close(ctx);
    }
    pub(super) fn finish_close(&mut self, ctx: &egui::Context) {
        self.dialog = None;
        self.closing = true;
        self.remember();
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}
