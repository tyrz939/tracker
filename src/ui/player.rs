use super::*;
use theme::{Icon, PAD, VOID, icon, tracker_button as button, tracker_button_sm as small};

const BANKS: [(SongBank, &str); 8] = [
    (SongBank::Sketch, "Sketchbook"),
    (SongBank::Orch2, "Sampled orchestra"),
    (SongBank::Boot2, "Bootstrap remastered"),
    (SongBank::Bootstrap, "Bootstrap"),
    (SongBank::Orch, "Synth orchestra"),
    (SongBank::Demo, "Demos"),
    (SongBank::Jane, "Jane"),
    (SongBank::Custom, "My songs"),
];

pub(super) fn title(id: &str) -> String {
    let mut words: Vec<_> = id.split(['-', '_']).filter(|s| !s.is_empty()).collect();
    if words.len() > 2 && words[1].parse::<usize>().is_ok() {
        words.drain(..2);
    }

    words
        .iter()
        .enumerate()
        .map(|(i, s)| {
            if i > 0
                && i + 1 < words.len()
                && matches!(
                    *s,
                    "a" | "an"
                        | "the"
                        | "or"
                        | "and"
                        | "of"
                        | "to"
                        | "in"
                        | "on"
                        | "at"
                        | "by"
                        | "for"
                        | "from"
                        | "with"
                )
            {
                return s.to_string();
            }
            let mut c = s.chars();
            format!("{}{}", c.next().unwrap().to_uppercase(), c.as_str())
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn matches_query(s: &SongData, q: &str) -> bool {
    q.is_empty()
        || s.name.to_lowercase().contains(q)
        || title(&s.name).to_lowercase().contains(q)
        || s.mood.to_lowercase().contains(q)
}
impl App {
    pub(super) fn unsaved(&self) -> bool {
        self.inst_dirty || !self.dirty_songs.is_empty()
    }
    pub(super) fn request_reload(&mut self) {
        if self.unsaved() {
            self.dialog = Some(Dialog::Reload)
        } else {
            self.reload_from_disk()
        }
    }
    pub(super) fn toggle_stage(&mut self, ctx: &egui::Context) {
        if !self.stage_mode {
            self.interaction.restore_fullscreen =
                ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        }
        self.stage_mode = !self.stage_mode;
        self.interaction.stage_activity = None;
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(
            self.stage_mode || self.interaction.restore_fullscreen,
        ));
    }
    pub(super) fn tracker_ui(&mut self, ui: &mut Ui, v: &mut View) {
        if self.stage_mode {
            self.stage_ui(ui, v);
            self.overlay(ui);
            return;
        }
        let frame = || {
            Frame::NONE
                .fill(PANEL)
                .inner_margin(Margin::symmetric(PAD, 8))
        };
        let width = ui.available_width();
        egui::Panel::top("nav")
            .frame(frame())
            .resizable(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (mark, _) = ui.allocate_exact_size(vec2(75., 36.), Sense::hover());
                    for (i, h) in [9., 19., 28., 15., 7.].into_iter().enumerate() {
                        ui.painter().rect_filled(
                            Rect::from_center_size(
                                mark.left_center() + vec2(3. + 5. * i as f32, 0.),
                                vec2(3., h),
                            ),
                            2,
                            if i == 2 { AMBER } else { CYAN },
                        );
                    }
                    ui.painter().text(
                        mark.left_center() + vec2(31., 0.),
                        Align2::LEFT_CENTER,
                        "RT",
                        FontId::proportional(theme::FONT_LG),
                        INK,
                    );

                    ui.spacing_mut().item_spacing.x = 18.;
                    for (tab, name) in [
                        (WorkspaceTab::Listen, "Listen"),
                        (WorkspaceTab::Pattern, "Pattern"),
                        (WorkspaceTab::SynthLab, "Instruments"),
                        (WorkspaceTab::Mixer, "Mixer"),
                    ] {
                        if theme::tab(ui, name, self.tab == tab).clicked() {
                            self.tab = tab;
                            if tab != WorkspaceTab::Pattern {
                                self.edit_mode = false;
                            }
                        }
                    }

                    ui.spacing_mut().item_spacing.x = 8.;
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if button(ui, "Stage", false, CYAN)
                            .on_hover_text("Full screen (F11)")
                            .clicked()
                        {
                            self.toggle_stage(ui.ctx());
                        }
                        if button(ui, "Help", false, CYAN)
                            .on_hover_text("Keyboard shortcuts (F1)")
                            .clicked()
                        {
                            self.dialog = Some(Dialog::Help);
                        }

                        ui.menu_button(if self.unsaved() { "Song *" } else { "Song" }, |ui| {
                            if ui.button("New song").clicked() {
                                self.create_new_song();
                                *v = self.view();
                                ui.close();
                            }
                            if ui.button("Save song     Ctrl+S").clicked() {
                                self.save_current_song();
                                ui.close();
                            }
                            if ui.button("Reload library     Ctrl+R").clicked() {
                                self.request_reload();
                                *v = self.view();
                                ui.close();
                            }
                            if ui
                                .add_enabled(!self.exporting, egui::Button::new("Export WAV"))
                                .clicked()
                            {
                                self.start_wav_export(v.seed);
                                ui.close();
                            }
                        });

                        if self.interaction.preview {
                            ui.colored_label(AMBER, "Preview, no sound");
                        }
                    });
                });
            });
        egui::Panel::bottom("transport")
            .frame(frame())
            .resizable(false)
            .show(ui, |ui| {
                if self.show_piano {
                    self.piano_strip(ui, v);
                }
                self.transport(ui, v);
            });

        let listening = self.tab == WorkspaceTab::Listen;
        if matches!(self.tab, WorkspaceTab::Listen | WorkspaceTab::Pattern) {
            egui::Panel::left(if listening { "library" } else { "order" })
                .frame(frame())
                .resizable(false)
                .exact_size(if listening {
                    (width * 0.26).clamp(246., 394.)
                } else {
                    232.
                })
                .show(ui, |ui| {
                    if listening {
                        self.library(ui, v)
                    } else {
                        self.order_panel(ui, v);
                    }
                });
        }
        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(VOID).inner_margin(Margin::same(
                if listening && width > 1120. { 24 } else { 12 },
            )))
            .show(ui, |ui| {
                if listening {
                    self.listen(ui, v);
                } else {
                    ui.horizontal(|ui| {
                        let name = title(&self.songs[self.selected].name);
                        let width = ui
                            .painter()
                            .layout_no_wrap(name.clone(), FontId::proportional(19.), INK)
                            .size()
                            .x;
                        let room = ui.available_width()
                            - if self.tab == WorkspaceTab::SynthLab {
                                352.
                            } else {
                                285.
                            };
                        ui.add_sized(
                            vec2(width.min(room.max(80.)), 30.),
                            egui::Label::new(RichText::new(name).size(19.)).truncate(),
                        )
                        .on_hover_text(&self.songs[self.selected].name);
                        if button(ui, "Save", self.dirty_songs.contains(&self.selected), AMBER)
                            .on_hover_text(
                                "Save song (Ctrl+S). Instrument tweaks are session only.",
                            )
                            .clicked()
                        {
                            self.save_current_song();
                        }
                        if self.tab == WorkspaceTab::Pattern
                            && button(ui, "Follow", self.follow, CYAN)
                                .on_hover_text("Follow the playing section (F)")
                                .clicked()
                        {
                            self.follow = !self.follow;
                            if self.follow {
                                self.browse = None;
                            }
                        }
                        if self.tab == WorkspaceTab::SynthLab {
                            ui.label(
                                RichText::new("Instrument edits last for this session")
                                    .color(AMBER),
                            )
                            .on_hover_text("Instrument changes reset on reload or close.");
                        } else if let Some(s) = v.snap.as_ref().filter(|s| s.song == self.selected)
                        {
                            ui.label(
                                RichText::new(format!("Row {:03X}    {} voices", s.step, s.voices))
                                    .color(STEEL),
                            );
                        }
                    });
                    ui.add_space(6.);
                    match self.tab {
                        WorkspaceTab::Pattern => self.pattern_view(ui, v),
                        WorkspaceTab::SynthLab => self.synth_lab_view(ui, v),
                        WorkspaceTab::Mixer => {
                            ScrollArea::vertical()
                                .auto_shrink([false, false])
                                .show(ui, |ui| self.mixer_view(ui, v));
                        }
                        _ => {}
                    }
                }
            });
        self.overlay(ui);
    }

    pub(super) fn overlay(&mut self, ui: &mut Ui) {
        let Some(dialog) = self.dialog else { return };

        let frame = Frame::popup(ui.style()).inner_margin(Margin::same(18));
        let modal = egui::Modal::new(egui::Id::new(("dialog", dialog as u8))).frame(frame);
        let modal = modal.show(ui.ctx(), |ui| {
            ui.set_width(468.);
            ui.spacing_mut().item_spacing.y = 6.;
            if dialog == Dialog::Help {
                ui.heading("Keyboard shortcuts");
                ui.separator();
                let gap = if ui.ctx().content_rect().height() < 600. {
                    3.
                } else {
                    5.
                };
                egui::Grid::new("shortcuts")
                    .min_row_height(18.)
                    .spacing(vec2(24., gap))
                    .show(ui, |ui| {
                        for (keys, action) in [
                            ("Space", "Play or pause"),
                            ("Enter / Shift + Space", "Restart song"),
                            ("Esc", "Dismiss menu, focus, dialog or Stage, then stop"),
                            ("Page Up / Page Down", "Previous / next song"),
                            ("F11", "Enter or leave Stage"),
                            ("F1", "Open help"),
                            ("Ctrl + S / Ctrl + R", "Save song / reload library"),
                            ("Ctrl + Z / Ctrl + Y", "Undo / redo song edit"),
                            ("Tab", "Toggle pattern editing"),
                            ("F", "Follow playback outside edit mode"),
                            ("Arrow keys", "Move through cells"),
                            (
                                "Z to M / Q to P",
                                "Play notes in Instruments, Piano or Edit",
                            ),
                            ("[ / ]", "Lower / raise octave"),
                            (". / Delete / Backspace", "Add a rest in Edit"),
                            ("-", "Hold a note in Edit"),
                        ] {
                            ui.colored_label(CYAN, keys);
                            ui.label(action);
                            ui.end_row();
                        }
                    });
                ui.separator();
                ui.label(concat!(
                    "Press Enter to apply a cell, chord or order edit. ",
                    "Click a row number to jump there. Double-click a section to loop it."
                ));
            } else {
                ui.heading("Unsaved changes");
                if !self.dirty_songs.is_empty() {
                    ui.label(format!(
                        "Songs with unsaved edits: {}",
                        self.dirty_songs.len()
                    ));
                }
                if self.inst_dirty {
                    ui.colored_label(
                        AMBER,
                        "Instrument changes can’t be saved. They will be lost.",
                    );
                }
                if dialog == Dialog::Close {
                    if let Some(err) = &self.interaction.save_error {
                        ui.colored_label(RED_LED, err);
                    }
                    if !self.dirty_songs.is_empty()
                        && button(ui, "Save songs and close", true, CYAN).clicked()
                    {
                        self.save_and_close(ui.ctx());
                    }
                }
                let discard = if dialog == Dialog::Close {
                    "Discard and close"
                } else {
                    "Discard and reload"
                };
                if button(ui, discard, false, RED_LED).clicked() {
                    self.dialog = None;
                    if dialog == Dialog::Close {
                        self.finish_close(ui.ctx());
                    } else {
                        self.reload_from_disk();
                    }
                }
            }
            let cancel = if dialog == Dialog::Help {
                "Done"
            } else {
                "Cancel"
            };
            if button(ui, cancel, false, CYAN).clicked() {
                self.dialog = None;
            }
        });
        if modal.should_close() {
            self.dialog = None;
        }
    }

    pub(super) fn transport(&mut self, ui: &mut Ui, v: &mut View) {
        let compact = ui.available_width() < 960.;
        let playing = v.playing && !v.paused;
        ui.horizontal(|ui| {
            if icon(ui, Icon::Previous, "Previous song (Page Up)").clicked() {
                self.step_song(-1, v);
            }
            if icon(
                ui,
                if playing { Icon::Pause } else { Icon::Play },
                "Play or pause (Space)",
            )
            .clicked()
            {
                self.play_pause(v);
            }
            if icon(ui, Icon::Next, "Next song (Page Down)").clicked() {
                self.step_song(1, v);
            }
            if icon(ui, Icon::Stop, "Stop (Esc)").clicked() {
                self.stop();
            }
            ui.add_space(if compact { 2. } else { 12. });
            let label = match v.loop_mode {
                LoopMode::SongDefault => "Loop: Auto",
                LoopMode::LoopSong => "Loop: Song",
                LoopMode::LoopSection => "Loop: Section",
                LoopMode::PlayOnce => "Play once",
            };
            if theme::tracker_button_sized(
                ui,
                label,
                v.loop_mode != LoopMode::SongDefault,
                CYAN,
                vec2(112., 30.),
            )
            .on_hover_text("Cycle repeat modes. Auto follows the song setting.")
            .clicked()
            {
                self.with_engine(|e| e.set_loop_mode(v.loop_mode.next()));
            }

            let more = ui.button("More");
            egui::Popup::menu(&more)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    if ui.button("Restart   Enter").clicked() {
                        self.play_selected();
                        ui.close();
                    }
                    if ui.button("Reset speed").clicked() {
                        self.with_engine(|e| e.set_tempo_scale(1.));
                    }
                    ui.horizontal(|ui| {
                        // Seed stepper (- / SEED / +)
                        if theme::tracker_button_sized(ui, "-", false, STEEL, vec2(22.0, 24.0))
                            .clicked()
                        {
                            self.change_seed(v.seed.saturating_sub(1).max(1), v.playing);
                        }
                        if theme::tracker_button(ui, &format!("Seed {}", v.seed), false, AMBER)
                            .clicked()
                        {
                            self.change_seed(v.seed.wrapping_add(1).max(1), true);
                        }
                        if theme::tracker_button_sized(ui, "+", false, STEEL, vec2(22.0, 24.0))
                            .clicked()
                        {
                            self.change_seed(v.seed.wrapping_add(1).max(1), v.playing);
                        }
                    })
                    .response
                    .on_hover_text("Change the random seed for a new variation");
                    let mut xp = v.transpose;
                    if ui
                        .add(Slider::new(&mut xp, -12..=12).text("Transpose"))
                        .on_hover_text("Pitch shift in semitones")
                        .changed()
                    {
                        self.with_engine(|e| e.set_transpose(xp));
                    }
                    ui.add(Slider::new(&mut self.edit_octave, 1..=6).text("Octave"));
                    if ui.button("Clear mute and solo").clicked() {
                        self.with_engine(|e| e.clear_mute_solo());
                    }
                });
            if button(ui, "Piano", self.show_piano, CYAN)
                .on_hover_text(format!(
                    "Play {} with Z–M and Q–P. Octave {} ([ / ])",
                    self.inst_names
                        .get(self.active_audition_inst(v))
                        .map(String::as_str)
                        .unwrap_or("notes"),
                    self.edit_octave
                ))
                .clicked()
            {
                self.show_piano = !self.show_piano;
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().slider_width = if compact {
                    56.
                } else {
                    (ui.available_width() * 0.21).clamp(90., 175.)
                };
                let mut volume = v.master * 100.;
                if ui
                    .add(
                        Slider::new(&mut volume, 0.0..=100.)
                            .fixed_decimals(0)
                            .suffix("%"),
                    )
                    .changed()
                {
                    self.with_engine(|e| e.set_master(volume / 100.));
                }
                ui.label("Volume");

                if !compact {
                    let (r, _) = ui.allocate_exact_size(vec2(23., 38.), Sense::hover());
                    theme::paint_stereo_vu(ui.painter(), r, v.vu_l, v.vu_r, v.peak_l, v.peak_r);
                }

                ui.add_space(8.);
                let mut speed = v.tempo_scale * 100.;
                if ui
                    .add(
                        Slider::new(&mut speed, 50.0..=200.)
                            .fixed_decimals(0)
                            .suffix("%"),
                    )
                    .changed()
                {
                    self.with_engine(|e| e.set_tempo_scale(speed / 100.));
                }
                ui.label("Speed");
            });
        });

        let muted = v
            .snap
            .as_ref()
            .is_some_and(|s| s.muted.iter().chain(&s.solo).any(|&b| b));
        if muted || self.exporting || self.unsaved() || !self.status.is_empty() {
            ui.spacing_mut().interact_size.y = 16.;
            ui.horizontal_wrapped(|ui| {
                if muted
                    && small(ui, "Unmute all", true, AMBER)
                        .on_hover_text("Clear all mute and solo settings")
                        .clicked()
                {
                    self.with_engine(|e| e.clear_mute_solo());
                }
                if self.exporting {
                    ui.colored_label(AMBER, "Exporting WAV…");
                }
                if !self.dirty_songs.is_empty() {
                    ui.colored_label(AMBER, format!("Unsaved songs  {}", self.dirty_songs.len()));
                }
                if self.inst_dirty {
                    ui.colored_label(AMBER, "Instrument changes are session only");
                }
                if !self.status.is_empty() {
                    ui.add(
                        egui::Label::new(
                            RichText::new(&self.status)
                                .color(self.status_color)
                                .size(13.),
                        )
                        .wrap(),
                    );
                }
            });
        }
        if let Some(e) = &self.audio_error {
            ui.colored_label(
                RED_LED,
                format!("Audio unavailable. Check your output device and restart.  {e}"),
            );
        }
    }
    fn library(&mut self, ui: &mut Ui, v: &View) {
        ui.add_space(6.);
        ui.horizontal(|ui| {
            ui.heading("Library");
            ui.colored_label(DIM, format!("{} songs", self.songs.len()));
        });
        ui.add_space(5.);
        ui.horizontal(|ui| {
            let clear = !self.search.is_empty();
            ui.add(
                TextEdit::singleline(&mut self.search)
                    .id(egui::Id::new("library-search"))
                    .desired_width(ui.available_width() - if clear { 36. } else { 0. })
                    .margin(Margin::symmetric(9, 7))
                    .hint_text("Title, ID or mood"),
            );
            if clear
                && small(ui, "×", false, STEEL)
                    .on_hover_text("Clear search")
                    .clicked()
            {
                self.search.clear();
            }
        });
        ComboBox::from_id_salt("collection")
            .width(ui.available_width())
            .selected_text(
                BANKS
                    .iter()
                    .find(|(b, _)| Some(*b) == self.bank_filter)
                    .map_or("All collections", |(_, name)| *name),
            )
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.bank_filter, None, "All collections");
                for (b, name) in BANKS {
                    if self
                        .songs
                        .iter()
                        .enumerate()
                        .any(|(i, s)| SongBank::for_song(&s.name, i) == b)
                    {
                        ui.selectable_value(&mut self.bank_filter, Some(b), name);
                    }
                }
            });
        ui.add_space(4.);
        let query = self.search.trim().to_lowercase();
        let mut pick = None;
        ScrollArea::vertical()
            .id_salt("songs")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.;
                let mut count = 0;
                for (bank, name) in BANKS {
                    if self.bank_filter.is_some_and(|b| b != bank) {
                        continue;
                    }
                    let rows: Vec<_> = self
                        .songs
                        .iter()
                        .enumerate()
                        .filter(|(i, s)| {
                            SongBank::for_song(&s.name, *i) == bank && matches_query(s, &query)
                        })
                        .collect();
                    if rows.is_empty() {
                        continue;
                    }
                    count += rows.len();
                    let collapsed = self.collapsed_banks.contains(&bank) && query.is_empty();
                    let (r, res) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 34.), Sense::click());
                    if ui.clip_rect().contains_rect(r.shrink(3.)) {
                        ui.painter().text(
                            r.left_center() + vec2(5., 0.),
                            Align2::LEFT_CENTER,
                            format!("{}   {name}", if collapsed { "+" } else { "−" }),
                            FontId::proportional(15.),
                            if res.hovered() { INK } else { DIM },
                        );
                        ui.painter().text(
                            r.right_center() - vec2(10., 0.),
                            Align2::RIGHT_CENTER,
                            rows.len(),
                            FontId::monospace(13.),
                            DIM,
                        );
                        theme::focus(ui, &res);
                    }
                    if res.clicked() {
                        if collapsed {
                            self.collapsed_banks.remove(&bank);
                        } else {
                            self.collapsed_banks.insert(bank);
                        }
                    }
                    if collapsed {
                        continue;
                    }
                    for (i, s) in rows {
                        let selected = i == self.interaction.pending.map_or(self.selected, |p| p.0);
                        let mut name = title(&s.name);
                        if self.dirty_songs.contains(&i) {
                            name.push_str(" *");
                        }
                        let w = ui.available_width();
                        let galley = ui.painter().layout(
                            name,
                            FontId::proportional(16.),
                            if selected { CYAN } else { INK },
                            w - 44.,
                        );
                        let (r, res) =
                            ui.allocate_exact_size(vec2(w, galley.size().y + 14.), Sense::click());
                        if selected || res.hovered() || res.is_pointer_button_down_on() {
                            theme::surface(
                                ui.painter(),
                                r,
                                if res.is_pointer_button_down_on() {
                                    RULE_BAR
                                } else if selected {
                                    theme::ACTIVE
                                } else {
                                    PANEL_HI
                                },
                            );
                        }
                        if selected {
                            for (j, h) in [8., 15., 11.].into_iter().enumerate() {
                                ui.painter().rect_filled(
                                    Rect::from_center_size(
                                        r.left_center() + vec2(9. + 4. * j as f32, 0.),
                                        vec2(2., h),
                                    ),
                                    1,
                                    CYAN,
                                );
                            }
                            if self.reveal {
                                res.scroll_to_me(Some(Align::Center));
                                self.reveal = false;
                            }
                        }
                        if !ui.clip_rect().contains_rect(r.shrink(4.)) {
                            continue;
                        }
                        ui.painter()
                            .galley(r.left_top() + vec2(29., 7.), galley, INK);
                        theme::focus(ui, &res);
                        let res = res
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text(format!("{}\nDouble-click to play", s.name));
                        if res.clicked() {
                            pick = Some((i, res.double_clicked()));
                        }
                    }
                }
                if count == 0 {
                    ui.add_space(24.);
                    ui.label("No matching songs");
                    ui.colored_label(STEEL, "Try another title or collection.");
                    if button(ui, "Clear filters", false, CYAN).clicked() {
                        self.bank_filter = None;
                        self.search.clear();
                    }
                }
            });
        if let Some((i, play)) = pick {
            if play {
                self.select_song(i);

                self.play_selected();
            } else if i != self.selected || self.interaction.pending.is_some() {
                self.navigate(i, v);
                self.reveal = false;
            }
        }
    }

    fn listen(&mut self, ui: &mut Ui, v: &View) {
        let song = &self.songs[self.selected];
        let snap = v.snap.as_ref().filter(|s| s.song == self.selected);
        let compact = ui.available_height() < 500.;

        let form_ix = self.active_form(v);
        let Some(form) = song.forms.get(form_ix) else {
            return;
        };
        let sec = snap.map_or_else(|| form.first().copied().unwrap_or(0), |s| s.section);
        let step = snap.map_or(0, |s| s.step);

        let bpm = song.sec_bpm(sec, step) * v.tempo_scale;
        ui.horizontal(|ui| {
            ui.colored_label(
                CYAN,
                if !v.playing {
                    "READY"
                } else if v.paused {
                    "PAUSED"
                } else {
                    "NOW PLAYING"
                },
            );
            ui.add_space(8.);
            ui.colored_label(
                STEEL,
                format!(
                    "{} {}     /     {bpm:.0} BPM     /     {} tracks",
                    song.key,
                    format!("{:?}", song.mode).to_lowercase(),
                    song.tracks.len()
                ),
            );
            if v.fallback && song.hall.is_some() {
                ui.colored_label(AMBER, "Synth fallback")
                    .on_hover_text("Orchestra recordings unavailable. Using synthesized parts.");
            }
        });
        ui.add(
            egui::Label::new(RichText::new(title(&song.name)).size(if compact {
                29.
            } else {
                40.
            }))
            .truncate(),
        )
        .on_hover_text(&song.name);

        ScrollArea::vertical()
            .id_salt(("mood", self.selected))
            .max_height(if compact { 38. } else { 62. })
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(&song.mood).size(15.).color(STEEL)).wrap())
                    .on_hover_text(&song.mood);
            });

        ui.add_space(if compact { 2. } else { 10. });
        let h = (ui.available_height() - 119.).max(60.);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());

        self.scene(ui, v, rect, 1.);
        self.visual_controls(ui);
        ui.add_space(7.);
        self.timeline(ui, v);
    }
    pub(super) fn scene(&self, ui: &Ui, v: &View, rect: Rect, signal_opacity: f32) {
        let h = rect.height();
        let p = ui.painter_at(rect);
        if self.sunset {
            sunset(&p, rect, &self.demo);
        } else {
            self.demo.paint_backdrop(&p, rect, self.stage_mode);
        }
        self.demo.paint_scanlines(&p, rect);
        if v.playing || self.stage_mode || !self.sunset || self.viz_mode != VizMode::Both {
            if signal_opacity <= 0. {
                return;
            }
            let mut p = p;
            p.set_opacity(signal_opacity);
            let mut scope = rect.shrink(10.);
            scope.set_top(scope.bottom() - (h * 0.21).clamp(32., 120.));
            let mut fft = scope;
            if self.viz_mode == VizMode::Both {
                scope.set_right(rect.center().x - 3.);
                fft.set_left(rect.center().x + 3.);
            }
            if self.viz_mode != VizMode::Spectrum {
                demo_bg::paint_scope(&p, scope, &v.scope_l, &v.scope_r);
            }
            if self.viz_mode != VizMode::Scope {
                demo_bg::paint_spectrum(&p, fft, &self.demo.bands, &self.demo.band_peaks);
            }
        }
    }
    pub(super) fn visual_controls(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if small(
                ui,
                if self.sunset {
                    "Sunset"
                } else {
                    self.demo.scene.label()
                },
                false,
                CYAN,
            )
            .on_hover_text("Change visual scene")
            .clicked()
            {
                if self.sunset {
                    self.sunset = false;
                } else {
                    self.demo.scene = self.demo.scene.next();
                    self.sunset = self.demo.scene == demo_bg::DemoScene::Cracktro;
                }
            }
            if small(ui, self.viz_mode.label(), false, CYAN)
                .on_hover_text("Cycle live audio displays")
                .clicked()
            {
                self.viz_mode = self.viz_mode.next();
            }
            if small(ui, "Scanlines", self.demo.scanlines, CYAN).clicked() {
                self.demo.scanlines = !self.demo.scanlines;
            }
        });
    }
    pub(super) fn timeline(&mut self, ui: &mut Ui, v: &View) {
        let song = &self.songs[self.selected];
        let snap = v.snap.as_ref().filter(|s| s.song == self.selected);

        let form_ix = self.active_form(v);
        let Some(form) = song.forms.get(form_ix) else {
            return;
        };
        let sec = snap.map_or_else(|| form.first().copied().unwrap_or(0), |s| s.section);
        let step = snap.map_or(0, |s| s.step);
        let section = song.sections.get(sec).map_or("-", |s| s.name.as_str());

        let pos = snap.map_or(0, |s| s.form_pos);
        let mut times = Vec::with_capacity(form.len());
        let mut total = 0.;
        let mut elapsed = 0.;
        for (i, &index) in form.iter().enumerate() {
            let part = &song.sections[index];
            let start = total;
            for row in 0..part.bar * part.bars {
                if i == pos && row == step {
                    elapsed = total;
                }
                total += row_seconds(part, row, v.tempo_scale);
            }
            times.push((start, total));
        }
        if total <= 0. {
            return;
        }
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 165.).max(95.);
            ui.allocate_ui_with_layout(
                vec2(width, 20.),
                egui::Layout::left_to_right(Align::Center),
                |ui| {
                    let text = format!("Section {section}    ·    {} of {}", pos + 1, form.len());
                    ui.add(egui::Label::new(RichText::new(text).size(16.)).truncate())
                        .on_hover_text(section);
                },
            );
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.monospace(format!("{}  /  ~{}", clock(elapsed), clock(total)))
                    .on_hover_text(concat!(
                        "Approximate times at the current speed, excluding repeats and reverb. ",
                        "The seed selects the arrangement before play."
                    ));
            });
        });
        let (r, res) = ui.allocate_exact_size(vec2(ui.available_width(), 42.), Sense::click());
        let p = ui.painter();
        let x = |t: f32| r.left() + t / total * r.width();
        theme::focus(ui, &res);
        let res = res.on_hover_cursor(egui::CursorIcon::PointingHand);
        let mut jump = None;
        for (i, &(a, b)) in times.iter().enumerate() {
            let part = &song.sections[form[i]];
            let seg = Rect::from_min_max(pos2(x(a), r.top()), pos2(x(b) - 2., r.bottom()));
            if !seg.is_positive() {
                continue;
            }
            let hot = res.hover_pos().is_some_and(|pt| seg.contains(pt));
            p.rect_filled(
                seg,
                4,
                if hot {
                    RULE_BAR
                } else if i == pos {
                    theme::ACTIVE
                } else {
                    PANEL_HI
                },
            );
            let label = &part.name;

            let number = (i + 1).to_string();
            let short = if theme::text_size(ui, label, 14.).x + 3. < seg.width() {
                label
            } else {
                &number
            };
            if theme::text_size(ui, short, 14.).x + 3. < seg.width() {
                p.text(
                    seg.center(),
                    Align2::CENTER_CENTER,
                    short,
                    FontId::monospace(14.),
                    if i == pos { CYAN } else { INK },
                );
            }
            if elapsed > a {
                p.hline(
                    seg.left()..=x(elapsed.min(b)).min(seg.right()),
                    seg.bottom() - 2.,
                    Stroke::new(3., CYAN),
                );
            }
            if hot {
                res.clone()
                    .on_hover_text(format!("Jump to {label}  ·  {} bars", part.bars));
                if res.clicked() {
                    jump = Some(i);
                }
            }
        }
        p.vline(
            x(elapsed),
            r.bottom() - 9. ..=r.bottom(),
            Stroke::new(2., AMBER),
        );
        if res.has_focus() && res.clicked() && jump.is_none() {
            jump = Some(pos);
        }
        if let Some(i) = jump {
            self.interaction.pending = None;
            self.with_engine(|e| {
                if snap.is_some() {
                    e.seek(i, 0)
                } else {
                    e.play_from(self.selected, i, 0)
                }
            });
            self.follow = true;
            self.browse = None;
        }
    }
}

fn clock(t: f32) -> String {
    let s = t as u32;
    format!("{}:{:02}", s / 60, s % 60)
}
fn row_seconds(sec: &crate::seq::SecData, row: u32, speed: f32) -> f32 {
    let base = sec
        .bpm
        .map_or(sec.step_ticks as f32 / 60., |b| 60. / (b * sec.beat as f32));
    base / (speed * sec.tempo.get(row as usize).copied().unwrap_or(1.))
        + sec.pauses.get(row as usize).copied().unwrap_or(0) as f32 / 1000.
}

// Paint a landscape in normalized coordinates so the horizon stays level at every aspect ratio.
fn sunset(p: &egui::Painter, r: Rect, d: &DemoState) {
    let rgb = Color32::from_rgb;
    let point = |x: f32, y: f32| pos2(r.left() + r.width() * x, r.top() + r.height() * y);
    let blend = |a: Color32, b: Color32, t: f32| {
        let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t) as u8;
        rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
    };
    let stops = [
        (0., rgb(22, 24, 56)),
        (0.28, rgb(70, 51, 109)),
        (0.49, rgb(189, 83, 122)),
        (0.63, rgb(255, 154, 103)),
        (0.64, rgb(92, 54, 112)),
        (1., rgb(15, 20, 43)),
    ];
    for pair in stops.windows(2) {
        let [(top, a), (bottom, b)] = pair else {
            continue;
        };
        for j in 0..64 {
            let y = top + (bottom - top) * j as f32 / 64.;
            p.rect_filled(
                Rect::from_min_max(
                    point(0., y),
                    point(1., y + (bottom - top) / 64.) + vec2(0., 1.),
                ),
                0,
                blend(*a, *b, j as f32 / 64.),
            );
        }
    }
    for i in 1..190 {
        let x = (i as f32 * 0.618034).fract();
        let y = (i as f32 * 47.36).sin().abs() * 0.39;
        let alpha = (105. + 75. * (i as f32 + d.time).sin()) as u8;
        p.circle_filled(
            point(x, y),
            if i % 11 == 0 { 1.3 } else { 0.7 },
            Color32::from_white_alpha(alpha),
        );
    }
    let center = point(0.5, 0.437);
    let radius = r.height() * (0.229 + 0.015 * d.beat_kick);
    for i in 0..22 {
        p.circle_filled(
            center,
            radius * (1. + i as f32 * 0.046),
            Color32::from_rgba_unmultiplied(255, 142, 88, 5),
        );
    }

    // A continuous circular edge with clipped horizontal gaps between bands.
    for i in 0..9 {
        let t = if i == 0 {
            0.
        } else {
            0.45 + (i - 1) as f32 * 0.075 + 0.005 * i as f32
        };
        let end = (0.45 + i as f32 * 0.075).min(1.);
        if t >= end {
            break;
        }
        let clip = Rect::from_min_max(
            center
                + vec2(
                    -radius - 1.,
                    radius * (2. * t - 1.) - if i == 0 { 1. } else { 0. },
                ),
            center + vec2(radius + 1., radius * (2. * end - 1.)),
        );
        p.with_clip_rect(clip).circle_filled(
            center,
            radius,
            blend(rgb(255, 226, 153), rgb(255, 92, 106), 0.5 * (t + end)),
        );
    }
    // Distant ridges and a nearer wireframe range.
    for layer in 0..3 {
        let ridge = |x: f32| {
            let f = layer as f32;
            let edge = (x - 0.5).abs() * 2.;
            let noise = |k: f32| (x * k + f * 3.3).sin();
            0.62 + 0.026 * f
                - edge
                    * (0.30 - 0.06 * f
                        + 0.095 * noise(19.)
                        + 0.035 * noise(44.)
                        + 0.02 * noise(103.))
                + 0.012 * noise(58.)
                + 0.005 * noise(189.)
        };
        let color = [rgb(114, 60, 112), rgb(64, 43, 93), rgb(26, 28, 63)][layer];
        let mut mesh = egui::Mesh::default();
        for i in 0..=240 {
            let x = i as f32 / 240.;
            mesh.colored_vertex(point(x, ridge(x)), color);
            mesh.colored_vertex(point(x, 0.69), rgb(26, 26, 59));
            if i > 0 {
                let a = i * 2;
                mesh.add_triangle(a - 2, a - 1, a);
                mesh.add_triangle(a - 1, a, a + 1);
            }
        }
        p.add(egui::Shape::mesh(mesh));
        if layer == 2 {
            for j in 0..12 {
                let t = j as f32 / 12.;
                let pts = (0..=100)
                    .map(|i| {
                        let x = i as f32 / 100.;
                        point(x, ridge(x) * (1. - t) + 0.69 * t)
                    })
                    .collect();
                p.add(egui::Shape::line(
                    pts,
                    Stroke::new(
                        0.9,
                        Color32::from_rgba_unmultiplied(175, 112, 224, 105 - j * 7),
                    ),
                ));
            }
        }
    }
    let grid = Stroke::new(1., rgb(74, 63, 126));
    for i in -26..=26 {
        let x = i as f32;
        p.line_segment(
            [point(0.5 + x * 0.019, 0.69), point(0.5 + x * 0.099, 1.)],
            grid,
        );
    }
    for j in 0..12 {
        let t = (j as f32 + (d.time * 0.65).fract()) / 12.;
        p.hline(r.x_range(), point(0., 0.69 + 0.31 * t * t).y, grid);
    }
}
