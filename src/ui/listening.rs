//! The listening desk shows the score at rest and audio levels while playing.
use super::*;
use theme::{ACTIVE, VOID};

impl App {
    pub(super) fn listen(&mut self, ui: &mut Ui, v: &View) {
        let song = &self.songs[self.selected];
        let snap = v.snap.as_ref().filter(|s| s.song == self.selected);
        let sec_i = snap.map_or_else(
            || {
                song.forms
                    .get(self.active_form(v))
                    .and_then(|f| f.first())
                    .copied()
                    .unwrap_or(0)
            },
            |s| s.section,
        );
        let Some(sec) = song.sections.get(sec_i) else {
            ui.label("No sections in this song.");
            return;
        };
        let step = snap.map_or(0, |s| s.step);
        let bpm = song.sec_bpm(sec_i, step) * v.tempo_scale;
        let compact = ui.available_height() < 455.;
        let title = player::title(&song.name);
        ui.horizontal(|ui| {
            let state = if !v.playing {
                "Ready"
            } else if v.paused {
                "Paused"
            } else {
                "Playing"
            };
            let res =
                theme::tracker_button(ui, state, true, if v.playing { PHOSPHOR } else { CYAN });
            if res
                .on_hover_text("Show this song in the library (F2)")
                .clicked()
            {
                self.bank_filter = None;
                self.search.clear();
                self.collapsed_banks.clear();
                self.reveal = true;
                self.interaction.highlight = None;
            }
            ui.add(
                egui::Label::new(
                    RichText::new(title)
                        .size(if compact { 20. } else { 25. })
                        .color(INK),
                )
                .truncate(),
            )
            .on_hover_text(&song.name);
        });
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(
                CYAN,
                format!(
                    "{} {}   {bpm:.0} BPM   {} tracks",
                    song.key,
                    format!("{:?}", song.mode).to_lowercase(),
                    song.tracks.len()
                ),
            );
            if v.fallback && song.hall.is_some() {
                ui.colored_label(AMBER, "Orchestra samples missing")
                    .on_hover_text("Recordings unavailable. Using synthesized parts.");
            }
        });
        if !song.mood.is_empty() && ui.available_height() > 200. {
            let h = if compact { 18. } else { 36. };
            ScrollArea::vertical()
                .id_salt(("mood", self.selected))
                .max_height(h)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(RichText::new(&song.mood).color(STEEL).size(14.)).wrap(),
                    )
                    .on_hover_text(&song.mood);
                });
        }
        let wide = ui.available_width() > 760.;
        let n = song.tracks.len();
        let space = ui.available_height() - 84.;
        let strip = if n > 12 && space > 205. {
            42.
        } else if space > 205. {
            (space * 0.22).clamp(44., 105.)
        } else {
            0.
        };
        let body_h = (space - strip - 30.).max(48.);
        let spare = body_h - n as f32 * 45.;
        let overview = if spare > 135. { spare } else { 0. };
        let table_h = body_h - overview;
        let row_h = (table_h / n.max(1) as f32).clamp(if n > 12 { 18. } else { 30. }, 45.);
        let width = ui.available_width() - 14.;
        let track_w = (width * 0.2).clamp(99., 206.);
        let inst_w = (width * 0.24).clamp(119., 260.);
        let note_w = if wide { 76. } else { 54. };
        let action_w = 98.;
        let level_w = (width - track_w - inst_w - note_w - action_w).max(35.);
        let offsets = [
            6.,
            track_w,
            track_w + inst_w,
            track_w + inst_w + note_w,
            width - action_w,
        ];
        let (head, _) = ui.allocate_exact_size(vec2(width, 22.), Sense::hover());
        ui.painter().rect_filled(head, 0, PANEL_HI);
        let scroll_hint = format!(
            "{} of {n}, scroll for more",
            (table_h / row_h).floor() as usize
        );
        for (col, text) in [
            "Track",
            "Instrument",
            "Note",
            if n as f32 * row_h > table_h {
                if level_w > 221. {
                    &scroll_hint
                } else {
                    "Scroll"
                }
            } else if v.playing {
                "Level"
            } else if wide {
                "First bar"
            } else {
                "Pattern"
            },
            "Listen",
        ]
        .into_iter()
        .enumerate()
        {
            ui.painter().text(
                head.left_center() + vec2(offsets[col], 0.),
                Align2::LEFT_CENTER,
                text,
                FontId::monospace(14.),
                AMBER,
            );
        }
        let mut toggle = None;
        let mut table = ScrollArea::vertical()
            .id_salt(("levels", self.selected))
            .auto_shrink([false, false])
            .max_height(table_h);
        if row_h * n as f32 > table_h {
            table =
                table.scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible);
        }

        let states: Vec<_> = (0..n)
            .map(|i| {
                (
                    self.switch_on(snap, i, false),
                    self.switch_on(snap, i, true),
                )
            })
            .collect();
        let any_solo = self.any_solo(snap);
        table.show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            for (i, tr) in song.tracks.iter().enumerate() {
                let (r, rr) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
                if i == self.cursor_track && self.interaction.track_reveal {
                    rr.scroll_to_me(Some(Align::Center));
                    self.interaction.track_reveal = false;
                }
                if !ui.clip_rect().contains_rect(r.shrink(1.)) {
                    continue;
                }
let(muted,solo)=states[i];let quiet=muted||(!solo&&any_solo);
                let inst = snap.and_then(|s| s.inst.get(i).copied()).or_else(|| tr.insts.first().copied()).unwrap_or(0);
                let hz = self.hz.get(inst).copied().unwrap_or(60.);
                let alt = snap.and_then(|s| s.choice.get(sec_i)?.get(i)).copied().unwrap_or(0);
                let cell = view::cell(song, sec, i, step, alt, hz);
                let level = snap.and_then(|s| s.track_peaks.get(i)).copied().unwrap_or(0.);
                let inst_name = self.inst_names.get(inst).map_or("-", String::as_str);
                let p = ui.painter();
                p.rect_filled(
                    r,
                    0,
                    if i == self.cursor_track {
                        ACTIVE
                    } else if i % 2 == 0 {
                        WELL
                    } else {
                        PANEL
                    },
                );
let name=format!("{:02} {}",i+1,picker::track(&tr.name));
let label=picker::instrument(inst_name);
                for (j, (text, col)) in [(name.as_str(), INK), (label.as_str(), STEEL), (&cell.text[..], if level > 0.01 { PHOSPHOR } else { CYAN })].into_iter().enumerate() {
                    let fitted = theme::fit_text(ui, text, 14., offsets[j + 1] - offsets[j] - 6.);
                    p.text(r.left_center() + vec2(offsets[j], 0.), Align2::LEFT_CENTER, fitted, FontId::monospace(14.), if quiet { DIM } else { col });
                }
                let meter = Rect::from_center_size(r.left_center() + vec2(offsets[3] + level_w * 0.5 - 4., 0.), vec2(level_w - 10., (row_h * 0.42).min(16.)));
                if v.playing {
                    let count = (meter.width() / 8.).clamp(6., 80.) as usize;
                    let lit = if quiet { 0 } else { (level.sqrt().min(1.) * count as f32).round() as usize };
                    for j in 0..count {
                        let w = meter.width() / count as f32;
                        let col = if j >= lit {
                            PANEL_HI
                        } else if j * 10 > count * 8 {
                            AMBER
                        } else {
                            PHOSPHOR
                        };
                        p.rect_filled(Rect::from_min_size(meter.min + vec2(j as f32 * w, 0.), vec2(w - 2., meter.height())), 0, col);
                    }
                } else {
                    // A one-bar preview of written notes, never synthetic audio levels.
                    let steps = sec.bar.clamp(1, 32);
                    let w = meter.width() / steps as f32;
                    for j in 0..steps {
                        let note = view::cell(song, sec, i, j, alt, hz);
                        let col = match note.kind {
                            CellKind::Rest => PANEL_HI,
                            CellKind::Hold => RULE_BAR,
                            _ => CYAN,
                        };
                        p.rect_filled(Rect::from_min_size(meter.min + vec2(w * j as f32, 0.), vec2((w - 2.).max(1.), meter.height())), 0, col);
                    }
                }
                let info = Rect::from_min_max(r.min, pos2(r.left() + offsets[4], r.bottom()));
                let res = ui.interact(info, ui.id().with(("track", i)), Sense::click());
                theme::focus(ui, &res);
                if res.on_hover_text(format!("{} · {}\nOpen this track in Pattern", tr.name, inst_name)).clicked() {
self.cursor_track=i;self.track_filter=TrackFilter::All;self.interaction.column_reveal=true;
                    self.cursor_row = step as usize;
                    self.tab = WorkspaceTab::Pattern;
                }
                for (j, (name, active, color)) in [("Mute", muted, RED_LED), ("Solo", solo, AMBER)].into_iter().enumerate() {
                    let b = Rect::from_center_size(r.left_center() + vec2(offsets[4] + 23. + j as f32 * 49., 0.), vec2(46., (row_h-1.).min(28.)));
                    let res = ui.interact(b, ui.id().with(("mix", i, j)), Sense::click());
                    let p = ui.painter();
                    p.rect_filled(
                        b,
                        0,
                        if active {
                            color
                        } else if res.hovered() {
                            RULE
                        } else {
                            PANEL_HI
                        },
                    );
                    p.text(b.center(), Align2::CENTER_CENTER, name, FontId::monospace(14.), if active { VOID } else { INK });
                    theme::focus(ui, &res);
                    if res
                        .on_hover_text(if j == 0 {
                            "Mute or restore this track. Applies on next play if stopped."
                        } else {
                            "Hear only selected tracks. Click again to undo. Applies on next play if stopped."
                        })
                        .clicked()
                    {
                        toggle = Some((i, j));
                    }
                }
            }
        });
        if overview > 0.
            && let Some(to) = section_map(ui, sec, snap, sec_i, overview)
        {
            self.interaction.pending = None;
            if v.playing {
                self.with_engine(|e| e.seek(snap.map_or(0, |s| s.form_pos), to));
            } else {
                self.start_at(0, to);
            }
        }
        if let Some((i, j)) = toggle {
            self.toggle_track(v, i, j == 1);
        }
        if strip > 0. {
            let (r, res) =
                ui.allocate_exact_size(vec2(ui.available_width(), strip), Sense::click());
            if res
                .on_hover_text("Change display: waveform, spectrum or both")
                .clicked()
            {
                self.viz_mode = self.viz_mode.next();
            }
            self.signal(ui, v, r, 1.);
        }
        self.timeline(ui, v);
    }
}

// On tall screens use the remaining rows for a clickable section overview.
fn section_map(
    ui: &mut Ui,
    sec: &crate::seq::SecData,
    snap: Option<&Snap>,
    sec_i: usize,
    height: f32,
) -> Option<u32> {
    use crate::pattern::Step;
    let rows = (sec.bar * sec.bars).max(1);
    let tracks = sec.pats.len().max(1);
    theme::section_bar(ui, "Section notes", Some("Click a beat to play from there"));
    let (r, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height - 34.), Sense::click());
    let p = ui.painter_at(r);
    p.rect_filled(r, 0, WELL);
    let dx = r.width() / rows as f32;
    let dy = r.height() / tracks as f32;
    for bar in 0..sec.bars {
        let x = r.left() + (bar * sec.bar) as f32 * dx;
        p.vline(x, r.y_range(), Stroke::new(1., RULE_BAR));
    }
    for (i, choices) in sec.pats.iter().enumerate() {
        let alt = snap
            .and_then(|s| s.choice.get(sec_i)?.get(i))
            .copied()
            .unwrap_or(0);
        let Some(pattern) = choices.get(alt) else {
            continue;
        };
        let y = r.top() + (i as f32 + 0.5) * dy;
        for (row, note) in pattern.iter().take(rows as usize).enumerate() {
            let color = match note {
                Step::Rest => continue,
                Step::Hold => RULE_BAR,
                Step::Hit { .. } => AMBER,
                Step::Note { .. } => CYAN,
            };
            p.rect_filled(
                Rect::from_min_size(
                    pos2(r.left() + row as f32 * dx, y - dy * 0.22),
                    vec2((dx - 1.).max(1.), dy * 0.44),
                ),
                0,
                color,
            );
        }
    }
    if let Some(s) = snap {
        p.vline(
            r.left() + s.step as f32 * dx,
            r.y_range(),
            Stroke::new(2., PHOSPHOR),
        );
    }
    if let Some(hover) = response.hover_pos() {
        p.vline(hover.x, r.y_range(), Stroke::new(1., INK));
        if response.clicked() {
            return Some((((hover.x - r.left()) / dx) as u32).min(rows - 1));
        }
    }
    None
}
