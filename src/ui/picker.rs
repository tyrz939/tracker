//! Search, preview and assign sounds from either side of the mixer.
use super::*;
#[derive(Default)]
pub(super) struct Picker {
    pub track: usize,
    pub search: String,
    pub focus_name: bool,
}
pub(super) fn track(raw: &str) -> String {
    match raw.to_ascii_lowercase().as_str() {
        "fl" | "flt" => "Flute",
        "vln1" | "vn1" => "Violins 1",
        "vln2" | "vn2" => "Violins 2",
        "vln" => "Violins",
        "vla" | "va" => "Violas",
        "vc" => "Cello",
        "cb" => "Double bass",
        "ob" => "Oboe",
        "cl" => "Clarinet",
        "bn" | "bsn" => "Bassoon",
        "hn" | "hns" => "Horns",
        "tpt" | "tp" => "Trumpet",
        "tbn" | "tb" => "Trombone",
        "timp" => "Timpani",
        "picc" => "Piccolo",
        "perc" => "Percussion",
        "gc" => "Bass drum",
        "cym" => "Cymbals",
        "glock" => "Glockenspiel",
        "hp" => "Harp",
        "pno" => "Piano",
        "str" => "Strings",
        _ => return player::title(raw),
    }
    .into()
}
pub(super) fn instrument(raw: &str) -> String {
    track(
        raw.strip_prefix("o2_")
            .or_else(|| raw.strip_prefix("o2-"))
            .unwrap_or(raw),
    )
}
impl App {
    pub(super) fn assign_instrument(&mut self, t: usize, i: usize) {
        let s = self.selected;
        let name = &self.inst_names[i];
        if self.lib.songs[s].tracks[t].inst == *name {
            return;
        }
        let msg = format!(
            "{} now uses {}",
            track(&self.lib.songs[s].tracks[t].name),
            instrument(name)
        );
        self.history.push(self.lib.songs[s].clone());
        self.lib.songs[s].tracks[t].inst = name.clone();
        self.commit_song_edit(s);
        self.set_status(msg, PHOSPHOR);
    }
    pub(super) fn tools_dialog(&mut self, ui: &mut Ui, dialog: Dialog) {
        let modal = egui::Modal::new(egui::Id::new(("tool", dialog as u8))).show(ui.ctx(), |ui| {
            ui.set_width(510.);
            if matches!(dialog, Dialog::New | Dialog::Rename) {
                let rename = dialog == Dialog::Rename;
                ui.heading(if rename { "Rename song" } else { "New song" });
                let r = ui.add(
                    TextEdit::singleline(&mut self.docs.name)
                        .hint_text("Song name")
                        .desired_width(495.),
                );
                if self.picker.focus_name {
                    self.picker.focus_name = false;
                    r.request_focus();
                }
                if let Some(err) = &self.docs.error {
                    ui.colored_label(RED_LED, err);
                }
                ui.horizontal(|ui| {
                    if theme::tracker_button(
                        ui,
                        if rename { "Rename" } else { "Create" },
                        true,
                        CYAN,
                    )
                    .clicked()
                        || ui.input(|i| i.key_pressed(Key::Enter))
                    {
                        match self.name_song(rename) {
                            Ok(()) => self.dialog = None,
                            Err(e) => self.docs.error = Some(e),
                        }
                    }
                    if ui.button("Cancel").clicked() {
                        self.dialog = None;
                    }
                });
                return;
            }
            let choose = dialog == Dialog::PickInstrument;
            let song = &self.lib.songs[self.selected];
            ui.heading(if choose {
                format!(
                    "Instrument for {}",
                    track(&song.tracks[self.picker.track].name)
                )
            } else {
                format!(
                    "Use {} on track",
                    instrument(&self.inst_names[self.selected_inst])
                )
            });
            ui.add(
                TextEdit::singleline(&mut self.picker.search)
                    .hint_text(if choose {
                        "Search sounds, types or IDs"
                    } else {
                        "Search tracks"
                    })
                    .desired_width(495.),
            );
            let q = self.picker.search.trim().to_lowercase();
            let mut preview = None;
            let mut apply = None;
            let mut count = 0;
            ScrollArea::vertical()
                .id_salt("sounds")
                .max_height((ui.ctx().content_rect().height() - 175.).min(355.))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for j in 0..if choose {
                        self.lib.instruments.len()
                    } else {
                        song.tracks.len()
                    } {
                        let (t, i) = if choose {
                            (self.picker.track, j)
                        } else {
                            (j, self.selected_inst)
                        };
                        let sound = &self.lib.instruments[i];
                        let tr = &song.tracks[t];
                        let (raw, label, kind) = if choose {
                            (
                                &sound.name,
                                instrument(&sound.name),
                                voice_tag(sound.voice).to_string(),
                            )
                        } else {
                            (&tr.name, track(&tr.name), instrument(&tr.inst))
                        };
                        if !format!("{raw} {label} {kind}").to_lowercase().contains(&q) {
                            continue;
                        }
                        count += 1;
                        let top = ui.next_widget_position().y;
                        if top + 1. < ui.clip_rect().top() || top + 23. > ui.clip_rect().bottom() {
                            ui.allocate_space(vec2(1., 24.));
                            continue;
                        }
                        ui.push_id(j, |ui| {
                            ui.horizontal(|ui| {
                                let current = tr.inst == sound.name;
                                let col = if current { CYAN } else { INK };
                                ui.add_sized(
                                    [205., 24.],
                                    egui::Label::new(RichText::new(label).color(col)).truncate(),
                                )
                                .on_hover_text(raw);
                                ui.add_sized(
                                    [106., 24.],
                                    egui::Label::new(RichText::new(kind).color(STEEL)).truncate(),
                                );
                                if choose
                                    && theme::tracker_button_sm(ui, "Preview", false, PHOSPHOR)
                                        .clicked()
                                {
                                    preview = Some(i);
                                }
                                if theme::tracker_button_sm(
                                    ui,
                                    if current { "In use" } else { "Use" },
                                    current,
                                    CYAN,
                                )
                                .clicked()
                                {
                                    apply = Some((t, i));
                                }
                            })
                        });
                    }
                    if count == 0 {
                        ui.label("No matches. Try a shorter name.");
                    }
                });
            if let Some(i) = preview {
                self.audition(i, 60, 0.9, 450.);
            }
            if let Some((t, i)) = apply {
                self.assign_instrument(t, i);
                self.dialog = None;
            }
            if ui.button("Cancel").clicked() {
                self.dialog = None;
            }
        });
        if modal.should_close() {
            self.dialog = None;
        }
    }
}
