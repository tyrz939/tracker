//! The bottom key strip and hardware function keys share actions.
use super::*;
const ACTIONS: [(Key, &str); 11] = [
    (Key::F1, "Help"),
    (Key::F2, "Listen"),
    (Key::F3, "Pattern"),
    (Key::F4, "Instruments"),
    (Key::F5, "Mixer"),
    (Key::F6, "New"),
    (Key::F7, "Export WAV"),
    (Key::F8, "Loop part"),
    (Key::F9, "Mute"),
    (Key::F10, "Solo"),
    (Key::F11, "Stage"),
];

impl App {
    pub(super) fn key_bar(&mut self, ui: &mut Ui, v: &View) {
        let w = ui.available_width();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            for (i, (key, label)) in ACTIONS.iter().enumerate() {
                if w < 1100. && matches!(key, Key::F9 | Key::F10 | Key::F11) {
                    continue;
                }
                let key_text = format!("F{}", i + 1);
                let label = if w < 930. && *key == Key::F4 {
                    "Sounds"
                } else {
                    label
                };
                let size = if w < 930. { 13. } else { 14. };
                let key_w = theme::text_size(ui, &key_text, size).x + 6.;
                let width = key_w + theme::text_size(ui, label, size).x + 10.;
                let (r, res) = ui.allocate_exact_size(vec2(width, 28.), Sense::click());
                let p = ui.painter();
                let mut key_rect = r;
                key_rect.set_right(r.left() + key_w);
                p.rect_filled(r, 0, if res.hovered() { INK } else { CYAN });
                p.rect_filled(key_rect, 0, WELL);
                p.text(
                    key_rect.center(),
                    Align2::CENTER_CENTER,
                    key_text,
                    FontId::monospace(size),
                    INK,
                );
                p.text(
                    key_rect.right_center() + vec2(5., 0.),
                    Align2::LEFT_CENTER,
                    label,
                    FontId::monospace(size),
                    WELL,
                );
                theme::focus(ui, &res);
                if res
                    .on_hover_text(match key {
                        Key::F6 => "Create a new song without discarding edits",
                        Key::F7 => "Render this song to a WAV file in exports",
                        Key::F8 => "Repeat this section or return to normal playback",
                        Key::F9 | Key::F10 => "Toggle the selected track (Ctrl+Up/Down)",
                        _ => label,
                    })
                    .clicked()
                {
                    self.run_key(*key, ui.ctx(), v);
                }
            }
        });
    }
    fn run_key(&mut self, key: Key, ctx: &egui::Context, v: &View) {
        ctx.memory_mut(|m| m.stop_text_input());
        if matches!(key, Key::F2 | Key::F3 | Key::F4 | Key::F5 | Key::F6) && self.stage_mode {
            self.toggle_stage(ctx);
        }
        match key {
            Key::F1 => self.dialog = Some(Dialog::Help),
            Key::F2 | Key::F3 | Key::F4 | Key::F5 => {
                self.tab = match key {
                    Key::F2 => WorkspaceTab::Listen,
                    Key::F3 => WorkspaceTab::Pattern,
                    Key::F4 => WorkspaceTab::SynthLab,
                    _ => WorkspaceTab::Mixer,
                };
                if self.tab != WorkspaceTab::Pattern {
                    self.edit_mode = false;
                }
                if key == Key::F2 {
                    self.search.clear();
                    self.bank_filter = None;
                    self.collapsed_banks.clear();
                    self.interaction.highlight = None;
                    self.reveal = true;
                }
            }
            Key::F6 => self.create_new_song(),
            Key::F7 => self.start_wav_export(v.seed),
            Key::F8 => {
                let looping = v.loop_mode == LoopMode::LoopSection;
                let pos = self.order_pos_for_section(v, self.shown_section(v));
                self.with_engine(|e| {
                    if !looping
                        && v.playing
                        && self.tab == WorkspaceTab::Pattern
                        && self.browse.is_some()
                    {
                        e.seek(pos, 0);
                    }
                    if !looping && !v.playing {
                        e.play_from(self.selected, pos, 0);
                    }
                    e.set_loop_mode(if looping {
                        LoopMode::SongDefault
                    } else {
                        LoopMode::LoopSection
                    });
                });
            }
            Key::F9 | Key::F10 => {
                let i = self.cursor_track;
                if !v.playing {
                    self.play_selected();
                }
                self.with_engine(|e| {
                    if key == Key::F9 {
                        e.toggle_mute(i)
                    } else {
                        e.toggle_solo(i)
                    }
                });
            }
            Key::F11 => self.toggle_stage(ctx),
            _ => {}
        }
    }
    pub(super) fn global_keys(&mut self, ctx: &egui::Context, v: &View) -> bool {
        if egui::Popup::is_any_open(ctx) {
            return true;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::F12)) {
            self.interaction.navigation = !self.interaction.navigation;
            ctx.memory_mut(|m| m.stop_text_input());
            self.set_status(
                if self.interaction.navigation {
                    "Tab moves focus. Use Enter or Space to activate. F12 to exit."
                } else {
                    "Tracker shortcuts active"
                },
                CYAN,
            );
            return true;
        }
        if let Some((key, _)) = ACTIONS
            .iter()
            .find(|(k, _)| ctx.input(|i| i.key_pressed(*k)))
        {
            self.run_key(*key, ctx, v);
            return true;
        }
        let search = egui::Id::new("library-search");
        if self.tab == WorkspaceTab::Pattern && !self.stage_mode {
            for (key, id) in [
                (Key::Num1, "note-field"),
                (Key::Num2, "chord-field"),
                (Key::Num3, "order-field"),
            ] {
                if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, key)) {
                    ctx.memory_mut(|m| m.request_focus(egui::Id::new(id)));
                    return true;
                }
            }
        }
        let typing = ctx.egui_wants_keyboard_input();
        if ctx.input(|i| {
            i.modifiers.command && i.key_pressed(Key::F) || (!typing && i.key_pressed(Key::Slash))
        }) {
            if self.stage_mode {
                self.toggle_stage(ctx);
            }
            self.tab = WorkspaceTab::Listen;
            self.edit_mode = false;
            ctx.input_mut(|i| {
                i.events
                    .retain(|e| !matches!(e,egui::Event::Text(s) if s=="/"))
            });
            ctx.memory_mut(|m| m.request_focus(search));
            return true;
        }
        if self.interaction.navigation {
            return true;
        }
        let searching = ctx.memory(|m| m.has_focus(search));
        if ctx.egui_wants_keyboard_input() && !searching {
            return true;
        }
        if self.tab != WorkspaceTab::Listen || self.stage_mode {
            return false;
        }
        let delta = ctx.input(|i| {
            i.key_pressed(Key::ArrowDown) as isize - i.key_pressed(Key::ArrowUp) as isize
        });
        if delta != 0 && ctx.input(|i| i.modifiers.ctrl) {
            let n = self.songs[self.selected].tracks.len().max(1);
            self.cursor_track =
                (self.cursor_track as isize + delta).rem_euclid(n as isize) as usize;
            self.interaction.track_reveal = true;
            return true;
        }
        let enter = ctx.input(|i| i.key_pressed(Key::Enter));
        if delta != 0 || enter && (searching || self.interaction.highlight.is_some()) {
            let rows = self.matches();
            if !rows.is_empty() {
                let from = self
                    .interaction
                    .highlight
                    .or((!searching).then_some(self.selected));
                let index = from
                    .and_then(|s| rows.iter().position(|i| *i == s))
                    .map_or(0, |i| {
                        (i as isize + delta).rem_euclid(rows.len() as isize) as usize
                    });
                let song = rows[index];
                self.interaction.highlight = Some(song);
                self.reveal = true;
                if enter {
                    ctx.memory_mut(|m| m.surrender_focus(search));
                    self.select_song(song);
                    self.play_selected();
                }
            }
            return true;
        }
        if searching {
            return true;
        }
        let volume = ctx.input(|i| {
            (i.key_pressed(Key::Plus) || i.key_pressed(Key::Equals)) as i32
                - i.key_pressed(Key::Minus) as i32
        });
        if volume != 0 {
            self.with_engine(|e| e.set_master(v.master + volume as f32 * 0.05));
            return true;
        }
        let jump = ctx.input(|i| {
            i.key_pressed(Key::ArrowRight) as isize - i.key_pressed(Key::ArrowLeft) as isize
        });
        if jump != 0 {
            let len = self.songs[self.selected].forms[self.active_form(v)]
                .len()
                .max(1);
            let pos = v.snap.as_ref().map_or(0, |s| s.form_pos);
            let to = (pos as isize + jump).rem_euclid(len as isize) as usize;
            self.with_engine(|e| {
                if v.playing {
                    e.seek(to, 0)
                } else {
                    e.play_from(self.selected, to, 0)
                }
            });
            return true;
        }
        false
    }
}
