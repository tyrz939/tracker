use super::*;
impl App {
    pub(super) fn synth_lab_view(&mut self, ui: &mut Ui, _v: &View) {
        let total_w = ui.available_width();
        let total_h = ui.available_height();
        let left_w = (total_w * 0.27).clamp(216., 340.);

        ui.horizontal_top(|ui| {
            // Left: Instrument list & VoiceKind filter
            ui.allocate_ui_with_layout(vec2(left_w, total_h), egui::Layout::top_down(Align::LEFT), |ui| {
                theme::section_bar(ui, "Instruments", Some(&format!("{}", self.lib.instruments.len())));
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let kinds: [(Option<VoiceKind>, &str); 11] = [
                        (None, "All"),
                        (Some(VoiceKind::Ens), "Ensemble"),
                        (Some(VoiceKind::Sample), "Samples"),
                        (Some(VoiceKind::Dx), "DX"),
                        (Some(VoiceKind::Va), "VA"),
                        (Some(VoiceKind::Fm), "FM"),
                        (Some(VoiceKind::Table), "Table"),
                        (Some(VoiceKind::Pluck), "Pluck"),
                        (Some(VoiceKind::Bell), "Bell"),
                        (Some(VoiceKind::Drum), "Drum"),
                        (Some(VoiceKind::Noise), "Noise"),
                    ];
                    for (k, lbl) in kinds {
                        if theme::tracker_button_sm(ui, lbl, self.inst_filter == k, CYAN).clicked() {
                            self.inst_filter = k;
                        }
                    }
                });
                ui.add_space(4.0);
                ui.label(RichText::new("Double-click to play").size(13.).color(STEEL));
let list_h = (ui.available_height() - 4.0).max(80.0);
                let (wr, _) = ui.allocate_exact_size(vec2(left_w, list_h), Sense::hover());
                theme::surface(ui.painter(), wr, WELL);
                let inner = wr.shrink(3.0);
                let mut picked = None;
                ui.scope_builder(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(Align::LEFT)), |ui| {
                    ScrollArea::vertical().id_salt("inst-list").max_height(inner.height()).auto_shrink([false, false]).show(ui, |ui| {
                        for (i, inst) in self.lib.instruments.iter().enumerate() {
                            if let Some(f) = self.inst_filter
                                && inst.voice != f
                            {
                                continue;
                            }
let resp=song_row(ui,&picker::instrument(&inst.name),voice_tag(inst.voice),self.selected_inst==i,false).on_hover_text(&inst.name);
                            if resp.clicked() {
                                picked = Some((i,resp.double_clicked()));
                            }
                        }
                    });
                });
                if let Some((i,play))=picked{
                    self.selected_inst = i;
                    let midi = 12 * (self.edit_octave + 1);
                    if play{self.audition(i,midi,0.9,320.0);}
                }
            });

            ui.add_space(6.0);

            // Right: Live Parameter Editor for the selected instrument
            let right_w = (ui.available_width() - 4.0).max(200.0);
            ui.allocate_ui_with_layout(vec2(right_w, total_h), egui::Layout::top_down(Align::LEFT), |ui| {
                let idx = self.selected_inst.min(self.lib.instruments.len().saturating_sub(1));
                let mut changed = false;
                let mut audition = false;

                ScrollArea::vertical().id_salt(("synth-params",idx)).max_height(total_h).auto_shrink([false, false]).show(ui, |ui| {
                    let inst = &mut self.lib.instruments[idx];
                    if total_h<460.{ui.spacing_mut().item_spacing.y=3.;}
ui.spacing_mut().slider_width = if right_w < 800. { 66. } else { 92. };
                    ui.horizontal_wrapped(|ui| {
                        let btn_w = theme::button_width(ui, "Play C", FONT, true).max(46.0);
let title_w=(ui.available_width()-btn_w-theme::button_width(ui,"Use on track...",FONT,true)-24.).max(60.);
let raw_title=format!("{} [{}]",picker::instrument(&inst.name),voice_tag(inst.voice));
                        let fitted = theme::fit_text(ui, &raw_title, FONT, title_w);
                        let (tr, _) = ui.allocate_exact_size(vec2(title_w, 24.0), Sense::hover());
                        ui.painter().with_clip_rect(tr).text(pos2(tr.left(), tr.center().y), Align2::LEFT_CENTER, fitted, FontId::monospace(FONT), AMBER);
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            if theme::tracker_button(ui, "Play C", false, PHOSPHOR).clicked() {
                                audition = true;
                            }
if theme::tracker_button(ui,"Use on track...",false,CYAN).clicked(){self.dialog=Some(Dialog::UseInstrument);self.picker.search.clear();}});
                    });
                    ui.add_space(4.0);

                    // ADSR Envelope + Live Curve Graph
                    theme::section_bar(ui, "Volume envelope and effects", None);
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.vertical(|ui| {
                            changed |= ui.add(Slider::new(&mut inst.env.a, 0.5..=2000.0).logarithmic(true).text("Attack (ms)")).changed();
                            changed |= ui.add(Slider::new(&mut inst.env.d, 10.0..=3000.0).logarithmic(true).text("Decay (ms)")).changed();
                            changed |= ui.add(Slider::new(&mut inst.env.s, 0.0..=1.0).text("Sustain")).changed();
                            changed |= ui.add(Slider::new(&mut inst.env.r, 10.0..=4000.0).logarithmic(true).text("Release (ms)")).changed();
                        });
                        ui.add_space(12.0);
                        // Live ADSR curve preview
                        let (er, _) = ui.allocate_exact_size(vec2((right_w - 538.).clamp(92., 400.), 108.), Sense::hover());
                        paint_adsr_preview(ui.painter(), er, inst.env);
                        ui.add_space(12.0);
                        ui.vertical(|ui| {
                            changed |= ui.add(Slider::new(&mut inst.gain, 0.05..=2.5).text("Gain")).changed();
                            changed |= ui.add(Slider::new(&mut inst.send, 0.0..=1.0).text("Reverb")).changed();
                            changed |= ui.add(Slider::new(&mut inst.echo, 0.0..=1.0).text("Echo")).changed();
                            changed |= ui.add(Slider::new(&mut inst.chorus, 0.0..=1.0).text("Chorus")).changed();
                        });
                    });

                    ui.add_space(6.0);
                    // Filter Section
                    theme::section_bar(ui, "Filter", None);
                    ui.add_space(4.0);
                    let mut has_flt = inst.filter.is_some();
                    ui.horizontal_wrapped(|ui| {
                        if theme::tracker_button(ui, if has_flt { "Filter on" } else { "Filter off" }, has_flt, CYAN).clicked() {
                            has_flt = !has_flt;
                            inst.filter = if has_flt { Some(InstFilter::default()) } else { None };
                            changed = true;
                        }
                        if let Some(f) = &mut inst.filter {
                            for (k, lbl) in [(FilterKind::Lp, "Low pass"), (FilterKind::Bp, "Band pass"), (FilterKind::Hp, "High pass")] {
                                if theme::tracker_button_sm(ui, lbl, f.kind == k, AMBER).clicked() {
                                    f.kind = k;
                                    changed = true;
                                }
                            }
                        }
                    });
                    if let Some(f) = &mut inst.filter {
                        ui.horizontal_wrapped(|ui| {
                            changed |= parameter(ui, Slider::new(&mut f.cutoff, 60.0..=16000.0).logarithmic(true).text("Cutoff (Hz)"));
                            changed |= parameter(ui, Slider::new(&mut f.q, 0.5..=12.0).text("Resonance"));
                            changed |= parameter(ui, Slider::new(&mut f.env, -4.0..=5.0).text("Envelope (oct.)"));
                            changed |= parameter(ui, Slider::new(&mut f.env_ms, 10.0..=3000.0).logarithmic(true).text("Envelope (ms)"));
                        });
                    }

                    ui.add_space(6.0);
                    // Engine-specific synth parameters
                    theme::section_bar(ui, &format!("{} synthesis", voice_tag(inst.voice)), None);
                    ui.add_space(4.0);
                    match inst.voice {
                        VoiceKind::Va => {
                            ui.horizontal_wrapped(|ui| {
                                for (w, lbl) in [(Wave::Saw, "Saw"), (Wave::Pulse, "Pulse"), (Wave::Tri, "Tri"), (Wave::Sync, "Sync")] {
                                    if theme::tracker_button(ui, lbl, inst.va.wave == w, MAGENTA).clicked() {
                                        inst.va.wave = w;
                                        changed = true;
                                    }
                                }
                            });
                            ui.horizontal_wrapped(|ui| {
                                changed |= parameter(ui, Slider::new(&mut inst.unison, 1..=7).text("Unison"));
                                changed |= parameter(ui, Slider::new(&mut inst.detune, 0.0..=60.0).text("Detune c"));
                                changed |= parameter(ui, Slider::new(&mut inst.spread, 0.0..=1.0).text("Spread"));
                                changed |= parameter(ui, Slider::new(&mut inst.pw, 0.0..=0.95).text("Pulse width"));
                                changed |= parameter(ui, Slider::new(&mut inst.va.sub, 0.0..=1.0).text("Sub"));
                                changed |= parameter(ui, Slider::new(&mut inst.va.noise, 0.0..=1.0).text("Noise"));
                            });
                            if inst.va.wave == Wave::Sync {
                                ui.horizontal_wrapped(|ui| {
                                    changed |= parameter(ui, Slider::new(&mut inst.va.sync, 0.0..=36.0).text("Sync st"));
                                    changed |= parameter(ui, Slider::new(&mut inst.va.sync_env, -24.0..=36.0).text("Sync env"));
                                    changed |= parameter(ui, Slider::new(&mut inst.va.sync_ms, 10.0..=2000.0).logarithmic(true).text("Sync ms"));
                                });
                            }
                        }
                        VoiceKind::Fm => {
                            ui.horizontal_wrapped(|ui| {
                                changed |= parameter(ui, Slider::new(&mut inst.ratio, 0.25..=14.0).text("Ratio"));
                                changed |= parameter(ui, Slider::new(&mut inst.index, 0.0..=10.0).text("Index"));
                                changed |= parameter(ui, Slider::new(&mut inst.index_ms, 10.0..=3000.0).logarithmic(true).text("Index (ms)"));
                                changed |= parameter(ui, Slider::new(&mut inst.index_sustain, 0.0..=1.0).text("Index sustain"));
                                changed |= parameter(ui, Slider::new(&mut inst.feedback, 0.0..=2.0).text("Feedback"));
                            });
                        }
                        VoiceKind::Dx => {
                            for (oi, op) in inst.ops.iter_mut().enumerate() {
                                let role = if op.to < 0 { "CAR -> OUT".to_string() } else { format!("MOD -> OP{}", op.to) };
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(format!("OP{oi} [{role}]")).monospace().size(FONT_SM).color(if op.to < 0 { PHOSPHOR } else { CYAN }));
                                    changed |= parameter(ui, Slider::new(&mut op.ratio, 0.5..=16.0).text("Ratio"));
                                    changed |= parameter(ui, Slider::new(&mut op.level, 0.0..=5.0).text("Level"));
                                    changed |= parameter(ui, Slider::new(&mut op.fb, 0.0..=2.5).text("Feedback"));
                                });
                            }
                        }
                        VoiceKind::Table => {
                            ui.horizontal_wrapped(|ui| {
                                changed |= parameter(ui, Slider::new(&mut inst.partials, 1..=32).text("Partials"));
                                changed |= parameter(ui, Slider::new(&mut inst.rolloff, 0.2..=3.0).text("Rolloff"));
                                changed |= parameter(ui, Slider::new(&mut inst.unison, 1..=7).text("Unison"));
                                changed |= parameter(ui, Slider::new(&mut inst.detune, 0.0..=50.0).text("Detune c"));
                                changed |= parameter(ui, Slider::new(&mut inst.pw, 0.0..=0.95).text("Pulse width"));
                                changed |= parameter(ui, Slider::new(&mut inst.breath, 0.0..=1.0).text("Breath"));
                            });
                        }
                        VoiceKind::Pluck => {
                            ui.horizontal_wrapped(|ui| {
                                changed |= parameter(ui, Slider::new(&mut inst.bright, 0.0..=1.0).text("Bright"));
                                changed |= parameter(ui, Slider::new(&mut inst.sustain_s, 0.2..=12.0).text("Sust s"));
                                changed |= parameter(ui, Slider::new(&mut inst.pick, 0.0..=0.5).text("Pick"));
                            });
                        }
                        VoiceKind::Drum => {
                            ui.horizontal_wrapped(|ui| {
                                changed |= parameter(ui, Slider::new(&mut inst.hz, 30.0..=440.0).text("HZ"));
                                changed |= parameter(ui, Slider::new(&mut inst.drop, 0.0..=36.0).text("Drop st"));
                                changed |= parameter(ui, Slider::new(&mut inst.drop_ms, 5.0..=300.0).text("Drop ms"));
                                changed |= parameter(ui, Slider::new(&mut inst.click, 0.0..=2.0).text("Click"));
                            });
                        }
                        VoiceKind::Bell => {
                            ui.horizontal_wrapped(|ui| {
                                changed |= parameter(ui, Slider::new(&mut inst.beat, 0.0..=8.0).text("Beat Hz"));
                                changed |= parameter(ui, Slider::new(&mut inst.strike, 0.0..=1.5).text("Strike"));
                            });
                            ui.label(RichText::new(format!("{} inharmonic partials active", inst.modes.len())).monospace().size(FONT_SM).color(STEEL));
                        }
                        VoiceKind::Noise => {
                            ui.label(RichText::new("Filtered pink noise voice — shape with Filter & ADSR above.").monospace().size(FONT_SM).color(STEEL));
                        }
                        VoiceKind::Sample => {
                            if let Some(p) = &inst.sample {
                                ui.label(format!("{} / {}  MIDI {:?}   {}  (scripted legato)", p.pack, p.id, p.range, p.arts.join(" ")));
                            }
                        }
                        VoiceKind::Ens => {
                            ui.horizontal_wrapped(|ui| {
                                changed |= parameter(ui, Slider::new(&mut inst.ens.players, 1..=12).text("Players"));
                                changed |= parameter(ui, Slider::new(&mut inst.ens.stagger_ms, 0.0..=100.0).text("Stagger"));
                                changed |= parameter(ui, Slider::new(&mut inst.ens.drift, 0.0..=20.0).text("Drift"));
                                changed |= parameter(ui, Slider::new(&mut inst.detune, 0.0..=40.0).text("Detune"));
                                changed |= parameter(ui, Slider::new(&mut inst.spread, 0.0..=1.0).text("Spread"));
                                changed |= parameter(ui, Slider::new(&mut inst.ens.tilt, 0.0..=24.0).text("Tilt"));
                                changed |= parameter(ui, Slider::new(&mut inst.ens.bright, 0.0..=2.5).text("Bright"));
                                changed |= parameter(ui, Slider::new(&mut inst.breath, 0.0..=0.5).text("Breath"));
                            });
                        }
                    }
                    if !inst.body.is_empty() {
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            changed |= ui.add(Slider::new(&mut inst.body_mix, 0.0..=1.0).text("Body mix")).changed();
                        });
                    }
                });

                if changed {
                    self.commit_inst_edit(idx);
                }
                if audition {
                    let midi = 12 * (self.edit_octave + 1);
                    self.audition(idx, midi, 0.95, 420.0);
                }
            });
        });
    }

    pub(super) fn mixer_view(&mut self, ui: &mut Ui, v: &View) {
        let song_i = self.selected;
        let editing = ui.input(|i| {
            i.pointer.any_pressed()
                || i.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::Key {
                            pressed: true,
                            repeat: false,
                            ..
                        }
                    )
                })
        });
        if editing {
            self.docs.mixer_before = Some(self.lib.songs[song_i].clone());
        }
        let live = v.snap.as_ref().filter(|s| s.song == song_i && v.playing);
        let mut song_changed = false;
        let mut add_trk = false;
        let mut remove_trk: Option<usize> = None;
        let mut toggle_m: Option<usize> = None;
        let mut toggle_s: Option<usize> = None;

        // Song Master & Space FX Rack
        egui::CollapsingHeader::new(RichText::new("Song and effects").size(16.))
            .default_open(ui.available_height() > 490.)
            .show(ui, |ui| {
                ui.add_space(4.0);
                {
                    let song = &mut self.lib.songs[song_i];
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Key").monospace().size(FONT_SM).color(DIM));
                        ComboBox::from_id_salt("song-key")
                            .width(56.0)
                            .selected_text(&song.key)
                            .show_ui(ui, |ui| {
                                for k in [
                                    "C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B",
                                ] {
                                    if ui.selectable_value(&mut song.key, k.into(), k).changed() {
                                        song_changed = true;
                                    }
                                }
                            });
                        ui.label(RichText::new("Mode").monospace().size(FONT_SM).color(DIM));
                        ComboBox::from_id_salt("song-mode")
                            .width(124.0)
                            .selected_text(song.mode.name())
                            .show_ui(ui, |ui| {
                                for m in [
                                    Mode::Major,
                                    Mode::Minor,
                                    Mode::Dorian,
                                    Mode::Phrygian,
                                    Mode::Lydian,
                                    Mode::Mixolydian,
                                    Mode::Harmonic,
                                    Mode::Locrian,
                                ] {
                                    if ui.selectable_value(&mut song.mode, m, m.name()).changed() {
                                        song_changed = true;
                                    }
                                }
                            });
                        if let Some(bpm) = &mut song.bpm {
                            song_changed |=
                                parameter(ui, Slider::new(bpm, 20.0..=300.0).text("Bpm"));
                        } else {
                            let mut ticks = song.step_ticks;
                            if parameter(ui, Slider::new(&mut ticks, 3..=30).text("Ticks per step"))
                            {
                                song.step_ticks = ticks;
                                song_changed = true;
                            }
                        }
                        if parameter(ui, Slider::new(&mut song.gain, 0.3..=2.2).text("Gain")) {
                            song_changed = true;
                        }
                        if theme::tracker_button(
                            ui,
                            if song.space {
                                "Space effects"
                            } else {
                                "Room effects"
                            },
                            song.space,
                            CYAN,
                        )
                        .clicked()
                        {
                            song.space = !song.space;
                            song_changed = true;
                        }
                        if song.hall.is_some() {
                            ui.label("Hall 2");
                        } else {
                            let has_hall = song.stage.is_some();
                            if theme::tracker_button(ui, "Hall", has_hall, AMBER).clicked() {
                                song.stage = if has_hall {
                                    None
                                } else {
                                    Some(crate::model::Stage::default())
                                };
                                song_changed = true;
                            }
                        }
                    });
                    if let Some(p) = &mut song.perform {
                        ui.horizontal_wrapped(|ui| {
                            song_changed |= ui.checkbox(&mut p.lookahead, "Lookahead").changed();
                            song_changed |=
                                parameter(ui, Slider::new(&mut p.human, 0.0..=2.0).text("Human"));
                            song_changed |=
                                parameter(ui, Slider::new(&mut p.phrase, 0.0..=1.5).text("Phrase"));
                            song_changed |= ui.checkbox(&mut p.vibrato, "Vibrato").changed();
                        });
                    }
                    if let Some(st) = song
                        .hall
                        .as_mut()
                        .map(|h| &mut h.stage)
                        .or(song.stage.as_mut())
                    {
                        ui.horizontal_wrapped(|ui| {
                            song_changed |= parameter(
                                ui,
                                Slider::new(&mut st.reverb_s, 0.3..=12.0).text("Reverb (s)"),
                            );
                            song_changed |=
                                parameter(ui, Slider::new(&mut st.size, 0.5..=2.0).text("Size"));
                            song_changed |=
                                parameter(ui, Slider::new(&mut st.early, 0.0..=2.0).text("Early"));
                            song_changed |= parameter(
                                ui,
                                Slider::new(&mut st.predelay_ms, 0.0..=120.0).text("Pre ms"),
                            );
                            song_changed |=
                                parameter(ui, Slider::new(&mut st.wet, 0.0..=1.2).text("Wet"));
                            song_changed |=
                                parameter(ui, Slider::new(&mut st.width, 0.4..=1.6).text("Width"));
                            song_changed |= parameter(
                                ui,
                                Slider::new(&mut st.damp_hz, 2000.0..=16000.0)
                                    .logarithmic(true)
                                    .text("Damp Hz"),
                            );
                        });
                        // Named room presets matching compose/halls.toml.
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("Room").monospace().size(FONT_SM).color(DIM));
                            for (lbl, size, pre, early, wet, width, damp) in [
                                ("Concert", 1.0, 15.0, 0.47, 0.64, 1.1, 8200.0),
                                ("Zone", 1.0, 18.0, 0.50, 0.68, 1.12, 8000.0),
                                ("Chamber", 0.90, 12.0, 0.44, 0.50, 1.0, 9000.0),
                                ("Tavern", 0.70, 7.0, 0.50, 0.36, 0.92, 6400.0),
                                ("Cathedral", 1.18, 24.0, 0.42, 0.78, 1.18, 7200.0),
                            ] {
                                if theme::tracker_button_sm(ui, lbl, false, CYAN).clicked() {
                                    st.size = size;
                                    st.predelay_ms = pre;
                                    st.early = early;
                                    st.wet = wet;
                                    st.width = width;
                                    st.damp_hz = damp;
                                    song_changed = true;
                                }
                            }
                        });
                    } else if song.space {
                        ui.horizontal_wrapped(|ui| {
                            song_changed |= parameter(
                                ui,
                                Slider::new(&mut song.fx.reverb_s, 0.4..=18.0).text("Reverb (s)"),
                            );
                            song_changed |= parameter(
                                ui,
                                Slider::new(&mut song.fx.echo_steps, 0.5..=6.0).text("Echo steps"),
                            );
                            song_changed |= parameter(
                                ui,
                                Slider::new(&mut song.fx.echo_feedback, 0.0..=0.85)
                                    .text("Echo feedback"),
                            );
                            song_changed |= parameter(
                                ui,
                                Slider::new(&mut song.fx.echo_tone, 600.0..=10000.0)
                                    .logarithmic(true)
                                    .text("Echo (Hz)"),
                            );
                        });
                    }
                }

                ui.add_space(6.0);
            });
        let mut bus_mute_toggle: Option<usize> = None;
        let mut bus_solo_toggle: Option<usize> = None;
        let show_bus_bar = self.songs[song_i].hall.is_some()
            || self.songs[song_i].stage.is_some()
            || self.songs[song_i].tracks.len() > 8;
        if show_bus_bar {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Groups").monospace().size(FONT_SM).color(DIM));
                if theme::tracker_button_sm(ui, "All", self.track_filter == TrackFilter::All, CYAN)
                    .clicked()
                {
                    self.track_filter = TrackFilter::All;
                }
                for (b, lbl) in BUS_SHORT.iter().enumerate() {
                    let members: Vec<usize> = self.songs[song_i]
                        .tracks
                        .iter()
                        .enumerate()
                        .filter(|(_, t)| t.bus == b)
                        .map(|(idx, _)| idx)
                        .collect();
                    if members.is_empty() {
                        continue;
                    }
                    let all_muted = members
                        .iter()
                        .all(|&ti| live.and_then(|s| s.muted.get(ti).copied()).unwrap_or(false));
                    let all_solo = members
                        .iter()
                        .all(|&ti| live.and_then(|s| s.solo.get(ti).copied()).unwrap_or(false));
                    if theme::tracker_button_sm(
                        ui,
                        &format!("{lbl}({})", members.len()),
                        self.track_filter == TrackFilter::Bus(b),
                        bus_color(b),
                    )
                    .clicked()
                    {
                        self.track_filter = TrackFilter::Bus(b);
                    }
                    if theme::tracker_button_sm(ui, "M", all_muted, RED_LED).clicked() {
                        bus_mute_toggle = Some(b);
                    }
                    if theme::tracker_button_sm(ui, "S", all_solo, AMBER).clicked() {
                        bus_solo_toggle = Some(b);
                    }
                }
            });
            ui.add_space(3.0);
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Tracks").monospace().size(FONT).color(AMBER));
            ui.colored_label(STEEL, "Shift + wheel to scroll sideways");
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if theme::tracker_button(ui, "+ Add track", false, PHOSPHOR).clicked() {
                    add_trk = true;
                }
            });
        });
        ui.add_space(4.0);

        let mixer_tracks: Vec<usize> = (0..self.lib.songs[song_i].tracks.len())
            .filter(|&ti| match self.track_filter {
                TrackFilter::Bus(b) if show_bus_bar => self.songs[song_i].tracks[ti].bus == b,
                _ => true,
            })
            .collect();
        let avail_h = ui.available_height().max(180.);
        let width = ui.available_width();
        let strip_w = width / (width / 222.).floor().max(1.);
        ScrollArea::horizontal()
            .id_salt("mixer-x")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.;
                    let n_tr = self.lib.songs[song_i].tracks.len();
                    for &ti in &mixer_tracks {
                        let (sr, _) = ui.allocate_exact_size(
                            vec2(strip_w, (avail_h - 14.0).max(247.0)),
                            Sense::hover(),
                        );
                        if !ui.is_rect_visible(sr.shrink(4.)) {
                            continue;
                        }
                        theme::surface(ui.painter(), sr.shrink2(vec2(4., 0.)), PANEL);
                        let inner = sr.shrink2(vec2(12., 7.));
                        {
                            let ui = &mut ui.new_child(
                                egui::UiBuilder::new()
                                    .id_salt((
                                        "strip",
                                        self.docs.generation,
                                        song_i,
                                        ti,
                                        &self.lib.songs[song_i].tracks[ti].name,
                                    ))
                                    .max_rect(inner)
                                    .layout(egui::Layout::top_down(Align::LEFT)),
                            );
                            ui.spacing_mut().item_spacing =
                                vec2(6., if avail_h < 350. { 2. } else { 5. });
                            if avail_h < 300. {
                                ui.spacing_mut().interact_size.y = 20.;
                                ui.spacing_mut().button_padding.y = 2.;
                            }
                            let muted =
                                live.and_then(|s| s.muted.get(ti).copied()).unwrap_or(false);
                            let solo = live.and_then(|s| s.solo.get(ti).copied()).unwrap_or(false);
                            let pk = live
                                .and_then(|s| s.track_peaks.get(ti).copied())
                                .unwrap_or(0.0);
                            ui.spacing_mut().slider_width = (inner.width() - 126.).max(58.);
                            let tr = &mut self.lib.songs[song_i].tracks[ti];

                            ui.horizontal_wrapped(|ui| {
                                let del_w = if n_tr > 1 { 32.0 } else { 0.0 };
                                let hdr_w = (inner.width() - del_w).max(40.0);
                                let hdr_txt = theme::fit_text(
                                    ui,
                                    &format!("{:02} {}", ti + 1, picker::track(&tr.name)),
                                    FONT_SM,
                                    hdr_w - 2.0,
                                );
                                let (hr, res) =
                                    ui.allocate_exact_size(vec2(hdr_w, 20.0), Sense::hover());
                                res.on_hover_text(&tr.name);
                                ui.painter().with_clip_rect(hr).text(
                                    pos2(hr.left(), hr.center().y),
                                    Align2::LEFT_CENTER,
                                    hdr_txt,
                                    FontId::monospace(FONT_SM),
                                    if muted { RED_LED } else { CYAN },
                                );
                                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                    if n_tr > 1
                                        && theme::tracker_button_sm(ui, "X", false, RED_LED)
                                            .on_hover_text("Remove track (Ctrl+Z to undo)")
                                            .clicked()
                                    {
                                        remove_trk = Some(ti);
                                    }
                                });
                            });

                            ui.horizontal_wrapped(|ui| {
                                if theme::tracker_button_sm(ui, "Mute", muted, RED_LED).clicked() {
                                    toggle_m = Some(ti);
                                }
                                if theme::tracker_button_sm(ui, "Solo", solo, AMBER).clicked() {
                                    toggle_s = Some(ti);
                                }
                            });
                            ui.add_space(2.0);

                            // Instrument picker
                            if ui
                                .add_sized(
                                    [inner.width(), 25.],
                                    egui::Button::new(picker::instrument(&tr.inst)).truncate(),
                                )
                                .on_hover_text(format!("{} · Choose instrument", tr.inst))
                                .clicked()
                            {
                                self.picker.track = ti;
                                self.picker.search.clear();
                                self.dialog = Some(Dialog::PickInstrument);
                            }

                            // Track kind
                            ComboBox::from_id_salt(("trk-kind", ti))
                                .width(inner.width())
                                .selected_text(format!("{:?}", tr.kind))
                                .show_ui(ui, |ui| {
                                    for k in [
                                        TrackKind::Melody,
                                        TrackKind::Chord,
                                        TrackKind::Bass,
                                        TrackKind::Arp,
                                        TrackKind::Drum,
                                        TrackKind::Drift,
                                    ] {
                                        if ui
                                            .selectable_value(&mut tr.kind, k, format!("{k:?}"))
                                            .changed()
                                        {
                                            song_changed = true;
                                        }
                                    }
                                });

                            // Live vertical VU + faders
                            ui.horizontal(|ui| {
                                let (vr, _) =
                                    ui.allocate_exact_size(vec2(23., 38.), Sense::hover());
                                theme::paint_stereo_vu(ui.painter(), vr, pk, pk, pk, pk);
                                ui.spacing_mut().slider_width = (inner.width() - 155.).max(36.);
                                song_changed |= ui
                                    .add(Slider::new(&mut tr.vel, 0.0..=1.3).text("Volume"))
                                    .changed();
                            });

                            song_changed |= ui
                                .add(Slider::new(&mut tr.pan, -1.0..=1.0).text("Pan"))
                                .changed();
                            song_changed |= ui
                                .add(Slider::new(&mut tr.depth, 0.0..=1.0).text("Depth"))
                                .changed();
                            song_changed |= ui
                                .add(Slider::new(&mut tr.gate, 0.1..=1.0).text("Gate"))
                                .changed();
                            song_changed |= ui
                                .add(Slider::new(&mut tr.octave, 0..=7).text("Octave"))
                                .changed();
                        }
                    }
                });
            });

        if toggle_m.is_some()
            || toggle_s.is_some()
            || bus_mute_toggle.is_some()
            || bus_solo_toggle.is_some()
        {
            self.ensure_playing(v);
        }
        if let Some(ti) = toggle_m {
            self.with_engine(|e| e.toggle_mute(ti));
        }
        if let Some(ti) = toggle_s {
            self.with_engine(|e| e.toggle_solo(ti));
        }
        if let Some(bus) = bus_mute_toggle {
            let members: Vec<usize> = self.songs[song_i]
                .tracks
                .iter()
                .enumerate()
                .filter(|(_, t)| t.bus == bus)
                .map(|(idx, _)| idx)
                .collect();
            let all_muted = members
                .iter()
                .all(|&ti| live.and_then(|s| s.muted.get(ti).copied()).unwrap_or(false));
            self.with_engine(|e| {
                for &ti in &members {
                    let cur = live.and_then(|s| s.muted.get(ti).copied()).unwrap_or(false);

                    if cur == all_muted {
                        e.toggle_mute(ti);
                    }
                }
            });
        }
        if let Some(bus) = bus_solo_toggle {
            let members: Vec<usize> = self.songs[song_i]
                .tracks
                .iter()
                .enumerate()
                .filter(|(_, t)| t.bus == bus)
                .map(|(idx, _)| idx)
                .collect();
            let all_solo = members
                .iter()
                .all(|&ti| live.and_then(|s| s.solo.get(ti).copied()).unwrap_or(false));
            self.with_engine(|e| {
                for &ti in &members {
                    let cur = live.and_then(|s| s.solo.get(ti).copied()).unwrap_or(false);

                    if cur == all_solo {
                        e.toggle_solo(ti);
                    }
                }
            });
        }
        if add_trk {
            let before = self.lib.songs[song_i].clone();
            let inst = self
                .inst_names
                .iter()
                .find(|n| n.as_str() == "chip_pulse" || n.as_str() == "va_pwm_lead")
                .or_else(|| self.inst_names.first())
                .cloned()
                .unwrap_or_default();
            editor::add_track(
                &mut self.lib.songs[song_i],
                "synth",
                &inst,
                TrackKind::Melody,
            );
            self.history.push(before);
            self.commit_song_edit(song_i);
            self.set_status("Added new synth track", PHOSPHOR);
        }
        if let Some(ti) = remove_trk {
            let before = self.lib.songs[song_i].clone();
            if let Err(e) = editor::remove_track(&mut self.lib.songs[song_i], ti) {
                self.set_status(e, RED_LED);
            } else {
                self.history.push(before);
                self.commit_song_edit(song_i);
                self.set_status("Removed track", AMBER);
            }
        } else if song_changed {
            if let Some(prev) = self.docs.mixer_before.take() {
                self.history.push(prev);
            }
            self.commit_song_edit(song_i);
        }
    }
}

fn parameter(ui: &mut Ui, slider: impl egui::Widget) -> bool {
    let width = ui.spacing().slider_width + 188.;
    ui.allocate_ui_with_layout(
        vec2(width, 26.),
        egui::Layout::left_to_right(Align::Center),
        |ui| {
            ui.set_min_width(width);
            ui.add(slider).changed()
        },
    )
    .inner
}
