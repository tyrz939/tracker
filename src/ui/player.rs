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
        .map(|s| {
            let mut c = s.chars();
            format!("{}{}", c.next().unwrap().to_uppercase(), c.as_str())
        })
        .collect::<Vec<_>>()
        .join(" ")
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
        self.stage_mode = !self.stage_mode;
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.stage_mode));
    }
    pub(super) fn navigate(&mut self, i: usize, v: &View) {
        self.select_song(i);
        self.reveal = true;
        if v.playing {
            self.with_engine(|e| {
                e.play(i);
                e.set_paused(v.paused);
            });
        }
    }
    pub(super) fn tracker_ui(&mut self, ui: &mut Ui, v: &mut View) {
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
                    if !self.stage_mode {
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
                    } else {
                        ui.label(RichText::new("Stage").color(AMBER).size(18.));
                        let (r, _) = ui.allocate_exact_size(
                            vec2((width - 420.).max(60.), 34.),
                            Sense::hover(),
                        );
                        self.demo.paint_sine_scroller(
                            ui.painter(),
                            r,
                            &self.songs[self.selected].mood,
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if button(
                            ui,
                            if self.stage_mode {
                                "Exit stage"
                            } else {
                                "Stage"
                            },
                            self.stage_mode,
                            CYAN,
                        )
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
                        if !self.stage_mode {
                            ui.menu_button(if self.unsaved() { "Song *" } else { "Song" }, |ui| {
                                if ui.button("New song").clicked() {
                                    self.create_new_song();
                                    ui.close();
                                }
                                if ui.button("Save song     Ctrl+S").clicked() {
                                    self.save_current_song();
                                    ui.close();
                                }
                                if ui.button("Reload library     Ctrl+R").clicked() {
                                    self.request_reload();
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
        let listening = self.tab == WorkspaceTab::Listen || self.stage_mode;
        if !self.stage_mode && matches!(self.tab, WorkspaceTab::Listen | WorkspaceTab::Pattern) {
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
                        ui.add(egui::Label::new(RichText::new(name).size(19.)).truncate())
                            .on_hover_text(&self.songs[self.selected].name);
                        if button(ui, "Save", self.dirty_songs.contains(&self.selected), AMBER)
                            .on_hover_text(
                                "Save song (Ctrl+S). Instrument tweaks are session only.",
                            )
                            .clicked()
                        {
                            self.save_current_song();
                        }
                        if button(ui, "Follow", self.follow, CYAN)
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
        let modal = egui::Modal::new(egui::Id::new(("dialog", dialog as u8))).show(ui.ctx(), |ui| {
            ui.set_width(468.);
            ui.spacing_mut().item_spacing.y = 6.;
            if dialog == Dialog::Help {
                ui.heading("Keyboard shortcuts");
                ui.separator();
                egui::Grid::new("shortcuts").min_row_height(18.).spacing(vec2(24., if ui.ctx().content_rect().height() < 600. { 3. } else { 5. })).show(ui, |ui| {
                    for (keys, action) in [
                        ("Space", "Play or pause"),
                        ("Enter / Shift + Space", "Restart song"),
                        ("Esc", "Stop playback and notes"),
                        ("Page Up / Page Down", "Previous / next song"),
                        ("F11", "Enter or leave Stage"),
                        ("F1", "Open help"),
                        ("Ctrl + S / Ctrl + R", "Save song / reload library"),
                        ("Ctrl + Z / Ctrl + Y", "Undo / redo song edit"),
                        ("Tab", "Toggle pattern editing"),
                        ("F", "Follow playback outside edit mode"),
                        ("Arrow keys", "Move through cells"),
                        ("Z to M / Q to P", "Play notes in Instruments, Piano or Edit"),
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
                ui.label("Press Enter to apply a cell, chord or order edit. Click a row number to jump there. Double-click a section to loop it.");
            } else {
                ui.heading("Discard unsaved changes?");
                ui.label(format!("{} unsaved songs. Instrument changes last only for this session.", self.dirty_songs.len()));
                if button(ui, if dialog == Dialog::Close { "Discard and close" } else { "Discard and reload" }, true, RED_LED).clicked() {
                    self.dialog = None;
                    if dialog == Dialog::Close {
                        self.closing = true;
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    } else {
                        self.reload_from_disk();
                    }
                }
            }
            if button(ui, if dialog == Dialog::Help { "Done" } else { "Cancel" }, false, CYAN).clicked() {
                self.dialog = None;
            }
        });
        if modal.should_close() {
            self.dialog = None;
        }
    }

    fn transport(&mut self, ui: &mut Ui, v: &mut View) {
        let compact = ui.available_width() < 960.;
        let playing = v.playing && !v.paused;
        ui.horizontal(|ui| {
            let n = self.songs.len();
            if icon(ui, Icon::Previous, "Previous song (Page Up)").clicked() {
                self.navigate((self.selected + n - 1) % n, v);
            }
            if icon(
                ui,
                if playing { Icon::Pause } else { Icon::Play },
                "Play or pause (Space)",
            )
            .clicked()
            {
                self.with_engine(|e| {
                    if v.playing {
                        e.toggle_pause()
                    } else {
                        e.play(self.selected)
                    }
                });
            }
            if icon(ui, Icon::Next, "Next song (Page Down)").clicked() {
                self.navigate((self.selected + 1) % n, v);
            }
            if icon(ui, Icon::Stop, "Stop (Esc)").clicked() {
                self.with_engine(|e| {
                    e.stop();
                    e.audition_panic();
                });
                self.held_midi.clear();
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
            ui.menu_button("More", |ui| {
                if ui.button("Restart   Enter").clicked() {
                    self.with_engine(|e| e.play(self.selected));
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
                        let i = self.selected;
                        let next = v.seed.saturating_sub(1).max(1);
                        self.with_engine(|e| {
                            e.set_seed(next);
                            if e.playing() {
                                e.play(i);
                            }
                        });
                    }
                    if theme::tracker_button(ui, &format!("Seed {}", v.seed), false, AMBER)
                        .clicked()
                    {
                        let i = self.selected;
                        self.with_engine(|e| {
                            e.set_seed(e.seed().wrapping_add(1).max(1));
                            e.play(i);
                        });
                        self.follow = true;
                        self.browse = None;
                    }
                    if theme::tracker_button_sized(ui, "+", false, STEEL, vec2(22.0, 24.0))
                        .clicked()
                    {
                        let i = self.selected;
                        self.with_engine(|e| {
                            e.set_seed(e.seed().wrapping_add(1).max(1));
                            if e.playing() {
                                e.play(i);
                            }
                        });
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
                if !compact {
                    let (r, _) = ui.allocate_exact_size(vec2(23., 38.), Sense::hover());
                    theme::paint_stereo_vu(ui.painter(), r, v.vu_l, v.vu_r, v.peak_l, v.peak_r);
                }
            });
        });
        let (msg, col) = if let Some(e) = &self.audio_error {
            (
                format!("Audio unavailable. Check your output device and restart.  {e}"),
                RED_LED,
            )
        } else if self.exporting {
            ("Exporting WAV…".into(), AMBER)
        } else if self.unsaved() {
            (
                format!(
                    "Unsaved songs  {}    {}    {}",
                    self.dirty_songs.len(),
                    if self.inst_dirty {
                        "Instrument changes are session only"
                    } else {
                        ""
                    },
                    self.status
                ),
                AMBER,
            )
        } else {
            (self.status.clone(), self.status_color)
        };
        if !msg.is_empty() {
            ui.add(egui::Label::new(RichText::new(&msg).color(col).size(13.)).truncate())
                .on_hover_text(msg);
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
            ui.add(
                TextEdit::singleline(&mut self.search)
                    .desired_width((ui.available_width() - 42.).max(80.))
                    .margin(Margin::symmetric(9, 7))
                    .hint_text("Search title or ID"),
            );
            if small(ui, "×", false, STEEL)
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
                            SongBank::for_song(&s.name, *i) == bank
                                && (query.is_empty()
                                    || s.name.to_lowercase().contains(&query)
                                    || title(&s.name).to_lowercase().contains(&query))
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
                        let selected = i == self.selected;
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
                self.with_engine(|e| e.play(i));
            } else if i != self.selected {
                self.navigate(i, v);
                self.reveal = false;
            }
        }
    }

    fn listen(&mut self, ui: &mut Ui, v: &View) {
        let song = &self.songs[self.selected];
        let snap = v.snap.as_ref().filter(|s| s.song == self.selected);
        let compact = ui.available_height() < 500.;
        // Preview the first pass with a private draw, without touching playback RNG state.
        let form_ix = snap.map_or_else(
            || {
                crate::dsp::Rng::new(v.seed ^ crate::model::hash_name(&song.name))
                    .range(0, song.forms.len().saturating_sub(1) as u32) as usize
            },
            |s| s.form,
        );
        let Some(form) = song.forms.get(form_ix) else {
            return;
        };
        let sec = snap.map_or_else(|| form.first().copied().unwrap_or(0), |s| s.section);
        let step = snap.map_or(0, |s| s.step);
        let section = song.sections.get(sec).map_or("-", |s| s.name.as_str());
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
        if !self.stage_mode {
            ScrollArea::vertical()
                .id_salt(("mood", self.selected))
                .max_height(if compact { 38. } else { 62. })
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(RichText::new(&song.mood).size(15.).color(STEEL)).wrap(),
                    )
                    .on_hover_text(&song.mood);
                });
        }
        ui.add_space(if compact { 2. } else { 10. });
        let h = (ui.available_height() - 119.).max(60.);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
        let p = ui.painter_at(rect);
        if self.sunset {
            sunset(&p, rect, &self.demo);
        } else {
            self.demo.paint_backdrop(&p, rect, self.stage_mode);
        }
        self.demo.paint_scanlines(&p, rect);
        if v.playing || self.stage_mode || !self.sunset || self.viz_mode != VizMode::Both {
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
        ui.add_space(7.);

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
            ui.label(RichText::new(format!("Section {section}    ·    {} of {}", pos + 1, form.len())).size(16.));
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.monospace(format!("{}  /  ~{}", clock(elapsed), clock(total)))
                    .on_hover_text("Approximate position and length of this arrangement at the current speed, without repeats or reverb tail. Before play, the seed selects the arrangement.");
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
            if theme::text_size(ui, label, 14.).x + 3. < seg.width() {
                p.text(
                    seg.center(),
                    Align2::CENTER_CENTER,
                    label,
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
        p.vline(x(elapsed), r.y_range(), Stroke::new(2., AMBER));
        if res.has_focus() && res.clicked() && jump.is_none() {
            jump = Some(pos);
        }
        if let Some(i) = jump {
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
    for i in 0..200 {
        let t = i as f32 / 200.;
        if i > 80 && i % 15 < (i - 70) / 15 {
            continue;
        }
        let y = 2. * t - 1.;
        let w = radius * (1. - y * y).sqrt();
        let a = center + vec2(-w, y * radius);
        p.rect_filled(
            Rect::from_min_size(a, vec2(w * 2., radius / 100. + 0.8)),
            0,
            blend(rgb(255, 226, 153), rgb(255, 92, 106), t),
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
