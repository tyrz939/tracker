//! Full-window performance view. Only the scene remains after inactivity.
use super::*;

impl App {
    pub(super) fn stage_ui(&mut self, ui: &mut Ui, v: &mut View) {
        let rect = ui.max_rect();

        let now = Instant::now();
        if ui.input(|i| {
            i.pointer.delta() != egui::Vec2::ZERO
                || i.pointer.any_down()
                || i.events
                    .iter()
                    .any(|e| matches!(e, egui::Event::Key { .. }))
        }) || egui::Popup::is_any_open(ui.ctx())
            || self.dialog.is_some()
        {
            self.interaction.stage_activity = Some(now);
        }
        let idle = now.duration_since(*self.interaction.stage_activity.get_or_insert(now));
        let opacity = ((3.5 - idle.as_secs_f32()) * 2.).clamp(0., 1.);
        self.scene(ui, v, rect, 1. - opacity);
        if self.interaction.preview && opacity <= 0. {
            ui.painter().text(
                rect.left_top() + vec2(18., 18.),
                Align2::LEFT_CENTER,
                "Preview, no sound",
                FontId::monospace(15.),
                Color32::WHITE,
            );
        }
        if opacity <= 0. {
            ui.ctx().set_cursor_icon(egui::CursorIcon::None);
            return;
        }
        ui.ctx().request_repaint_after(
            Duration::from_secs(3)
                .saturating_sub(idle)
                .max(Duration::from_millis(16)),
        );
        let frame = || {
            Frame::NONE.inner_margin(Margin::symmetric(18, 10)).fill(
                Color32::from_rgba_unmultiplied(10, 14, 31, (206. * opacity) as u8),
            )
        };
        egui::Panel::top("stage-title")
            .resizable(false)
            .frame(frame())
            .show(ui, |ui| {
                ui.set_opacity(opacity);
                ui.horizontal(|ui| {
                    ui.set_row_height(34.);
                    ui.add(
                        egui::Label::new(
                            RichText::new(player::title(&self.songs[self.selected].name)).size(25.),
                        )
                        .truncate(),
                    );
                    if self.interaction.preview {
                        ui.colored_label(AMBER, "Preview, no sound");
                    }
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if theme::tracker_button(ui, "Exit Stage", false, CYAN)
                            .on_hover_text("Return to the workspace (F11)")
                            .clicked()
                        {
                            self.toggle_stage(ui.ctx());
                        }
                        if theme::tracker_button(ui, "Help", false, CYAN).clicked() {
                            self.dialog = Some(Dialog::Help);
                        }
                        ui.scope(|ui| self.visual_controls(ui));
                        if ui.available_width() > 200. {
                            let (r, _) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 34.),
                                Sense::hover(),
                            );
                            self.demo.paint_sine_scroller(
                                ui.painter(),
                                r,
                                &self.songs[self.selected].mood,
                            );
                        }
                    });
                });
                self.stage_tracks(ui, v);
            });
        egui::Panel::bottom("stage-controls")
            .resizable(false)
            .frame(frame())
            .show(ui, |ui| {
                ui.set_opacity(opacity);
                self.timeline(ui, v);
                if self.show_piano {
                    self.piano_strip(ui, v);
                }
                self.transport(ui, v);
            });
    }
    fn stage_tracks(&mut self, ui: &mut Ui, v: &View) {
        let mut toggle = None;
        let tracks = &self.songs[self.selected].tracks;
        let snap = v.snap.as_ref().filter(|s| s.song == self.selected);
        let rows = tracks
            .len()
            .div_ceil((ui.available_width() / 112.).floor().max(1.) as usize)
            .clamp(1, 4);
        let cols = tracks.len().div_ceil(rows).max(1);
        let gap = 6.;
        let w = ((ui.available_width() + gap) / cols as f32 - gap).min(205.);
        let any_solo = snap.is_some_and(|s| s.solo.iter().any(|&x| x));
        for row in 0..rows {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (i, tr) in tracks.iter().enumerate().skip(row * cols).take(cols) {
                    let muted = snap.is_some_and(|s| {
                        s.muted.get(i) == Some(&true) || (any_solo && s.solo.get(i) != Some(&true))
                    });
                    let level = snap
                        .and_then(|s| s.track_peaks.get(i))
                        .copied()
                        .unwrap_or(0.);
                    let (r, response) = ui.allocate_exact_size(vec2(w, 24.), Sense::click());
                    let p = ui.painter();
                    p.rect_filled(
                        r,
                        0,
                        if response.hovered() {
                            RULE_BAR
                        } else {
                            PANEL_HI
                        },
                    );
                    let label = if muted {
                        format!("Off · {}", picker::track(&tr.name))
                    } else {
                        picker::track(&tr.name)
                    };
                    let font = FontId::monospace(13.);
                    let mut job = egui::text::LayoutJob::simple_singleline(
                        label,
                        font,
                        if muted { AMBER } else { INK },
                    );

                    job.wrap = egui::text::TextWrapping::truncate_at_width(w - 10.);
                    let g = p.layout_job(job);
                    p.galley(r.left_center() + vec2(5., -g.size().y / 2. - 1.), g, INK);
                    if !muted && level > 0. {
                        p.hline(
                            r.left()..=r.left() + w * level.sqrt().min(1.),
                            r.bottom() - 1.,
                            Stroke::new(2., CYAN),
                        );
                    }
                    if response
                        .on_hover_text(format!("{} · Toggle mute", tr.name))
                        .clicked()
                    {
                        toggle = Some(i);
                    }
                }
            });
        }
        if let Some(i) = toggle {
            self.ensure_playing(v);
            self.with_engine(|e| e.toggle_mute(i));
        }
    }
}
