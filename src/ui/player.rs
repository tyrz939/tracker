use super::*;
use theme::{Icon, PAD, VOID, icon, tracker_button as button, tracker_button_sm as small};

const BANKS: [(SongBank, &str); 8] = [
    (SongBank::Custom, "My songs"),
    (SongBank::Sketch, "Sketchbook"),
    (SongBank::Orch2, "Sampled orchestra"),
    (SongBank::Boot2, "Bootstrap remastered"),
    (SongBank::Bootstrap, "Bootstrap"),
    (SongBank::Orch, "Synth orchestra"),
    (SongBank::Demo, "Demos"),
    (SongBank::Jane, "Jane"),
];

pub(super) const EXPORT_HINT: &str =
    "Export WAV (F7). Mute, solo, speed and transpose are not included.";
fn bank_for(id: &str, i: usize) -> SongBank {
    if id.starts_with("custom-") || id.contains("-edit") {
        SongBank::Custom
    } else {
        SongBank::for_song(id, i)
    }
}
pub(super) fn title(id: &str) -> String {
    if let Some(id) = id.strip_prefix("custom-") {
        return display_words(id, false);
    }
    if let Some((base, num)) = id.rsplit_once("-edit") {
        if num.is_empty() {
            return format!("{} (edited)", words(base));
        }
        if let Some(n) = num.strip_prefix('-').and_then(|s| s.parse::<u32>().ok()) {
            return format!("{} (edited {n})", words(base));
        }
    }
    words(id)
}
fn words(id: &str) -> String {
    display_words(id, true)
}
fn display_words(id: &str, numbered: bool) -> String {
    let mut words: Vec<_> = id.split(['-', '_']).filter(|s| !s.is_empty()).collect();
    if numbered && words.len() > 2 && words[1].parse::<usize>().is_ok() {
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
        if (self.tab == WorkspaceTab::Listen || self.stage_mode)
            && v.playing
            && let Some(s) = &v.snap
            && s.song != self.selected
            && self.interaction.pending.is_none()
        {
            self.select_song(s.song);
        }
        if self.stage_mode {
            self.stage_ui(ui, v);
            self.overlay(ui);
            self.interaction.focused = ui.ctx().memory(|m| m.focused());
            return;
        }
        let frame = || {
            Frame::NONE
                .fill(PANEL)
                .inner_margin(Margin::symmetric(PAD, 5))
        };
        let width = ui.available_width();
        egui::Panel::top("nav")
            .frame(frame())
            .resizable(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (mark, _) = ui.allocate_exact_size(vec2(62., 30.), Sense::hover());
                    for (i, h) in [9., 19., 28., 15., 7.].into_iter().enumerate() {
                        ui.painter().rect_filled(
                            Rect::from_center_size(
                                mark.left_center() + vec2(3. + 5. * i as f32, 0.),
                                vec2(3., h),
                            ),
                            0,
                            if i == 2 { AMBER } else { CYAN },
                        );
                    }
                    ui.painter().text(
                        mark.left_center() + vec2(31., 0.),
                        Align2::LEFT_CENTER,
                        "RT",
                        FontId::monospace(theme::FONT_LG),
                        AMBER,
                    );

                    ui.spacing_mut().item_spacing.x = 5.;

                    for (tab, name) in [
                        (WorkspaceTab::Listen, "Listen"),
                        (WorkspaceTab::Pattern, "Pattern"),
                        (WorkspaceTab::SynthLab, "Instruments"),
                        (WorkspaceTab::Mixer, "Mixer"),
                    ] {
                        if theme::tab(ui, name, self.tab == tab)
                            .on_hover_text(match tab {
                                WorkspaceTab::Listen => "Library and playback (F2)",
                                WorkspaceTab::Pattern => "Edit notes and sections (F3)",
                                WorkspaceTab::SynthLab => "Choose and audition instruments (F4)",
                                WorkspaceTab::Mixer => "Change track instruments and levels (F5)",
                            })
                            .clicked()
                        {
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

                        ui.menu_button(if self.unsaved() { "Song *" } else { "Song" }, |ui| {
                            if ui.button("New song").clicked() {
                                self.request_name(false);
                                *v = self.view();
                                ui.close();
                            }
                            let target = self.export_target();
                            let title_text = title(&self.songs[target].name);
                            if self.docs.owns(target)
                                && ui.button(format!("Rename {title_text}")).clicked()
                            {
                                self.request_name(true);
                                ui.close();
                            }
                            if ui.button(format!("Save {title_text}    Ctrl+S")).clicked() {
                                self.save_current_song();
                                ui.close();
                            }
                            if ui.button("Reload library     Ctrl+R").clicked() {
                                self.request_reload();
                                *v = self.view();
                                ui.close();
                            }
                            if ui
                                .add_enabled(
                                    !self.exporting,
                                    egui::Button::new(format!(
                                        "Export WAV · {}",
                                        title(&self.songs[self.export_target()].name)
                                    )),
                                )
                                .on_hover_text(EXPORT_HINT)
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

        egui::Panel::bottom("keys")
            .resizable(false)
            .frame(Frame::NONE.fill(WELL).inner_margin(Margin::symmetric(6, 3)))
            .show(ui, |ui| self.key_bar(ui, v));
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
                    (width * 0.25).clamp(244., 388.)
                } else {
                    250.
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
            .frame(Frame::NONE.fill(VOID).inner_margin(Margin::same(10)))
            .show(ui, |ui| {
                if listening {
                    if let Some(i) = self
                        .interaction
                        .highlight
                        .filter(|&i| i != self.selected && self.matches().contains(&i))
                    {
                        let name = title(&self.songs[i].name);
                        ui.horizontal_wrapped(|ui| {
                            ui.colored_label(AMBER, &name);
                            if small(ui, "Play", false, PHOSPHOR)
                                .on_hover_text(format!("Play {name}"))
                                .clicked()
                            {
                                self.select_song(i);
                                self.play_selected();
                                *v = self.view();
                            }
                            if small(ui, "Edit", false, CYAN)
                                .on_hover_text(format!("Edit {name} without interrupting playback"))
                                .clicked()
                            {
                                self.open_editor(i);
                            }
                            if ui
                                .add_enabled(!self.exporting, egui::Button::new("Export WAV"))
                                .on_hover_text(format!("{name}\n{EXPORT_HINT}"))
                                .clicked()
                            {
                                self.export_song(i, v.seed);
                            }
                        });
                    }
                    if self.tab == WorkspaceTab::Listen {
                        self.listen(ui, v);
                    }
                } else {
                    ui.horizontal(|ui| {
                        let name = title(&self.songs[self.selected].name);
                        let width = ui
                            .painter()
                            .layout_no_wrap(name.clone(), FontId::monospace(19.), INK)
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
                                RichText::new(format!(
                                    "Row {}    {} voices",
                                    self.row_text(s.step as usize),
                                    s.voices
                                ))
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
                                .show(ui, |ui| {
                                    ui.push_id(
                                        ("mixer", self.docs.generation, self.selected),
                                        |ui| self.mixer_view(ui, v),
                                    );
                                });
                        }
                        _ => {}
                    }
                }
            });
        self.overlay(ui);
        self.interaction.focused = ui.ctx().memory(|m| m.focused());
    }

    pub(super) fn open_editor(&mut self, i: usize) {
        self.interaction.pending = None;
        self.interaction.highlight = None;
        self.select_song(i);
        self.tab = WorkspaceTab::Pattern;
        self.track_filter = TrackFilter::All;
    }
    pub(super) fn overlay(&mut self, ui: &mut Ui) {
        let Some(dialog) = self.dialog else { return };
        if matches!(
            dialog,
            Dialog::New | Dialog::Rename | Dialog::PickInstrument | Dialog::UseInstrument
        ) {
            self.tools_dialog(ui, dialog);
            return;
        }
        let short = ui.ctx().content_rect().height() < 600.;
        let frame = Frame::popup(ui.style())
            .fill(PANEL)
            .inner_margin(Margin::same(if short { 12 } else { 18 }));
        let modal = egui::Modal::new(egui::Id::new(("dialog", dialog as u8))).frame(frame);
        let modal = modal.show(ui.ctx(), |ui| {
            ui.set_width(608.);
            if short {
                ui.style_mut().override_font_id = Some(FontId::monospace(13.));
            }
            ui.spacing_mut().item_spacing.y = if short { 2. } else { 6. };
            if dialog == Dialog::Help {
                ui.heading("Keyboard shortcuts");
                ui.separator();
                let gap = if short { 1. } else { 4. };
                egui::Grid::new("shortcuts")
                    .min_row_height(if short { 15. } else { 18. })
                    .spacing(vec2(24., gap))
                    .show(ui, |ui| {
                        for (keys, action) in [
                            ("Space", "Play or pause"),
                            ("Enter / Shift + Space", "Restart song"),
                            ("Esc", "Dismiss menu, focus, dialog or Stage, then stop"),
                            ("Page Up / Page Down", "Previous / next song"),
                            ("F11", "Enter or leave Stage"),
                            ("F1 / F12", "Help / toggle Tab navigation"),
                            ("Ctrl + F or /", "Find song, then arrows and Enter"),
                            ("F2–F5 / F6 / F7", "Workspaces / new song / export WAV"),
                            ("F8 / F9 / F10", "Loop part / mute / solo selected track"),
                            ("Left / Right", "Jump between parts in Listen"),
                            ("Ctrl + Up / Down", "Select track in Listen"),
                            ("+ / -", "Adjust volume in Listen"),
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
                    "Ctrl+1/2/3 focuses note, chord or order. Enter applies. ",
                    "Click a row to jump. Double-click a section to loop."
                ));
            } else {
                ui.heading(if self.unsaved() {
                    "Unsaved changes"
                } else {
                    "Export in progress"
                });
                if dialog == Dialog::Close && self.exporting {
                    ui.colored_label(
                        AMBER,
                        format!(
                            "Closing now cancels the export of {}.",
                            self.docs.export_title
                        ),
                    );
                }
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
                        ScrollArea::vertical().max_height(135.).show(ui, |ui| {
                            ui.colored_label(RED_LED, err);
                        });
                    }
                    self.conflict_button(ui);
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
        let playing = self.playing_selected(v) && !v.paused;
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
            ui.add_space(if compact { 0. } else { 12. });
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
                self.interaction.restore_loop = None;
                self.with_engine(|e| e.set_loop_mode(v.loop_mode.next()));
            }

            let more = ui
                .button("More")
                .on_hover_text("Restart, seed, transpose and octave");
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
                        .add(Slider::new(&mut xp, -12..=12).reset_to(0).text("Transpose"))
                        .on_hover_text("Pitch shift in semitones")
                        .changed()
                    {
                        self.with_engine(|e| e.set_transpose(xp));
                    }
                    ui.add(
                        Slider::new(&mut self.edit_octave, 1..=6)
                            .reset_to(4)
                            .text("Octave"),
                    );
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
                    42.
                } else {
                    (ui.available_width() * 0.21).clamp(90., 175.)
                };
                let mut volume = v.master * 100.;
                if ui
                    .add(
                        Slider::new(&mut volume, 0.0..=100.)
                            .reset_to(90.)
                            .fixed_decimals(0)
                            .suffix("%"),
                    )
                    .changed()
                {
                    self.with_engine(|e| e.set_master(volume / 100.));
                }
                ui.label("Volume");

                if !compact {
                    let (r, _) = ui.allocate_exact_size(vec2(23., 34.), Sense::hover());
                    theme::paint_stereo_vu(ui.painter(), r, v.vu_l, v.vu_r, v.peak_l, v.peak_r);
                }

                ui.add_space(8.);
                let mut speed = v.tempo_scale * 100.;
                if ui
                    .add(
                        Slider::new(&mut speed, 50.0..=200.)
                            .reset_to(100.)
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

        let muted = if self.playing_selected(v) {
            v.snap
                .as_ref()
                .is_some_and(|s| s.muted.iter().chain(&s.solo).any(|&b| b))
        } else {
            self.interaction
                .switches
                .get(&self.selected)
                .is_some_and(|s| !s.is_empty())
        };

        if muted || self.exporting || self.unsaved() || !self.status.is_empty() {
            ui.spacing_mut().interact_size.y = 16.;
            ui.horizontal_wrapped(|ui| {
                self.conflict_button(ui);
                if muted
                    && small(ui, "Unmute all", true, AMBER)
                        .on_hover_text("Clear all mute and solo settings")
                        .clicked()
                {
                    if self.playing_selected(v) {
                        self.with_engine(|e| e.clear_mute_solo());
                    }
                    self.interaction.switches.remove(&self.selected);
                }
                if self.exporting {
                    ui.colored_label(AMBER, format!("Exporting {}…", self.docs.export_title));
                }
                if !self.dirty_songs.is_empty() {
                    ui.colored_label(AMBER, format!("Unsaved songs  {}", self.dirty_songs.len()));
                }
                if self.inst_dirty {
                    ui.colored_label(AMBER, "Instrument changes are session only");
                }
                if let Some(dir) = &self.interaction.export_folder
                    && small(ui, "Open folder", false, CYAN)
                        .on_hover_text(dir.display().to_string())
                        .clicked()
                    && let Err(err) = std::process::Command::new("explorer.exe").arg(dir).spawn()
                {
                    self.set_status(format!("Cannot open folder. {err}"), RED_LED);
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

    pub(super) fn matches(&self) -> Vec<usize> {
        let query = self.search.trim().to_lowercase();
        let mut out = Vec::new();
        for (bank, _) in BANKS {
            if self.bank_filter.is_some_and(|b| b != bank)
                || query.is_empty() && self.collapsed_banks.contains(&bank)
            {
                continue;
            }
            out.extend(
                self.songs
                    .iter()
                    .enumerate()
                    .filter(|(i, s)| bank_for(&s.name, *i) == bank && matches_query(s, &query))
                    .map(|(i, _)| i),
            );
        }
        out
    }
    fn library(&mut self, ui: &mut Ui, v: &View) {
        theme::section_bar(ui, "Library", Some(&format!("{} songs", self.songs.len())));
        ui.horizontal(|ui| {
            let clear = !self.search.is_empty();

            let search = ui.add(
                TextEdit::singleline(&mut self.search)
                    .id(egui::Id::new("library-search"))
                    .desired_width(ui.available_width() - if clear { 36. } else { 0. })
                    .margin(Margin::symmetric(9, 7))
                    .hint_text("Find title, ID or mood"),
            );
            if search.changed() {
                self.interaction.highlight = None;
                self.reveal = true;
            }
            search.on_hover_text("Find a song (Ctrl+F or /). Use arrows to browse, Enter to play.");
            if clear
                && small(ui, "×", false, STEEL)
                    .on_hover_text("Clear search")
                    .clicked()
            {
                self.search.clear();
                self.interaction.highlight = None;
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
                        .any(|(i, s)| bank_for(&s.name, i) == b)
                    {
                        ui.selectable_value(&mut self.bank_filter, Some(b), name);
                    }
                }
            });

        ui.label(
            RichText::new("Select · Double-click to play")
                .size(12.)
                .color(STEEL),
        );
        let query = self.search.trim().to_lowercase();
        let mut pick = None;
        ScrollArea::vertical()
            .id_salt("songs")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                let mut count = 0;
                for (bank, name) in BANKS {
                    if self.bank_filter.is_some_and(|b| b != bank) {
                        continue;
                    }
                    let rows: Vec<_> = self
                        .songs
                        .iter()
                        .enumerate()
                        .filter(|(i, s)| bank_for(&s.name, *i) == bank && matches_query(s, &query))
                        .collect();
                    if rows.is_empty() {
                        continue;
                    }
                    count += rows.len();
                    let collapsed = self.collapsed_banks.contains(&bank) && query.is_empty();
                    let (r, res) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 27.), Sense::click());
                    if ui.clip_rect().contains_rect(r.shrink(3.)) {
                        ui.painter().text(
                            r.left_center() + vec2(5., 0.),
                            Align2::LEFT_CENTER,
                            format!("{}   {name}", if collapsed { "+" } else { "−" }),
                            FontId::monospace(15.),
                            if res.hovered() { INK } else { AMBER },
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
                        let selected = i
                            == self.interaction.highlight.unwrap_or_else(|| {
                                self.interaction.pending.map_or(self.selected, |p| p.0)
                            });
                        let mut name = title(&s.name);
                        if self.dirty_songs.contains(&i) {
                            name.push_str(" *");
                        }
                        let w = ui.available_width();
                        let galley = ui.painter().layout(
                            name,
                            FontId::monospace(15.),
                            if selected { WELL } else { INK },
                            w - 27.,
                        );
                        let (r, res) =
                            ui.allocate_exact_size(vec2(w, galley.size().y + 10.), Sense::click());
                        if selected || res.hovered() || res.is_pointer_button_down_on() {
                            theme::surface(
                                ui.painter(),
                                r,
                                if res.is_pointer_button_down_on() {
                                    if selected { AMBER } else { RULE }
                                } else if selected {
                                    CYAN
                                } else {
                                    PANEL_HI
                                },
                            );
                        }
                        if selected || i == self.selected && v.playing {
                            ui.painter().text(
                                r.left_center() + vec2(5., 0.),
                                Align2::LEFT_CENTER,
                                if i == self.selected && v.playing {
                                    "*"
                                } else {
                                    ">"
                                },
                                FontId::monospace(16.),
                                if selected { WELL } else { PHOSPHOR },
                            );
                            if self.reveal && selected {
                                res.scroll_to_me(Some(Align::Center));
                                self.reveal = false;
                            }
                        }
                        if !ui.clip_rect().contains_rect(r.shrink(4.)) {
                            continue;
                        }
                        ui.painter()
                            .galley(r.left_top() + vec2(19., 5.), galley, INK);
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
            self.interaction.highlight = None;
            if play {
                self.select_song(i);

                self.play_selected();
            } else if v.playing {
                self.interaction.pending = None;
                self.interaction.highlight = Some(i);
            } else if i != self.selected || self.interaction.pending.is_some() {
                self.navigate(i, v);
                self.reveal = false;
            }
        }
    }

    pub(super) fn scene(&self, ui: &Ui, v: &View, rect: Rect, signal_opacity: f32) {
        let p = ui.painter_at(rect);
        self.demo.paint_backdrop(&p, rect, true);
        self.demo.paint_scanlines(&p, rect);
        let mut strip = rect.shrink(10.);
        strip.set_top(strip.bottom() - (rect.height() * 0.21).clamp(32., 120.));
        self.signal(ui, v, strip, signal_opacity);
    }
    pub(super) fn signal(&self, ui: &Ui, v: &View, rect: Rect, signal_opacity: f32) {
        if signal_opacity <= 0. {
            return;
        }
        let mut p = ui.painter_at(rect);
        p.set_opacity(signal_opacity);
        let mut scope = rect;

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
    pub(super) fn visual_controls(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if small(ui, self.demo.scene.label(), false, CYAN)
                .on_hover_text("Change visual scene")
                .clicked()
            {
                self.demo.scene = self.demo.scene.next();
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
                0,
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
                res.clone().on_hover_text(format!(
                    "Jump to {label}  ·  {} bars. Double-click to loop.",
                    part.bars
                ));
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
            if snap.is_some() {
                self.with_engine(|e| e.seek(i, 0));
            } else {
                self.start_at(i, 0);
            }
            if res.double_clicked() {
                self.repeat_part();
            }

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

impl App {
    fn conflict_button(&mut self, ui: &mut Ui) {
        if let Some(i) = self.docs.conflict
            && ui
                .button(format!("Save {} as copy", title(&self.songs[i].name)))
                .clicked()
        {
            self.save_target(i, true);
            self.interaction.save_error = None;
        }
    }
}
