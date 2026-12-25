use super::*;
impl App {
    fn clamp_track(&mut self, i: usize, s: usize) {
        let tracks = self.visible_tracks(i, s);
        if !tracks.contains(&self.cursor_track)
            && let Some(&t) = tracks.first()
        {
            self.cursor_track = t;
            self.interaction.column_reveal = true;
        }
    }
    pub(super) fn row_text(&self, row: usize) -> String {
        if self.interaction.hex {
            format!("{row:02X}")
        } else {
            format!("{row:02}")
        }
    }
    pub(super) fn visible_tracks(&self, song_i: usize, sec_i: usize) -> Vec<usize> {
        let song = &self.songs[song_i];
        let n = song.tracks.len();
        let orchestral_like = song.hall.is_some() || song.stage.is_some() || n > 8;
        if !orchestral_like {
            return (0..n).collect();
        }
        let sec = song.sections.get(sec_i);
        let out: Vec<usize> = (0..n)
            .filter(|&ti| match self.track_filter {
                TrackFilter::All => true,
                TrackFilter::Bus(b) => song.tracks[ti].bus == b,
                TrackFilter::Active => sec.and_then(|s| s.pats.get(ti)).is_some_and(|alts| {
                    alts.iter()
                        .any(|p| p.iter().any(|st| !matches!(st, crate::pattern::Step::Rest)))
                }),
            })
            .collect();
        if out.is_empty() {
            (0..n).collect()
        } else {
            out
        }
    }

    pub(super) fn order_panel(&mut self, ui: &mut Ui, v: &View) {
        let song_idx = self.selected;
        let song = &self.songs[song_idx];
        let snap = v.snap.as_ref().filter(|s| s.song == song_idx && v.playing);

        let form_ix = self.active_form(v);
        let form = song.forms.get(form_ix).cloned().unwrap_or_default();

        theme::section_bar(
            ui,
            "Sections",
            Some(&format!(
                "{}/{}  Pass {}",
                form_ix + 1,
                song.forms.len().max(1),
                snap.map(|s| s.loop_n + 1).unwrap_or(1)
            )),
        );
        ui.add_space(4.0);

        // Quick section actions: +SEC / DUP / LOOP
        ui.horizontal_wrapped(|ui| {
            if theme::tracker_button_sm(ui, "+ Add", false, PHOSPHOR).clicked() {
                let before = self.lib.songs[song_idx].clone();
                let name = editor::blank_in(&mut self.lib.songs[song_idx], 4, form_ix);
                self.interaction.order_pos = Some(form.len());
                self.history.push(before);
                self.commit_song_edit(song_idx);
                if let Some(si) = self.songs[song_idx]
                    .sections
                    .iter()
                    .position(|s| s.name == name)
                {
                    self.browse = Some(si);
                    self.follow = false;
                }
                self.set_status(format!("Added section {name}"), PHOSPHOR);
            }
            if theme::tracker_button_sm(ui, "Duplicate", false, CYAN).clicked() {
                let shown = self.shown_section(v);
                if let Some(sec_name) = self.songs[song_idx]
                    .sections
                    .get(shown)
                    .map(|s| s.name.clone())
                {
                    let before = self.lib.songs[song_idx].clone();
                    match editor::duplicate_in(&mut self.lib.songs[song_idx], &sec_name, form_ix) {
                        Ok(new_name) => {
                            self.interaction.order_pos = Some(form.len());
                            self.history.push(before);
                            self.commit_song_edit(song_idx);
                            if let Some(si) = self.songs[song_idx]
                                .sections
                                .iter()
                                .position(|s| s.name == new_name)
                            {
                                self.browse = Some(si);
                                self.follow = false;
                            }
                            self.set_status(format!("Duplicated {sec_name} -> {new_name}"), CYAN);
                        }
                        Err(e) => self.set_status(e, RED_LED),
                    }
                }
            }
            let sect_loop = v.loop_mode == LoopMode::LoopSection
                && snap.is_some_and(|s| {
                    s.form_pos == self.order_pos_for_section(v, self.shown_section(v))
                });
            if theme::tracker_button_sm(ui, "Hear part", sect_loop, AMBER)
                .on_hover_text("Play just this section on repeat (F8)")
                .clicked()
            {
                self.loop_shown(v);
            }
        });
        ui.add_space(4.0);

        // Inline form sequence editor
        if self.form_buf_key != (song_idx, form_ix) {
            self.form_buf = self.lib.songs[song_idx]
                .forms
                .get(form_ix)
                .cloned()
                .unwrap_or_default();
            self.form_buf_key = (song_idx, form_ix);
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new("Order").monospace().size(FONT_SM).color(DIM));
            let resp = ui.add(
                TextEdit::singleline(&mut self.form_buf)
                    .id(egui::Id::new("order-field"))
                    .desired_width((ui.available_width() - 62.).max(60.)),
            );
            let enter = resp
                .on_hover_text("Type section names in order and press Enter (Ctrl+3 to focus)")
                .lost_focus()
                && ui.input(|i| i.key_pressed(Key::Enter));
            if theme::tracker_button_sm(ui, "Apply", false, CYAN)
                .on_hover_text("Apply this section order (Enter)")
                .clicked()
                || enter
            {
                let before = self.lib.songs[song_idx].clone();
                match editor::set_form(&mut self.lib.songs[song_idx], form_ix, &self.form_buf) {
                    Ok(()) => {
                        self.history.push(before);
                        self.commit_song_edit(song_idx);
                        self.set_status(format!("Updated form: {}", self.form_buf), PHOSPHOR);
                    }
                    Err(e) => {
                        self.set_status(
                            format!(
                                "Cannot set order. {e}. Use section names separated by spaces."
                            ),
                            RED_LED,
                        );
                    }
                }
            }
        });
        ui.add_space(4.0);

        // Order list well
        let shown = self.shown_section(v);
        let selected = if self.follow {
            snap.map_or(0, |s| s.form_pos)
        } else {
            self.interaction
                .order_pos
                .filter(|&p| form.get(p) == Some(&shown))
                .unwrap_or_else(|| self.order_pos_for_section(v, shown))
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new("Move").size(FONT_SM).color(DIM));
            for (name, offset) in [("Earlier", -1isize), ("Later", 1)] {
                let to = selected
                    .checked_add_signed(offset)
                    .filter(|&i| i < form.len() && selected < form.len());
                let enabled = to.is_some()
                    && self.lib.songs[song_idx].forms.get(form_ix) == Some(&self.form_buf);
                if ui
                    .add_enabled(enabled, egui::Button::new(name).min_size(vec2(56., 26.)))
                    .on_hover_text("Move this section in the order (Ctrl+Z to undo)")
                    .clicked()
                    && let Some(to) = to
                {
                    let mut order: Vec<_> = self.form_buf.split_whitespace().collect();
                    if order.len() == form.len() {
                        order.swap(selected, to);
                        let before = self.lib.songs[song_idx].clone();
                        match editor::set_form(
                            &mut self.lib.songs[song_idx],
                            form_ix,
                            &order.join(" "),
                        ) {
                            Ok(()) => {
                                self.history.push(before);
                                self.commit_song_edit(song_idx);
                                self.interaction.order_pos = Some(to);
                                self.follow = false;
                                self.browse = Some(shown);
                                self.set_status(
                                    format!("Moved section to position {}", to + 1),
                                    PHOSPHOR,
                                );
                            }
                            Err(err) => {
                                self.set_status(format!("Cannot change order. {err}"), RED_LED)
                            }
                        }
                    }
                }
            }
        });
        let list_h = (ui.available_height() - 4.0).max(42.0);
        let (wr, _) = ui.allocate_exact_size(vec2(ui.available_width(), list_h), Sense::hover());
        theme::surface(ui.painter(), wr, WELL);
        let inner = wr.shrink(3.0);
        let mut click_order: Option<(usize, usize, bool)> = None;
        ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
            ScrollArea::vertical()
                .id_salt("order-list")
                .max_height(inner.height())
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for (pos, &sec_i) in form.iter().enumerate() {
                        let sec_name = self.songs[song_idx]
                            .sections
                            .get(sec_i)
                            .map(|s| s.name.as_str())
                            .unwrap_or("-");
                        let bars = self.songs[song_idx]
                            .sections
                            .get(sec_i)
                            .map(|s| s.bars)
                            .unwrap_or(0);
                        let here = snap.is_some_and(|s| s.form_pos == pos);
                        let looking = selected == pos;
                        let resp = song_row(
                            ui,
                            &format!("{pos:02}    {sec_name}"),
                            &format!("{bars} {}", if bars == 1 { "bar" } else { "bars" }),
                            here || looking,
                            here,
                        );
                        if resp
                            .clone()
                            .on_hover_text("Select a section. Double-click to play it on repeat.")
                            .double_clicked()
                        {
                            click_order = Some((pos, sec_i, true));
                        } else if resp.clicked() {
                            click_order = Some((pos, sec_i, false));
                        }
                    }
                });
        });

        if let Some((pos, sec_i, dbl)) = click_order {
            self.interaction.order_pos = Some(pos);
            if v.playing && snap.is_some() {
                self.with_engine(|e| e.seek(pos, 0));
                if dbl {
                    self.repeat_part();
                }

                self.follow = true;
                self.browse = None;
            } else if dbl {
                self.follow = true;
                self.browse = None;
                self.start_at(pos, 0);
                self.repeat_part();
            } else {
                self.browse = Some(sec_i);
                self.follow = false;
                self.cursor_row = 0;
            }
        }
    }
    pub(super) fn pattern_view(&mut self, ui: &mut Ui, v: &View) {
        let song_i = self.selected;
        let sec_i = self.shown_section(v);
        let Some(sec_name) = self.songs[song_i]
            .sections
            .get(sec_i)
            .map(|s| s.name.clone())
        else {
            ui.label("This song has no sections.");
            return;
        };
        let rows = (self.songs[song_i].sections[sec_i].bars
            * self.songs[song_i].sections[sec_i].bar.max(1)) as usize;
        let n_tracks = self.songs[song_i].tracks.len();
        self.cursor_row = self.cursor_row.min(rows.saturating_sub(1));
        self.cursor_track = self.cursor_track.min(n_tracks.saturating_sub(1));

        let live = v.snap.as_ref().filter(|s| s.song == song_i && v.playing);
        let play_row = live
            .filter(|s| s.section == sec_i)
            .map(|s| s.step as usize)
            .filter(|r| *r < rows);

        // Section & Chords toolbar
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(format!("Section {sec_name}"))
                    .monospace()
                    .size(FONT)
                    .color(PHOSPHOR),
            );
            let cur_bars = self.songs[song_i].sections[sec_i].bars;
            if theme::tracker_button_sm(ui, "-", false, STEEL)
                .on_hover_text("Shorten this section by one bar (Ctrl+Z to undo)")
                .clicked()
                && cur_bars > 1
            {
                let before = self.lib.songs[song_i].clone();
                if editor::resize_section_bars(&mut self.lib.songs[song_i], &sec_name, cur_bars - 1)
                    .is_ok()
                {
                    self.history.push(before);
                    self.commit_song_edit(song_i);
                }
            }
            ui.label(
                RichText::new(format!("{cur_bars} bars"))
                    .monospace()
                    .size(FONT)
                    .color(AMBER),
            );
            if theme::tracker_button_sm(ui, "+", false, STEEL)
                .on_hover_text("Add a bar to this section")
                .clicked()
                && cur_bars < 32
            {
                let before = self.lib.songs[song_i].clone();
                if editor::resize_section_bars(&mut self.lib.songs[song_i], &sec_name, cur_bars + 1)
                    .is_ok()
                {
                    self.history.push(before);
                    self.commit_song_edit(song_i);
                }
            }

            ui.add_space(4.0);
            ui.label(RichText::new("Chords").monospace().size(FONT_SM).color(DIM));
            if self.chords_buf_key != (song_i, sec_i) {
                self.chords_buf = self.songs[song_i].sections[sec_i].chords_text.clone();
                self.chords_buf_key = (song_i, sec_i);
            }
            let c_resp = ui.add(
                TextEdit::singleline(&mut self.chords_buf)
                    .id(egui::Id::new("chord-field"))
                    .desired_width(132.0)
                    .text_color(CYAN),
            );

            let enter = c_resp
                .on_hover_text("One chord per bar. Press Enter to apply (Ctrl+2 to focus).")
                .lost_focus()
                && ui.input(|i| i.key_pressed(Key::Enter));
            let mut chord = None;
            ui.menu_button("Pick chord", |ui| {
                let sec = &self.songs[song_i].sections[sec_i];
                let bar = self.cursor_row / sec.bar.max(1) as usize;
                ui.label(format!("Replace chord in bar {}", bar + 1));
                for degree in 1..=7 {
                    let code = degree.to_string();
                    if let Ok(notes) = crate::pattern::chords(&code, sec.mode)
                        && let Some(first) = notes.first()
                    {
                        let name = view::chord_name(sec.tonic, *first, sec.mode);
                        if ui.button(format!("{name}  ({degree})")).clicked() {
                            let mut chords =
                                crate::pattern::expand(&self.chords_buf).unwrap_or_default();
                            if let Some(slot) = chords.get_mut(bar) {
                                *slot = &code;
                                chord = Some(chords.join(" "));
                            }
                            ui.close();
                        }
                    }
                }
            });
            let apply = chord.is_some();
            if let Some(s) = chord {
                self.chords_buf = s;
            }
            if theme::tracker_button_sm(ui, "Apply", false, CYAN)
                .on_hover_text("Apply these chords (Enter)")
                .clicked()
                || enter
                || apply
            {
                let before = self.lib.songs[song_i].clone();
                match editor::set_section_chords(
                    &mut self.lib.songs[song_i],
                    &sec_name,
                    &self.chords_buf,
                ) {
                    Ok(()) => {
                        self.history.push(before);
                        self.commit_song_edit(song_i);
                        self.set_status(format!("Chords updated: {}", self.chords_buf), PHOSPHOR);
                    }
                    Err(e) => {
                        self.set_status(
                            format!("Cannot set chords. {e}. Use one chord per bar."),
                            RED_LED,
                        );
                    }
                }
            }

            if theme::tracker_button_sm(ui, "Undo", self.history.can_undo(), STEEL).clicked()
                && let Some(prev) = self.history.undo(self.lib.songs[song_i].clone())
            {
                self.lib.songs[song_i] = prev;
                self.commit_song_edit(song_i);
            }
            if theme::tracker_button_sm(ui, "Redo", self.history.can_redo(), STEEL).clicked()
                && let Some(next) = self.history.redo(self.lib.songs[song_i].clone())
            {
                self.lib.songs[song_i] = next;
                self.commit_song_edit(song_i);
            }
            if theme::tracker_button_sm(
                ui,
                &format!(
                    "Move {} row{}",
                    self.edit_step,
                    if self.edit_step == 1 { "" } else { "s" }
                ),
                false,
                AMBER,
            )
            .on_hover_text("Rows to advance after each note")
            .clicked()
            {
                self.edit_step = match self.edit_step {
                    0 => 1,
                    1 => 2,
                    2 => 4,
                    _ => 0,
                };
            }
            if theme::tracker_button_sm(ui, "Edit", self.edit_mode, RED_LED)
                .on_hover_text("Enter notes with the keyboard (Tab)")
                .clicked()
            {
                self.edit_mode = !self.edit_mode;
                if self.edit_mode {
                    self.follow = false;
                    self.browse = Some(sec_i);
                }
            }
            if theme::tracker_button_sm(
                ui,
                if self.raw_view {
                    "Show notes"
                } else {
                    "Show codes"
                },
                self.raw_view,
                CYAN,
            )
            .clicked()
            {
                self.raw_view = !self.raw_view;
            }
            if theme::tracker_button_sm(ui, "Hex rows", self.interaction.hex, CYAN)
                .on_hover_text("Use hexadecimal row numbers instead of decimal")
                .clicked()
            {
                self.interaction.hex = !self.interaction.hex;
            }
        });

        // Quick Cell & Effect Editor bar (always accessible when editing or inspecting a cell)
        self.clamp_track(song_i, sec_i);
        let cur_track_name = self.songs[song_i]
            .tracks
            .get(self.cursor_track)
            .map(|t| t.name.clone())
            .unwrap_or_default();
        let cur_alt = live
            .and_then(|s| {
                s.choice
                    .get(sec_i)
                    .and_then(|c| c.get(self.cursor_track))
                    .copied()
            })
            .unwrap_or(0);
        let key = (song_i, sec_i, self.cursor_track, self.cursor_row, cur_alt);
        if self.cell_buf_key != key {
            let toks = editor::expanded_tokens(
                &self.lib.songs[song_i],
                &sec_name,
                &cur_track_name,
                cur_alt,
            );
            self.cell_buf = toks
                .get(self.cursor_row)
                .cloned()
                .unwrap_or_else(|| ".".into());
            self.cell_buf_key = key;
        }

        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(format!(
                    "Row {}    Track {:02}   {}",
                    self.row_text(self.cursor_row),
                    self.cursor_track + 1,
                    cur_track_name
                ))
                .monospace()
                .size(FONT_SM)
                .color(if self.edit_mode { RED_LED } else { AMBER }),
            );
            let t_resp = ui.add(
                TextEdit::singleline(&mut self.cell_buf)
                    .id(egui::Id::new("note-field"))
                    .desired_width(92.0)
                    .text_color(AMBER_HOT),
            );

            let enter = t_resp
                .on_hover_text(
                    "Enter a note or effect, or choose one from the list (Ctrl+1 to focus)",
                )
                .lost_focus()
                && ui.input(|i| i.key_pressed(Key::Enter));
            let mut choice = None;
            ui.menu_button("Pick note", |ui| {
                let song = &self.songs[song_i];
                let sec = &song.sections[sec_i];
                if let Some(track) = song.tracks.get(self.cursor_track) {
                    if matches!(
                        track.kind,
                        TrackKind::Drum | TrackKind::Chord | TrackKind::Drift
                    ) {
                        for (label, code) in
                            [("Normal hit", "x"), ("Loud hit", "X"), ("Soft hit", "o")]
                        {
                            if ui.button(label).clicked() {
                                choice = Some(code.to_string());
                                ui.close();
                            }
                        }
                    } else {
                        ui.horizontal(|ui| {
                            ui.label("Octave");
                            ui.add(egui::DragValue::new(&mut self.edit_octave).range(1..=6));
                        });
                        egui::Grid::new("pitches").num_columns(3).show(ui, |ui| {
                            for k in 0..12 {
                                let midi = 12 * (self.edit_octave + 1) + k;
                                if ui.button(view::note_name(midi)).clicked() {
                                    choice = Some(view::midi_to_token(
                                        midi,
                                        song,
                                        sec,
                                        self.cursor_track,
                                        self.cursor_row as u32,
                                    ));
                                    ui.close();
                                }
                                if k % 3 == 2 {
                                    ui.end_row();
                                }
                            }
                        });
                    }
                }
                for (label, code) in [("Rest (silence)", "."), ("Hold previous note", "-")] {
                    if ui.button(label).clicked() {
                        choice = Some(code.to_string());
                        ui.close();
                    }
                }
            });
            let apply = choice.is_some();
            if let Some(s) = choice {
                self.cell_buf = editor::replace_pitch(&self.cell_buf, &s);
            }
            if theme::tracker_button_sm(ui, "Apply", false, CYAN)
                .on_hover_text("Apply this cell (Enter)")
                .clicked()
                || enter
                || apply
            {
                let before = self.lib.songs[song_i].clone();
                match editor::set_cell(
                    &mut self.lib.songs[song_i],
                    &sec_name,
                    &cur_track_name,
                    cur_alt,
                    self.cursor_row,
                    &self.cell_buf,
                ) {
                    Ok(()) => {
                        self.history.push(before);
                        self.commit_song_edit(song_i);
                        self.set_status(
                            format!(
                                "Set [{} {cur_track_name}] = {}",
                                self.row_text(self.cursor_row),
                                self.cell_buf
                            ),
                            PHOSPHOR,
                        );
                    }
                    Err(e) => {
                        self.set_status(format!("Cannot set note. {e} Try Pick note."), RED_LED);
                    }
                }
            }
            // Quick effect buttons: articulation/dynamics on sampled tracks, classic FX on synth/chip.
            let cur_is_sampled = self.songs[song_i]
                .tracks
                .get(self.cursor_track)
                .and_then(|t| t.insts.first())
                .and_then(|&ii| self.lib.instruments.get(ii))
                .is_some_and(|i| i.voice == VoiceKind::Sample);
            let quick_fx: &[(&str, &str)] = if cur_is_sampled {
                &[
                    ("Sustained", "@sus"),
                    ("Connected", "@leg"),
                    ("Bouncing bow", "@spic"),
                    ("Short", "@stac"),
                    ("Plucked", "@pizz"),
                    ("Tremolo", "@trem"),
                    ("Accented", "@marc"),
                    ("Roll", "@roll"),
                    ("Quiet", "e2"),
                    ("Medium", "e5"),
                    ("Loud", "e7"),
                    ("Clear", ""),
                ]
            } else {
                &[
                    ("Arpeggio", "k24"),
                    ("Major arpeggio", "a47"),
                    ("Glide", "p"),
                    ("Legato", "l"),
                    ("Dynamics", "e6"),
                    ("Staccato", "g3"),
                    ("Vibrato", "v46"),
                    ("Bend up", "u2"),
                    ("Swell", "s2"),
                    ("Fade", "f2"),
                    ("Retrigger", "r2"),
                    ("Clear", ""),
                ]
            };
            ui.menu_button("Effects", |ui| {
                for &(lbl, fx) in quick_fx {
                    if theme::tracker_button_sm(
                        ui,
                        lbl,
                        false,
                        if fx.is_empty() {
                            DIM
                        } else if cur_is_sampled && fx.starts_with('@') {
                            PHOSPHOR
                        } else {
                            MAGENTA
                        },
                    )
                    .clicked()
                    {
                        ui.close();
                        let before = self.lib.songs[song_i].clone();
                        match editor::set_cell_fx(
                            &mut self.lib.songs[song_i],
                            &sec_name,
                            &cur_track_name,
                            cur_alt,
                            self.cursor_row,
                            fx,
                        ) {
                            Ok(()) => {
                                self.history.push(before);
                                self.commit_song_edit(song_i);
                            }
                            Err(e) => self.set_status(format!("Cannot apply effect. {e}"), RED_LED),
                        }
                    }
                }
            });
        });

        // Orchestral / large-track filter bar (hide silent tracks or focus one choir bus).
        let orchestral_like =
            self.songs[song_i].hall.is_some() || self.songs[song_i].stage.is_some() || n_tracks > 8;
        let old_filter = self.track_filter;
        if orchestral_like {
            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!(
                        "View {}/{n_tracks}",
                        self.visible_tracks(song_i, sec_i).len()
                    ))
                    .monospace()
                    .size(FONT_SM)
                    .color(DIM),
                );
                if theme::tracker_button_sm(ui, "All", self.track_filter == TrackFilter::All, CYAN)
                    .clicked()
                {
                    self.track_filter = TrackFilter::All;
                }
                if theme::tracker_button_sm(
                    ui,
                    "Active",
                    self.track_filter == TrackFilter::Active,
                    PHOSPHOR,
                )
                .clicked()
                {
                    self.track_filter = TrackFilter::Active;
                }
                for (b, lbl) in BUS_SHORT.iter().enumerate() {
                    let has_bus = self.songs[song_i].tracks.iter().any(|t| t.bus == b);
                    if !has_bus {
                        continue;
                    }
                    if theme::tracker_button_sm(
                        ui,
                        lbl,
                        self.track_filter == TrackFilter::Bus(b),
                        bus_color(b),
                    )
                    .clicked()
                    {
                        self.track_filter = TrackFilter::Bus(b);
                    }
                }
                if self.songs[song_i].hall.is_some() {
                    let badge = if v.fallback {
                        "Orchestra samples missing"
                    } else {
                        "Sampled hall"
                    };
                    ui.label(
                        RichText::new(badge)
                            .monospace()
                            .size(FONT_SM)
                            .color(if v.fallback { AMBER } else { PHOSPHOR }),
                    )
                    .on_hover_text(
                        "Without the orchestra sample pack, RT uses synthesized sounds.",
                    );
                }
            });
        }
        if self.track_filter != old_filter {
            self.clamp_track(song_i, sec_i);
            self.interaction.column_reveal = true;
        }
        let vis_tracks = self.visible_tracks(song_i, sec_i);
        ui.add_space(4.);

        // Pattern Grid Well
        let avail_h = ui.available_height().max(80.0);
        let usable = (ui.available_width() - GUTTER_W - CHORD_W - 2.).max(COL_W);
        let col_w = usable / (usable / COL_W).floor();
        let total_w = GUTTER_W + CHORD_W + vis_tracks.len() as f32 * col_w;
        let mut mute_toggle: Option<usize> = None;
        let mut solo_toggle: Option<usize> = None;
        let mut click_cell: Option<(usize, usize, bool)> = None;
        let mut jump_to_row: Option<u32> = None;

        ScrollArea::horizontal()
            .id_salt("pat-x")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_min_size(vec2(total_w, avail_h));
                // Channel headers
                let (h_rect, h_resp) =
                    ui.allocate_exact_size(vec2(total_w, HEAD_H), Sense::click());
                if self.interaction.column_reveal
                    && let Some(col) = vis_tracks.iter().position(|&t| t == self.cursor_track)
                {
                    ui.scroll_to_rect(
                        Rect::from_min_size(
                            pos2(
                                h_rect.left() + GUTTER_W + CHORD_W + col as f32 * col_w,
                                h_rect.top(),
                            ),
                            vec2(col_w, HEAD_H),
                        ),
                        Some(Align::Center),
                    );
                    self.interaction.column_reveal = false;
                }
                if let Some(p) = h_resp.hover_pos() {
                    let x = p.x - h_rect.left() - GUTTER_W - CHORD_W;
                    if x >= 0.
                        && let Some(&track) = vis_tracks.get((x / col_w) as usize)
                    {
                        let tr = &self.songs[song_i].tracks[track];
                        let inst = live
                            .and_then(|s| s.inst.get(track))
                            .or_else(|| tr.insts.first())
                            .and_then(|&i| self.inst_names.get(i))
                            .map_or("", String::as_str);
                        h_resp.clone().on_hover_text(format!(
                            "{} · {inst}\nClick to select. M mutes, S solos.",
                            tr.name
                        ));
                    }
                }

                self.paint_channel_headers(
                    ui,
                    h_rect,
                    &h_resp,
                    song_i,
                    sec_i,
                    &vis_tracks,
                    live,
                    &mut mute_toggle,
                    &mut solo_toggle,
                );

                // Rows scroll area with viewport culling
                let grid_h = ((avail_h - HEAD_H - 10.) / ROW_H).floor().max(2.) * ROW_H;
                ScrollArea::vertical()
                    .id_salt("pat-y")
                    .max_height(grid_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let (rect, resp) = ui.allocate_exact_size(
                            vec2(total_w, rows as f32 * ROW_H),
                            Sense::click(),
                        );
                        if let Some(pos) = resp.interact_pointer_pos() {
                            let row = ((pos.y - rect.top()) / ROW_H).floor() as isize;
                            if row >= 0 && (row as usize) < rows {
                                let row = row as usize;
                                let rx = pos.x - rect.left();
                                if rx < GUTTER_W + CHORD_W {
                                    if resp.clicked() || resp.double_clicked() {
                                        jump_to_row = Some(row as u32);
                                    }
                                } else {
                                    let col_i =
                                        ((rx - GUTTER_W - CHORD_W) / col_w).floor() as usize;
                                    if let Some(&ti) = vis_tracks.get(col_i) {
                                        if resp.double_clicked() {
                                            click_cell = Some((row, ti, true));
                                        } else if resp.clicked() {
                                            click_cell = Some((row, ti, false));
                                        }
                                    }
                                }
                            }
                        }
                        resp.on_hover_text(
                            "Click a cell to select it. Double-click to play from here.",
                        );
                        let reveal = std::mem::take(&mut self.interaction.row_reveal);
                        if reveal {
                            let y = rect.top() + self.cursor_row as f32 * ROW_H;
                            ui.scroll_to_rect(
                                Rect::from_min_size(
                                    pos2(ui.clip_rect().center().x - 1., y),
                                    vec2(2., ROW_H),
                                ),
                                None,
                            );
                        }
                        self.paint_pattern_rows(
                            ui,
                            rect,
                            song_i,
                            sec_i,
                            &vis_tracks,
                            rows,
                            if reveal { None } else { play_row },
                            live,
                        );
                    });
            });

        if let Some(ti) = mute_toggle {
            self.toggle_track(v, ti, false);
        }
        if let Some(ti) = solo_toggle {
            self.toggle_track(v, ti, true);
        }
        if let Some(row) = jump_to_row {
            let fpos = self.order_pos_for_section(v, sec_i);
            self.cursor_row = row as usize;
            if v.playing && live.is_some() {
                self.with_engine(|e| e.seek(fpos, row));
            } else {
                self.start_at(fpos, row);
            }
        }
        if let Some((row, ti, dbl)) = click_cell {
            self.cursor_row = row;
            self.cursor_track = ti;
            if dbl {
                let fpos = self.order_pos_for_section(v, sec_i);
                if v.playing && live.is_some() {
                    self.with_engine(|e| e.seek(fpos, row as u32));
                } else {
                    self.start_at(fpos, row as u32);
                }
            } else {
                // Audition the track's instrument briefly when selecting a track cell while stopped.
                if !v.playing {
                    let inst_i = self.songs[song_i].tracks[ti]
                        .insts
                        .first()
                        .copied()
                        .unwrap_or(0);
                    let oct = self.songs[song_i].tracks[ti].octave;
                    let midi = 12 * (oct + 1) + self.songs[song_i].tonic;
                    self.audition(inst_i, midi, 0.7, 160.0);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_channel_headers(
        &mut self,
        ui: &Ui,
        rect: Rect,
        resp: &egui::Response,
        song_i: usize,
        sec_i: usize,
        vis_tracks: &[usize],
        snap: Option<&Snap>,
        mute_toggle: &mut Option<usize>,
        solo_toggle: &mut Option<usize>,
    ) {
        let song = &self.songs[song_i];
        let sec = &song.sections[sec_i];
        let p = ui.painter();
        let col_w = (rect.width() - GUTTER_W - CHORD_W) / vis_tracks.len().max(1) as f32;
        theme::surface(p, rect, PANEL_HI);

        // Gutter & Chord column titles
        p.text(
            pos2(rect.left() + 6.0, rect.center().y),
            Align2::LEFT_CENTER,
            "Row",
            FontId::monospace(FONT_SM),
            DIM,
        );
        p.line_segment(
            [
                pos2(rect.left() + GUTTER_W, rect.top()),
                pos2(rect.left() + GUTTER_W, rect.bottom()),
            ],
            Stroke::new(1.0, RULE),
        );
        p.text(
            pos2(rect.left() + GUTTER_W + 6.0, rect.center().y),
            Align2::LEFT_CENTER,
            "Chord",
            FontId::monospace(FONT_SM),
            PHOSPHOR,
        );

        let clicked_pos = if resp.clicked() {
            resp.interact_pointer_pos()
        } else {
            None
        };
        let rclicked_pos = if resp.secondary_clicked() {
            resp.interact_pointer_pos()
        } else {
            None
        };
        let show_bus = song.hall.is_some() || song.stage.is_some();

        for (col_i, &i) in vis_tracks.iter().enumerate() {
            let tr = &song.tracks[i];
            let x = rect.left() + GUTTER_W + CHORD_W + col_i as f32 * col_w;
            if x > ui.clip_rect().right() - 4. {
                continue;
            }
            let col_r = Rect::from_min_size(pos2(x, rect.top()), vec2(col_w, HEAD_H));
            let muted = self.switch_on(snap, i, false);
            let solo = self.switch_on(snap, i, true);
            let pk = snap
                .and_then(|s| s.track_peaks.get(i).copied())
                .unwrap_or(0.0);
            let flash = snap
                .and_then(|s| s.track_flash.get(i).copied())
                .unwrap_or(0.0);

            if i == self.cursor_track {
                p.rect_filled(
                    col_r.shrink(1.0),
                    0.0,
                    Color32::from_rgba_unmultiplied(44, 66, 118, 120),
                );
            }
            if show_bus {
                p.rect_filled(
                    Rect::from_min_size(pos2(x + 1.0, rect.top() + 1.0), vec2(3.0, HEAD_H - 2.0)),
                    0.0,
                    bus_color(tr.bus),
                );
            }
            if flash > 0.05 && !muted {
                p.rect_filled(
                    Rect::from_min_size(pos2(x + 1.0, rect.top() + 1.0), vec2(col_w - 2.0, 2.0)),
                    0.0,
                    Color32::from_rgba_unmultiplied(68, 255, 138, (flash * 220.0) as u8),
                );
            }
            p.line_segment(
                [pos2(x, rect.top()), pos2(x, rect.bottom())],
                Stroke::new(1.0, RULE),
            );

            // Mute [M] and Solo [S] micro LED buttons in top-right of channel header
            let m_rect =
                Rect::from_min_size(pos2(x + col_w - 38.0, rect.top() + 3.0), vec2(16.0, 16.0));
            let s_rect =
                Rect::from_min_size(pos2(x + col_w - 20.0, rect.top() + 3.0), vec2(16.0, 16.0));

            if let Some(pos) = clicked_pos {
                if m_rect.contains(pos) {
                    *mute_toggle = Some(i);
                } else if s_rect.contains(pos) {
                    *solo_toggle = Some(i);
                } else if col_r.contains(pos) {
                    self.cursor_track = i;
                }
            }
            if let Some(pos) = rclicked_pos
                && col_r.contains(pos)
            {
                *solo_toggle = Some(i);
            }

            // Track number + name
            let name_clip =
                Rect::from_min_size(pos2(x + 4.0, rect.top() + 2.0), vec2(col_w - 44.0, 18.0));
            let title_col = if muted {
                RED_LED
            } else if solo {
                AMBER_HOT
            } else {
                CYAN
            };
            let name_txt = theme::fit_text(
                ui,
                &format!("{:02} {}", i + 1, picker::track(&tr.name)),
                FONT_SM,
                (name_clip.width() - 2.0).max(8.0),
            );
            p.with_clip_rect(name_clip).text(
                pos2(x + 5.0, rect.top() + 11.0),
                Align2::LEFT_CENTER,
                name_txt,
                FontId::monospace(FONT_SM),
                title_col,
            );

            // Draw M & S buttons
            theme::surface(
                p,
                m_rect,
                if muted {
                    Color32::from_rgb(120, 22, 42)
                } else {
                    Color32::from_rgb(18, 24, 44)
                },
            );
            p.text(
                m_rect.center(),
                Align2::CENTER_CENTER,
                "M",
                FontId::monospace(12.0),
                if muted { AMBER_HOT } else { DIM },
            );

            theme::surface(
                p,
                s_rect,
                if solo {
                    Color32::from_rgb(120, 82, 16)
                } else {
                    Color32::from_rgb(18, 24, 44)
                },
            );
            p.text(
                s_rect.center(),
                Align2::CENTER_CENTER,
                "S",
                FontId::monospace(12.0),
                if solo { AMBER_HOT } else { DIM },
            );

            // Instrument name + Alt badge
            let inst_i = snap
                .and_then(|s| s.inst.get(i).copied())
                .or_else(|| tr.insts.first().copied())
                .unwrap_or(0);
            let inst_lbl = self
                .inst_names
                .get(inst_i)
                .map(String::as_str)
                .unwrap_or("-");
            let inst_lbl = picker::instrument(inst_lbl);
            let alts = sec.tokens.get(i).map(Vec::len).unwrap_or(0);
            let alt = snap
                .and_then(|s| s.choice.get(sec_i).and_then(|c| c.get(i)).copied())
                .unwrap_or(0);
            let sub_txt = if alts > 1 {
                format!("{inst_lbl} {}/{}", alt.min(alts - 1) + 1, alts)
            } else {
                inst_lbl.to_string()
            };
            let inst_clip =
                Rect::from_min_size(pos2(x + 4.0, rect.top() + 19.0), vec2(col_w - 8.0, 15.0));
            let fitted_sub =
                theme::fit_text(ui, &sub_txt, 11.0, (inst_clip.width() - 2.0).max(8.0));
            p.with_clip_rect(inst_clip).text(
                pos2(x + 5.0, rect.top() + 26.0),
                Align2::LEFT_CENTER,
                fitted_sub,
                FontId::monospace(11.0),
                if muted { FAINT } else { STEEL },
            );

            // Live horizontal per-channel VU bar
            let vu_r =
                Rect::from_min_size(pos2(x + 4.0, rect.bottom() - 8.0), vec2(col_w - 8.0, 5.0));
            theme::paint_channel_vu(p, vu_r, pk, muted);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_pattern_rows(
        &self,
        ui: &mut Ui,
        rect: Rect,
        song_i: usize,
        sec_i: usize,
        vis_tracks: &[usize],
        rows: usize,
        play_row: Option<usize>,
        snap: Option<&Snap>,
    ) {
        let song = &self.songs[song_i];
        let sec = &song.sections[sec_i];
        let bar = sec.bar.max(1) as usize;
        let beat = if bar >= 12 { 4 } else { 2 };

        if let Some(row) = play_row.filter(|_| self.follow) {
            let y = rect.top() + row as f32 * ROW_H;
            ui.scroll_to_rect(
                Rect::from_min_size(pos2(ui.clip_rect().center().x - 5., y), vec2(10.0, ROW_H)),
                Some(Align::Center),
            );
        }

        // Viewport culling: only paint visible rows!
        let clip = ui.clip_rect();
        let first_row = (((clip.top() - rect.top()) / ROW_H).floor().max(0.0) as usize).min(rows);
        let last_row = (((clip.bottom() - rect.top()) / ROW_H).ceil().max(0.0) as usize).min(rows);

        let p = ui.painter();
        let col_w = (rect.width() - GUTTER_W - CHORD_W) / vis_tracks.len().max(1) as f32;
        let cols = vis_tracks.len();

        for row in first_row..last_row {
            let y = rect.top() + row as f32 * ROW_H;
            let row_rect = Rect::from_min_size(pos2(rect.left(), y), vec2(rect.width(), ROW_H));
            if y < clip.top() - 1. || y + ROW_H > clip.bottom() + 1. {
                continue;
            }
            let is_play = play_row == Some(row);
            let is_cursor_row = row == self.cursor_row;

            let bg = if is_play {
                PLAY_ROW
            } else if self.edit_mode && is_cursor_row {
                EDIT_ROW
            } else if row.is_multiple_of(bar) {
                BEAT_TINT
            } else if (row / bar).is_multiple_of(2) {
                BAR_A
            } else {
                BAR_B
            };
            p.rect_filled(row_rect, 0.0, bg);

            if is_play {
                // Bright phosphor playhead hairline
                p.line_segment(
                    [row_rect.left_top(), row_rect.right_top()],
                    Stroke::new(1.0, PHOSPHOR),
                );
            } else if row.is_multiple_of(bar) {
                p.line_segment(
                    [row_rect.left_top(), row_rect.right_top()],
                    Stroke::new(1.0, RULE_BAR),
                );
            }

            // Vertical column rules
            let x_g = (rect.left() + GUTTER_W).round();
            p.line_segment(
                [pos2(x_g, row_rect.top()), pos2(x_g, row_rect.bottom())],
                Stroke::new(1.0, RULE),
            );
            for i in 0..=cols {
                let x = (rect.left() + GUTTER_W + CHORD_W + i as f32 * col_w).round();
                p.line_segment(
                    [pos2(x, row_rect.top()), pos2(x, row_rect.bottom())],
                    Stroke::new(1.0, RULE),
                );
            }

            let label = self.row_text(row);

            let num_col = if is_play {
                PHOSPHOR
            } else if is_cursor_row {
                AMBER_HOT
            } else if row.is_multiple_of(bar) {
                CYAN
            } else if row.is_multiple_of(beat) {
                STEEL
            } else {
                DIM
            };
            let g_clip =
                Rect::from_min_size(pos2(row_rect.left() + 2.0, y), vec2(GUTTER_W - 4.0, ROW_H));
            p.with_clip_rect(g_clip).text(
                pos2(row_rect.left() + 6.0, row_rect.center().y),
                Align2::LEFT_CENTER,
                label,
                FontId::monospace(FONT),
                num_col,
            );

            // Chord column (shown at bar starts and mid-bar chord changes)
            if let Some(ch_lbl) = view::chord_label_at(song, sec, row as u32) {
                let c_clip = Rect::from_min_size(
                    pos2(rect.left() + GUTTER_W + 2.0, y),
                    vec2(CHORD_W - 4.0, ROW_H),
                );
                p.with_clip_rect(c_clip).text(
                    pos2(rect.left() + GUTTER_W + 5.0, row_rect.center().y),
                    Align2::LEFT_CENTER,
                    ch_lbl,
                    FontId::monospace(FONT_SM),
                    if is_play { AMBER_HOT } else { PHOSPHOR },
                );
            }

            // Track cells (Note + Effect column!)
            for (col_i, &ti) in vis_tracks.iter().enumerate() {
                let tr = &song.tracks[ti];
                let x = rect.left() + GUTTER_W + CHORD_W + col_i as f32 * col_w;
                if x > clip.right() - 4. {
                    continue;
                }
                let cell_rect = Rect::from_min_size(pos2(x, y), vec2(col_w, ROW_H));
                if is_cursor_row && ti == self.cursor_track {
                    p.rect_filled(cell_rect.shrink(1.0), 0.0, CURSOR_CELL);
                    p.rect_stroke(
                        cell_rect.shrink(0.5),
                        0.0,
                        Stroke::new(1.0, if self.edit_mode { RED_LED } else { AMBER }),
                        egui::StrokeKind::Inside,
                    );
                }
                let muted = self.switch_on(snap, ti, false);
                let alt = snap
                    .and_then(|s| s.choice.get(sec_i).and_then(|c| c.get(ti)).copied())
                    .unwrap_or(0);
                let inst_i = snap
                    .and_then(|s| s.inst.get(ti).copied())
                    .or_else(|| tr.insts.first().copied())
                    .unwrap_or(0);
                let hz = self.hz.get(inst_i).copied().unwrap_or(60.0);
                let cell = view::cell(song, sec, ti, row as u32, alt, hz);

                let note_col = if muted { FAINT } else { cell_color(cell.kind) };
                if self.raw_view {
                    let clip_r = Rect::from_min_size(pos2(x + 4.0, y), vec2(col_w - 8.0, ROW_H));
                    p.with_clip_rect(clip_r).text(
                        pos2(x + 5.0, row_rect.center().y),
                        Align2::LEFT_CENTER,
                        &cell.raw,
                        FontId::monospace(FONT),
                        note_col,
                    );
                } else {
                    // Left sub-column: Note / Chord / Hold / Rest
                    let note_clip = Rect::from_min_size(pos2(x + 4.0, y), vec2(68.0, ROW_H));
                    p.with_clip_rect(note_clip).text(
                        pos2(x + 5.0, row_rect.center().y),
                        Align2::LEFT_CENTER,
                        &cell.text,
                        FontId::monospace(FONT),
                        note_col,
                    );
                    // Right sub-column: Effect column (`k24`, `v46`, `r2` or faint `---`)
                    let fx_clip = Rect::from_min_size(pos2(x + 74.0, y), vec2(col_w - 78.0, ROW_H));
                    let (fx_str, fx_col) = if cell.fx.is_empty() {
                        ("---", FAINT)
                    } else {
                        (cell.fx.as_str(), if muted { DIM } else { MAGENTA })
                    };
                    p.with_clip_rect(fx_clip).text(
                        pos2(x + 76.0, row_rect.center().y),
                        Align2::LEFT_CENTER,
                        fx_str,
                        FontId::monospace(FONT_SM),
                        fx_col,
                    );
                }
            }
        }
    }
}
