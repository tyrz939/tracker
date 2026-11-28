//! The window: a pattern grid, an order list, and a scope, in the shape of an old tracker.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui::{
    self, Align, Align2, Button, Color32, FontId, Frame, Margin, Rect, RichText, ScrollArea, Sense,
    Slider, Stroke, Ui, pos2, vec2,
};

use crate::engine::{self, Engine};
use crate::model::Library;
use crate::seq::{Snap, SongData};
use crate::view::{self, CellKind};

const BG: Color32 = Color32::from_rgb(14, 16, 22);
const PANEL: Color32 = Color32::from_rgb(22, 26, 36);
const INK: Color32 = Color32::from_rgb(214, 220, 230);
const DIM: Color32 = Color32::from_rgb(126, 136, 156);
const FAINT: Color32 = Color32::from_rgb(62, 70, 88);
const GOLD: Color32 = Color32::from_rgb(232, 196, 122);
const GOLD_HOT: Color32 = Color32::from_rgb(255, 232, 170);
const CYAN: Color32 = Color32::from_rgb(126, 196, 186);
const GREEN: Color32 = Color32::from_rgb(154, 214, 138);
const SOFT: Color32 = Color32::from_rgb(164, 142, 96);
const PLAY: Color32 = Color32::from_rgb(32, 54, 42);
const BAR_A: Color32 = Color32::from_rgb(16, 19, 28);
const BAR_B: Color32 = Color32::from_rgb(22, 26, 38);

const GUTTER: f32 = 48.0;
/// 11 letters of the pixel font, plus a pad so a name ends before the next column.
const COL: f32 = 148.0;
const ROW_H: f32 = 20.0;
const HEAD_H: f32 = 24.0;
/// The pixel font is drawn on a 5×7 grid. 16px is two points per dot.
const FONT: f32 = 16.0;
const RULE: Color32 = Color32::from_rgb(40, 52, 46);

struct Live {
    engine: Engine,
    scratch: Vec<f32>,
    vu_l: f32,
    vu_r: f32,
    scope: Vec<f32>,
}

struct View {
    snap: Option<Snap>,
    vu_l: f32,
    vu_r: f32,
    scope: Vec<f32>,
    playing: bool,
    master: f32,
}

pub struct App {
    live: Arc<Mutex<Live>>,
    _stream: Option<cpal::Stream>,
    songs: Vec<SongData>,
    hz: Vec<f32>,
    selected: usize,
    follow: bool,
    /// A section to show instead of the playhead, when follow is off.
    browse: Option<usize>,
    audio_error: Option<String>,
}

pub fn run() -> eframe::Result {
    let viewport = egui::ViewportBuilder::default()
        .with_inner_size([1520.0, 880.0])
        .with_min_inner_size([900.0, 580.0])
        .with_title("RT");
    eframe::run_native(
        "RT",
        eframe::NativeOptions {
            viewport,
            ..Default::default()
        },
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    )
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> App {
        theme(&cc.egui_ctx);
        let lib = engine::library();
        let (songs, hz) = compile(&lib);
        let (live, stream, audio_error) = match start_audio(&lib) {
            Ok((live, stream)) => (live, Some(stream), None),
            Err(e) => {
                let engine = Engine::new(&lib, 48_000.0, 1);
                (
                    Arc::new(Mutex::new(Live {
                        engine,
                        scratch: Vec::new(),
                        vu_l: 0.0,
                        vu_r: 0.0,
                        scope: Vec::new(),
                    })),
                    None,
                    Some(e),
                )
            }
        };
        App {
            live,
            _stream: stream,
            songs,
            hz,
            selected: 0,
            follow: true,
            browse: None,
            audio_error,
        }
    }

    fn view(&self) -> View {
        let g = self.live.lock().unwrap_or_else(|p| p.into_inner());
        View {
            snap: g.engine.playhead(),
            vu_l: g.vu_l,
            vu_r: g.vu_r,
            scope: g.scope.clone(),
            playing: g.engine.playing(),
            master: g.engine.master(),
        }
    }

    fn with_engine(&self, f: impl FnOnce(&mut Engine)) {
        let mut g = self.live.lock().unwrap_or_else(|p| p.into_inner());
        f(&mut g.engine);
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        snap_pixel_grid(ui.ctx());
        ui.ctx().request_repaint_after(Duration::from_millis(33));
        let mut v = self.view();
        self.keys(ui.ctx(), &v);

        let panel = Frame::NONE
            .fill(PANEL)
            .stroke(Stroke::new(1.0, Color32::from_rgb(46, 56, 44)))
            .inner_margin(Margin::same(8));
        egui::Panel::top("top")
            .frame(panel)
            .resizable(false)
            .show(ui, |ui| self.top(ui, &v));
        egui::Panel::bottom("transport")
            .frame(panel)
            .resizable(false)
            .show(ui, |ui| self.transport(ui, &mut v));
        egui::Panel::left("songs")
            .frame(panel)
            .default_size(288.0)
            .min_size(260.0)
            .max_size(420.0)
            .show(ui, |ui| self.song_list(ui, &v));
        egui::Panel::right("order")
            .frame(panel)
            .default_size(220.0)
            .min_size(180.0)
            .max_size(300.0)
            .show(ui, |ui| self.order(ui, &v));
        egui::CentralPanel::default()
            .frame(
                Frame::NONE
                    .fill(BG)
                    .stroke(Stroke::new(1.0, Color32::from_rgb(46, 56, 44)))
                    .inner_margin(Margin::same(8)),
            )
            .show(ui, |ui| self.pattern(ui, &v));
    }
}

impl App {
    fn keys(&mut self, ctx: &egui::Context, v: &View) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let mut play = false;
        let mut stop = false;
        let mut toggle = false;
        let mut follow = None;
        let mut move_sel = 0isize;
        let mut jump = None;
        ctx.input(|i| {
            if i.key_pressed(egui::Key::Space) {
                toggle = true;
            }
            if i.key_pressed(egui::Key::Enter) {
                play = true;
            }
            if i.key_pressed(egui::Key::Escape) {
                stop = true;
            }
            if i.key_pressed(egui::Key::F) {
                follow = Some(!self.follow);
            }
            if i.key_pressed(egui::Key::ArrowDown) {
                move_sel = 1;
            }
            if i.key_pressed(egui::Key::ArrowUp) {
                move_sel = -1;
            }
            for (n, key) in [
                egui::Key::Num1,
                egui::Key::Num2,
                egui::Key::Num3,
                egui::Key::Num4,
                egui::Key::Num5,
                egui::Key::Num6,
                egui::Key::Num7,
                egui::Key::Num8,
                egui::Key::Num9,
            ]
            .into_iter()
            .enumerate()
            {
                if i.key_pressed(key) && n < self.songs.len() {
                    jump = Some(n);
                }
            }
        });
        if move_sel != 0 {
            let n = self.songs.len() as isize;
            self.selected = (self.selected as isize + move_sel).rem_euclid(n) as usize;
            self.browse = None;
        }
        if let Some(on) = follow {
            self.follow = on;
            if on {
                self.browse = None;
            }
        }
        if let Some(i) = jump {
            self.selected = i;
            self.browse = None;
            self.follow = true;
            self.with_engine(|e| e.play(i));
        } else if toggle {
            if v.playing {
                stop = true;
            } else {
                play = true;
            }
        }
        if stop {
            self.with_engine(|e| e.stop());
        } else if play {
            let i = self.selected;
            self.follow = true;
            self.browse = None;
            self.with_engine(|e| e.play(i));
        }
    }

    fn top(&mut self, ui: &mut Ui, _v: &View) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("RT").monospace().size(32.0).color(GREEN));
            if let Some(err) = &self.audio_error {
                ui.label(
                    RichText::new(err)
                        .monospace()
                        .size(FONT)
                        .color(Color32::from_rgb(220, 130, 120)),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                let song = &self.songs[self.selected];
                let rate = 3600.0 / song.step_ticks as f32;
                ui.label(
                    RichText::new(format!(
                        "{} {}    {rate:.0}/min    {} / bar",
                        song.key,
                        song.mode.name(),
                        song.bar
                    ))
                    .monospace()
                    .size(FONT)
                    .color(CYAN),
                );
                ui.label(RichText::new(&song.name).monospace().size(FONT).color(GOLD));
            });
        });
    }

    fn song_list(&mut self, ui: &mut Ui, v: &View) {
        ui.label(RichText::new("SONGS").monospace().size(FONT).color(DIM));
        ui.add_space(4.0);
        let playing_song = v.snap.as_ref().filter(|_| v.playing).map(|s| s.song);
        let mut chosen = None;
        let mut played = None;
        let scroll_to_sel = ui.input(|inp| {
            inp.key_pressed(egui::Key::ArrowUp) || inp.key_pressed(egui::Key::ArrowDown)
        });
        let list_h = (ui.available_height() - 150.0).max(120.0);
        ScrollArea::vertical()
            .id_salt("song-list")
            .max_height(list_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (i, song) in self.songs.iter().enumerate() {
                    let resp = row_button(
                        ui,
                        &format!("{i:02}   {}", song.name),
                        self.selected == i,
                        playing_song == Some(i),
                        26.0,
                    );
                    if scroll_to_sel && self.selected == i {
                        resp.scroll_to_me(None);
                    }
                    if resp.double_clicked() {
                        played = Some(i);
                    } else if resp.clicked() {
                        chosen = Some(i);
                    }
                }
            });
        if let Some(i) = played {
            self.selected = i;
            self.browse = None;
            self.follow = true;
            self.with_engine(|e| e.play(i));
        } else if let Some(i) = chosen {
            self.selected = i;
            self.browse = None;
        }
        ui.add_space(8.0);
        ui.separator();
        ui.add_space(6.0);
        for line in [
            "space  play / stop",
            "enter  play",
            "1 – 9  song",
            "↑ ↓  choose",
            "f  follow",
            "esc  stop",
        ] {
            ui.label(RichText::new(line).monospace().size(FONT).color(FAINT));
        }
    }

    fn order(&mut self, ui: &mut Ui, v: &View) {
        let song = &self.songs[self.selected];
        let snap = v
            .snap
            .as_ref()
            .filter(|s| s.song == self.selected && v.playing);
        let form_ix = snap
            .map(|s| s.form)
            .unwrap_or(0)
            .min(song.forms.len().saturating_sub(1));
        let form = song.forms.get(form_ix).cloned().unwrap_or_default();
        ui.label(RichText::new("ORDER").monospace().size(FONT).color(DIM));
        ui.add_space(2.0);
        ui.label(
            RichText::new(format!(
                "take {}/{}{}",
                form_ix + 1,
                song.forms.len().max(1),
                snap.map(|s| format!("   loop {}", s.loop_n + 1))
                    .unwrap_or_default()
            ))
            .monospace()
            .size(FONT)
            .color(DIM),
        );
        ui.add_space(4.0);
        let shown = self.shown_section(v);
        let mut jump = None;
        for (i, &sec) in form.iter().enumerate() {
            let name = song
                .sections
                .get(sec)
                .map(|s| s.name.as_str())
                .unwrap_or("—");
            let here = snap.is_some_and(|s| s.form_pos == i);
            let looking = !self.follow && shown == sec;
            let resp = row_button(ui, &format!("{i:02}   {name}"), looking || here, here, 24.0);
            if resp.clicked() {
                jump = Some(sec);
            }
        }
        if let Some(sec) = jump {
            self.browse = Some(sec);
            self.follow = false;
        }
        ui.add_space(10.0);
        ui.separator();
        ui.add_space(6.0);
        ui.label(RichText::new("PATTERN").monospace().size(FONT).color(DIM));
        ui.add_space(4.0);
        for (text, color) in [
            ("···   rest", FAINT),
            ("---   hold", DIM),
            ("D-5   note", GOLD),
            ("Dm    chord", GREEN),
            ("~     drift", CYAN),
        ] {
            ui.label(RichText::new(text).monospace().size(FONT).color(color));
        }
        ui.add_space(8.0);
        if let Some(s) = snap {
            ui.label(
                RichText::new(format!("{} voices", s.voices))
                    .monospace()
                    .size(FONT)
                    .color(DIM),
            );
        }
    }

    fn pattern(&mut self, ui: &mut Ui, v: &View) {
        let song_i = self.selected;
        let song = &self.songs[song_i];
        let sec_i = self.shown_section(v);
        let Some(sec) = song.sections.get(sec_i) else {
            ui.label("This song has no section.");
            return;
        };
        let live = v.snap.as_ref().filter(|s| s.song == song_i && v.playing);
        let rows = (sec.bars * song.bar) as usize;
        let play_row = live
            .filter(|s| s.section == sec_i)
            .map(|s| s.step as usize)
            .filter(|r| *r < rows);

        ui.horizontal(|ui| {
            ui.label(RichText::new(&sec.name).monospace().size(FONT).color(GREEN));
            ui.label(
                RichText::new(format!("{} bars", sec.bars))
                    .monospace()
                    .size(FONT)
                    .color(DIM),
            );
            ui.label(
                RichText::new(&sec.chords_text)
                    .monospace()
                    .size(FONT)
                    .color(CYAN),
            );
            if !self.follow {
                if ui
                    .add(Button::new(RichText::new("follow").monospace().color(GOLD)))
                    .clicked()
                {
                    self.follow = true;
                    self.browse = None;
                }
            }
        });
        ui.add_space(4.0);

        let avail_h = ui.available_height();
        let cols = song.tracks.len();
        let width = GUTTER + cols as f32 * COL;
        ScrollArea::horizontal()
            .id_salt("pat-x")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_min_size(vec2(width, avail_h));
                self.channel_head(ui, song, sec_i, live, width);
                let grid_h = (avail_h - HEAD_H - 8.0).max(40.0);
                ScrollArea::vertical()
                    .id_salt("pat-y")
                    .max_height(grid_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let (rect, _) = ui
                            .allocate_exact_size(vec2(width, rows as f32 * ROW_H), Sense::hover());
                        self.paint_rows(ui, rect, song, sec_i, rows, play_row, live);
                    });
            });
    }

    fn channel_head(
        &self,
        ui: &mut Ui,
        song: &SongData,
        sec_i: usize,
        snap: Option<&Snap>,
        width: f32,
    ) {
        let (rect, _) = ui.allocate_exact_size(vec2(width, HEAD_H), Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, 0.0, Color32::from_rgb(16, 20, 28));
        p.line_segment(
            [rect.left_bottom(), rect.right_bottom()],
            Stroke::new(1.0, Color32::from_rgb(40, 56, 52)),
        );
        column_rules(p, rect, song.tracks.len());
        p.text(
            pos2(rect.left() + 8.0, rect.center().y),
            Align2::LEFT_CENTER,
            "ROW",
            FontId::monospace(FONT),
            FAINT,
        );
        let sec = &song.sections[sec_i];
        for i in 0..song.tracks.len() {
            let x = rect.left() + GUTTER + i as f32 * COL;
            let alts = sec.tokens.get(i).map(Vec::len).unwrap_or(0);
            let alt = snap
                .and_then(|s| s.choice.get(sec_i).and_then(|c| c.get(i)).copied())
                .unwrap_or(0);
            let col = Rect::from_min_size(pos2(x, rect.top()), vec2(COL, HEAD_H));
            p.with_clip_rect(col).text(
                pos2(x + 4.0, rect.center().y),
                Align2::LEFT_CENTER,
                format!("{:02}", i + 1),
                FontId::monospace(FONT),
                INK,
            );
            if alts > 1 {
                p.with_clip_rect(col).text(
                    pos2(x + COL - 4.0, rect.center().y),
                    Align2::RIGHT_CENTER,
                    format!("{}/{}", alt.min(alts - 1) + 1, alts),
                    FontId::monospace(FONT),
                    DIM,
                );
            }
        }
    }

    fn paint_rows(
        &self,
        ui: &mut Ui,
        rect: Rect,
        song: &SongData,
        sec_i: usize,
        rows: usize,
        play_row: Option<usize>,
        snap: Option<&Snap>,
    ) {
        let p = ui.painter();
        let sec = &song.sections[sec_i];
        let bar = song.bar.max(1) as usize;
        if let Some(row) = play_row.filter(|_| self.follow) {
            let y = rect.top() + row as f32 * ROW_H;
            ui.scroll_to_rect(
                Rect::from_min_size(pos2(rect.left(), y), vec2(10.0, ROW_H)),
                Some(Align::Center),
            );
        }
        for row in 0..rows {
            let y = rect.top() + row as f32 * ROW_H;
            let row_rect = Rect::from_min_size(pos2(rect.left(), y), vec2(rect.width(), ROW_H));
            let playing = play_row == Some(row);
            let bg = if playing {
                PLAY
            } else if (row / bar).is_multiple_of(2) {
                BAR_A
            } else {
                BAR_B
            };
            p.rect_filled(row_rect, 0.0, bg);
            column_rules(p, row_rect, song.tracks.len());
            if row.is_multiple_of(bar) {
                p.line_segment(
                    [
                        pos2(row_rect.left(), row_rect.top()),
                        pos2(row_rect.right(), row_rect.top()),
                    ],
                    Stroke::new(1.0, Color32::from_rgb(36, 42, 56)),
                );
            }
            let label = if row < 256 {
                format!("{row:02X}")
            } else {
                format!("{row:03X}")
            };
            let num_color = if playing {
                GREEN
            } else if row.is_multiple_of(bar) {
                DIM
            } else {
                FAINT
            };
            p.text(
                pos2(row_rect.left() + 8.0, row_rect.center().y),
                Align2::LEFT_CENTER,
                label,
                FontId::monospace(FONT),
                num_color,
            );
            for (ti, tr) in song.tracks.iter().enumerate() {
                let alt = snap
                    .and_then(|s| s.choice.get(sec_i).and_then(|c| c.get(ti)).copied())
                    .unwrap_or(0);
                let inst_i = snap
                    .and_then(|s| s.inst.get(ti).copied())
                    .or_else(|| tr.insts.first().copied())
                    .unwrap_or(0);
                let hz = self.hz.get(inst_i).copied().unwrap_or(60.0);
                let cell = view::cell(song, sec, ti, row as u32, alt, hz);
                let color = cell_color(cell.kind);
                let x = row_rect.left() + GUTTER + ti as f32 * COL + 4.0;
                let clip = Rect::from_min_size(pos2(x - 2.0, y), vec2(COL - 4.0, ROW_H));
                p.with_clip_rect(clip).text(
                    pos2(x, row_rect.center().y),
                    Align2::LEFT_CENTER,
                    &cell.text,
                    FontId::monospace(FONT),
                    color,
                );
            }
        }
    }

    fn transport(&mut self, ui: &mut Ui, v: &mut View) {
        ui.horizontal(|ui| {
            let playing_this =
                v.playing && v.snap.as_ref().is_some_and(|s| s.song == self.selected);
            if transport_button(ui, "PLAY", playing_this).clicked() {
                let i = self.selected;
                self.follow = true;
                self.browse = None;
                self.with_engine(|e| e.play(i));
            }
            if transport_button(ui, "STOP", false).clicked() {
                self.with_engine(|e| e.stop());
            }
            if transport_button(ui, if self.follow { "FOLLOW" } else { "FREE" }, self.follow)
                .clicked()
            {
                self.follow = !self.follow;
                if self.follow {
                    self.browse = None;
                }
            }
            if transport_button(ui, "NEW TAKE", false).clicked() {
                let i = self.selected;
                self.with_engine(|e| {
                    e.set_seed(e.seed().wrapping_add(1));
                    e.play(i);
                });
                self.follow = true;
                self.browse = None;
            }
            let seed = self
                .live
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .engine
                .seed();
            ui.label(
                RichText::new(format!("seed {seed}"))
                    .monospace()
                    .size(FONT)
                    .color(DIM),
            );
            ui.add_space(12.0);
            let mut vol = v.master;
            ui.add(
                Slider::new(&mut vol, 0.0..=1.0)
                    .text("vol")
                    .fixed_decimals(2),
            );
            if (vol - v.master).abs() > f32::EPSILON {
                self.with_engine(|e| e.set_master(vol));
                v.master = vol;
            }
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            scope(ui, &v.scope);
            ui.add_space(8.0);
            meters(ui, v.vu_l, v.vu_r);
        });
    }

    fn shown_section(&self, v: &View) -> usize {
        let song = &self.songs[self.selected];
        if self.follow
            && let Some(s) = &v.snap
            && s.song == self.selected
            && v.playing
        {
            return s.section.min(song.sections.len().saturating_sub(1));
        }
        if let Some(b) = self.browse
            && b < song.sections.len()
        {
            return b;
        }
        song.forms
            .first()
            .and_then(|f| f.first())
            .copied()
            .unwrap_or(0)
    }
}

fn cell_color(kind: CellKind) -> Color32 {
    match kind {
        CellKind::Rest => FAINT,
        CellKind::Hold => DIM,
        CellKind::Note => GOLD,
        CellKind::Accent => GOLD_HOT,
        CellKind::Soft => SOFT,
        CellKind::Chord => GREEN,
        CellKind::Drift => CYAN,
    }
}

fn row_button(ui: &mut Ui, text: &str, selected: bool, mark: bool, h: f32) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    let bg = if selected {
        Color32::from_rgb(36, 58, 52)
    } else if resp.hovered() {
        Color32::from_rgb(32, 38, 52)
    } else {
        Color32::TRANSPARENT
    };
    let p = ui.painter();
    if bg != Color32::TRANSPARENT {
        p.rect_filled(rect, 0.0, bg);
    }
    if mark {
        p.rect_filled(
            Rect::from_min_size(rect.min, vec2(3.0, rect.height())),
            0.0,
            GREEN,
        );
    }
    let color = if selected { GOLD } else { INK };
    p.with_clip_rect(rect).text(
        pos2(rect.left() + 10.0, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        FontId::monospace(FONT),
        color,
    );
    resp
}

fn transport_button(ui: &mut Ui, label: &str, on: bool) -> egui::Response {
    let text = RichText::new(label)
        .monospace()
        .size(FONT)
        .color(if on { BG } else { GOLD });
    let mut b = Button::new(text);
    if on {
        b = b.fill(GREEN);
    }
    ui.add(b)
}

fn column_rules(p: &egui::Painter, rect: Rect, cols: usize) {
    let stroke = Stroke::new(1.0, RULE);
    for i in 0..=cols {
        let x = (rect.left() + GUTTER + i as f32 * COL).round();
        p.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], stroke);
    }
}

/// Draw at a whole-pixel scale so a 1px rule is one device pixel.
/// Half scales (1.25, 1.5) smear the bitmap. The nearest integer keeps the size.
fn snap_pixel_grid(ctx: &egui::Context) {
    let Some(native) = ctx.native_pixels_per_point() else {
        return;
    };
    let ppp = native.round().max(1.0);
    if (ctx.pixels_per_point() - ppp).abs() > 0.01 {
        ctx.set_pixels_per_point(ppp);
    }
}

fn scope(ui: &mut Ui, samples: &[f32]) {
    let w = (ui.available_width() - 28.0).max(80.0);
    let (rect, _) = ui.allocate_exact_size(vec2(w, 64.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 0.0, Color32::from_rgb(8, 14, 12));
    p.rect_stroke(
        rect,
        0.0,
        Stroke::new(1.0, Color32::from_rgb(46, 72, 52)),
        egui::StrokeKind::Inside,
    );
    let dot = 2.0;
    let mid = (rect.center().y / dot).round() * dot;
    p.line_segment(
        [pos2(rect.left() + 2.0, mid), pos2(rect.right() - 2.0, mid)],
        Stroke::new(1.0, Color32::from_rgb(24, 48, 36)),
    );
    if samples.len() < 2 {
        return;
    }
    let cols = ((rect.width() - 4.0) / dot).floor().max(1.0) as usize;
    let amp = rect.height() * 0.42;
    for i in 0..cols {
        let s = samples[i * (samples.len() - 1) / cols];
        let x = rect.left() + 2.0 + i as f32 * dot;
        let y = ((mid - s.clamp(-1.0, 1.0) * amp) / dot).round() * dot;
        p.rect_filled(Rect::from_min_size(pos2(x, y), vec2(dot, dot)), 0.0, GREEN);
    }
}

fn meters(ui: &mut Ui, l: f32, r: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(18.0, 64.0), Sense::hover());
    let p = ui.painter();
    let gap = 2.0;
    let bw = (rect.width() - gap) / 2.0;
    let seg = 3.0;
    let seg_gap = 1.0;
    let n = ((rect.height() + seg_gap) / (seg + seg_gap))
        .floor()
        .max(1.0) as i32;
    for (i, level) in [l, r].into_iter().enumerate() {
        let x = rect.left() + i as f32 * (bw + gap);
        let lit = (level.sqrt().clamp(0.0, 1.0) * n as f32).round() as i32;
        for s in 0..n {
            let y = rect.bottom() - (s as f32 + 1.0) * (seg + seg_gap) + seg_gap;
            let color = if s >= lit {
                Color32::from_rgb(16, 22, 18)
            } else if s >= n - 2 {
                GOLD
            } else {
                GREEN
            };
            p.rect_filled(Rect::from_min_size(pos2(x, y), vec2(bw, seg)), 0.0, color);
        }
    }
}

fn theme(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "pixel".to_owned(),
        std::sync::Arc::new(
            egui::FontData::from_static(include_bytes!("../fonts/TrackerPixel.ttf")).tweak(
                egui::FontTweak {
                    // The squares already sit on the grid. Hinting nudges them off it.
                    hinting: Some(false),
                    subpixel_binning: Some(false),
                    ..Default::default()
                },
            ),
        ),
    );
    for family in [egui::FontFamily::Monospace, egui::FontFamily::Proportional] {
        fonts
            .families
            .get_mut(&family)
            .expect("egui font family")
            .insert(0, "pixel".to_owned());
    }
    ctx.set_fonts(fonts);

    let mut v = egui::Visuals::dark();
    v.window_fill = PANEL;
    v.panel_fill = PANEL;
    v.extreme_bg_color = BG;
    v.faint_bg_color = Color32::from_rgb(30, 36, 48);
    v.code_bg_color = BG;
    v.override_text_color = Some(INK);
    v.selection.bg_fill = Color32::from_rgb(40, 72, 64);
    v.selection.stroke = Stroke::new(1.0, CYAN);
    v.window_corner_radius = egui::CornerRadius::ZERO;
    v.menu_corner_radius = egui::CornerRadius::ZERO;
    v.window_shadow = egui::Shadow::NONE;
    v.popup_shadow = egui::Shadow::NONE;
    v.window_stroke = Stroke::new(1.0, Color32::from_rgb(46, 56, 44));
    v.widgets.noninteractive.bg_fill = PANEL;
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, DIM);
    v.widgets.inactive.bg_fill = Color32::from_rgb(28, 36, 32);
    v.widgets.inactive.weak_bg_fill = Color32::from_rgb(28, 36, 32);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, GOLD);
    v.widgets.hovered.bg_fill = Color32::from_rgb(40, 52, 44);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(40, 52, 44);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, GOLD_HOT);
    v.widgets.active.bg_fill = Color32::from_rgb(36, 64, 48);
    v.widgets.active.weak_bg_fill = Color32::from_rgb(36, 64, 48);
    v.widgets.active.fg_stroke = Stroke::new(1.0, GREEN);
    v.widgets.open.bg_fill = Color32::from_rgb(28, 36, 32);
    let edge = Stroke::new(1.0, Color32::from_rgb(58, 72, 54));
    for w in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = egui::CornerRadius::ZERO;
        w.bg_stroke = edge;
    }
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, GOLD);
    v.widgets.active.bg_stroke = Stroke::new(1.0, GREEN);
    v.text_options.font_hinting = false;
    v.text_options.subpixel_binning = false;
    ctx.set_visuals(v);
    ctx.style_mut_of(egui::Theme::Dark, |s| {
        s.animation_time = 0.0;
        s.spacing.item_spacing = vec2(8.0, 4.0);
        s.spacing.button_padding = vec2(8.0, 3.0);
        let px = FontId::monospace(FONT);
        s.override_font_id = Some(px.clone());
        for style in [
            egui::TextStyle::Small,
            egui::TextStyle::Body,
            egui::TextStyle::Monospace,
            egui::TextStyle::Button,
            egui::TextStyle::Heading,
        ] {
            s.text_styles.insert(style, px.clone());
        }
    });
}

fn compile(lib: &Library) -> (Vec<SongData>, Vec<f32>) {
    let by_name: std::collections::BTreeMap<&str, usize> = lib
        .instruments
        .iter()
        .enumerate()
        .map(|(i, n)| (n.name.as_str(), i))
        .collect();
    let songs = lib
        .songs
        .iter()
        .map(|s| SongData::new(s, &|n| by_name.get(n).copied().unwrap_or(0)))
        .collect();
    let hz = lib.instruments.iter().map(|i| i.hz).collect();
    (songs, hz)
}

fn start_audio(lib: &Library) -> Result<(Arc<Mutex<Live>>, cpal::Stream), String> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "no output device".to_string())?;
    let range = device
        .supported_output_configs()
        .map_err(|e| e.to_string())?
        .find(|r| r.sample_format() == cpal::SampleFormat::F32)
        .ok_or_else(|| "the output device has no 32-bit float format".to_string())?;
    let min = range.min_sample_rate();
    let max = range.max_sample_rate();
    let rate = if (min..=max).contains(&48_000) {
        48_000
    } else {
        max
    };
    let supported = range.with_sample_rate(rate);
    let sr = supported.sample_rate() as f32;
    let channels = supported.channels() as usize;
    let config: cpal::StreamConfig = supported.into();
    let live = Arc::new(Mutex::new(Live {
        engine: Engine::new(lib, sr, 1),
        scratch: Vec::new(),
        vu_l: 0.0,
        vu_r: 0.0,
        scope: Vec::new(),
    }));
    let audio = Arc::clone(&live);
    let stream = device
        .build_output_stream(
            config,
            move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                let mut g = audio.lock().unwrap_or_else(|p| p.into_inner());
                render_into(&mut g, data, channels);
            },
            |err| eprintln!("audio: {err}"),
            None,
        )
        .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok((live, stream))
}

fn render_into(live: &mut Live, data: &mut [f32], ch: usize) {
    let ch = ch.max(1);
    let frames = data.len() / ch;
    live.scratch.resize(frames * 2, 0.0);
    live.engine.render(&mut live.scratch[..frames * 2]);
    let mut peak_l = 0.0f32;
    let mut peak_r = 0.0f32;
    for i in 0..frames {
        let l = live.scratch[2 * i];
        let r = live.scratch[2 * i + 1];
        peak_l = peak_l.max(l.abs());
        peak_r = peak_r.max(r.abs());
        if ch == 1 {
            data[i] = 0.5 * (l + r);
        } else {
            data[ch * i] = l;
            data[ch * i + 1] = r;
            for c in 2..ch {
                data[ch * i + c] = 0.0;
            }
        }
    }
    live.vu_l = (live.vu_l * 0.9).max(peak_l);
    live.vu_r = (live.vu_r * 0.9).max(peak_r);
    let step = (frames / 120).max(1);
    for i in (0..frames).step_by(step) {
        live.scope
            .push(0.5 * (live.scratch[2 * i] + live.scratch[2 * i + 1]));
    }
    if live.scope.len() > 480 {
        let extra = live.scope.len() - 480;
        live.scope.drain(..extra);
    }
}
