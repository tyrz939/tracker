//! Early-90s Tracker / Demoscene UI: chiseled steel chrome over an audio-reactive demoscene
//! backdrop, live pattern editor, per-channel mixer, Synth Lab, triggered stereo scope,
//! 32-band FFT spectrum analyzer, live QWERTY/piano audition, TOML save/reload, and WAV export.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, Color32, ComboBox, FontId, Frame, Key, Margin, Rect, RichText, ScrollArea,
    Sense, Slider, Stroke, TextEdit, Ui, pos2, vec2,
};

use crate::demo_bg::{self, DemoState};
use crate::editor::{self, History, QWERTY_PIANO};
use crate::engine::{self, Engine, SongBank};
use crate::model::{FilterKind, InstFilter, Library, Mode, TrackKind, VoiceKind};
use crate::seq::{LoopMode, Snap, SongData};
use crate::theme::{
    self, AMBER, AMBER_HOT, BAR_A, BAR_B, BEAT_TINT, COPPER, CURSOR_CELL, CYAN, DIM, EDIT_ROW,
    FAINT, FONT, FONT_SM, INK, MAGENTA, PANEL, PANEL_HI, PHOSPHOR, PLAY_ROW, RED_LED, RULE,
    RULE_BAR, SOFT_NOTE, STEEL, WELL,
};
use crate::va::Wave;
use crate::view::{self, CellKind};

const RING_LEN: usize = 1024;
const GUTTER_W: f32 = 50.0;
const CHORD_W: f32 = 68.0;
const COL_W: f32 = 152.0;
const ROW_H: f32 = 20.0;
const HEAD_H: f32 = 44.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WorkspaceTab {
    Pattern,
    SynthLab,
    Mixer,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VizMode {
    Both,
    Scope,
    Spectrum,
}

impl VizMode {
    fn label(self) -> &'static str {
        match self {
            VizMode::Both => "SCOPE+FFT",
            VizMode::Scope => "SCOPE",
            VizMode::Spectrum => "SPECTRUM",
        }
    }
    fn next(self) -> VizMode {
        match self {
            VizMode::Both => VizMode::Scope,
            VizMode::Scope => VizMode::Spectrum,
            VizMode::Spectrum => VizMode::Both,
        }
    }
}

/// Shared audio thread state: zero-allocation ring buffers and time-constant VU meters.
struct Live {
    engine: Engine,
    scratch: Vec<f32>,
    vu_l: f32,
    vu_r: f32,
    peak_l: f32,
    peak_r: f32,
    ring_l: [f32; RING_LEN],
    ring_r: [f32; RING_LEN],
    ring_pos: usize,
}

/// Single-lock snapshot pulled once per frame by the UI thread.
struct View {
    fallback: bool,
    snap: Option<Snap>,
    vu_l: f32,
    vu_r: f32,
    peak_l: f32,
    peak_r: f32,
    scope_l: Vec<f32>,
    scope_r: Vec<f32>,
    playing: bool,
    paused: bool,
    master: f32,
    seed: u32,
    loop_mode: LoopMode,
    tempo_scale: f32,
    transpose: i32,
    sr: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TrackFilter {
    All,
    Active,
    Bus(usize),
}

const BUS_SHORT: [&str; 6] = ["STR", "WND", "BRS", "CHR", "PRC", "AUX"];

fn bus_color(bus: usize) -> Color32 {
    match bus {
        0 => CYAN,
        1 => PHOSPHOR,
        2 => AMBER,
        3 => MAGENTA,
        4 => RED_LED,
        _ => STEEL,
    }
}

pub struct App {
    live: Arc<Mutex<Live>>,
    _stream: Option<cpal::Stream>,
    /// Source-of-truth library (instruments + editable Song definitions).
    lib: Library,
    /// Compiled songs & instrument hz cache kept in lockstep with `lib` and `engine`.
    songs: Vec<SongData>,
    inst_names: Vec<String>,
    hz: Vec<f32>,
    sketch_dir: Option<PathBuf>,

    // Navigation & playback UI state
    selected: usize,
    bank_filter: Option<SongBank>,
    collapsed_banks: HashSet<SongBank>,
    track_filter: TrackFilter,
    search: String,
    follow: bool,
    browse: Option<usize>,
    tab: WorkspaceTab,
    viz_mode: VizMode,
    stage_mode: bool,
    show_piano: bool,
    raw_view: bool,

    // Pattern editor state
    edit_mode: bool,
    cursor_row: usize,
    cursor_track: usize,
    edit_step: usize,
    edit_octave: i32,
    cell_buf: String,
    cell_buf_key: (usize, usize, usize, usize),
    chords_buf: String,
    chords_buf_key: (usize, usize),
    form_buf: String,
    form_buf_key: (usize, usize),
    history: History,
    dirty_songs: HashSet<usize>,
    held_midi: HashSet<i32>,
    mouse_piano_midi: Option<i32>,

    // Synth Lab state
    selected_inst: usize,
    inst_filter: Option<VoiceKind>,

    // Demoscene backdrop & timing
    demo: DemoState,
    last_frame: Instant,

    // Status & background WAV export
    audio_error: Option<String>,
    status: String,
    status_color: Color32,
    export_status: Arc<Mutex<Option<(String, bool)>>>,
    exporting: bool,
}

pub fn run() -> eframe::Result {
    let viewport = egui::ViewportBuilder::default()
        .with_inner_size([1560.0, 920.0])
        .with_min_inner_size([1024.0, 640.0])
        .with_title("RT // 93 TRACKER");
    eframe::run_native(
        "RT // 93 TRACKER",
        eframe::NativeOptions {
            viewport,
            ..Default::default()
        },
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    )
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> App {
        theme::install(&cc.egui_ctx);
        let (lib, sketch_dir) = engine::library_from_disk_or_builtin();
        let (songs, inst_names, hz) = compile(&lib);
        let (live, stream, audio_error) = match start_audio(&lib) {
            Ok((live, stream)) => (live, Some(stream), None),
            Err(e) => {
                let engine = Engine::new(&lib, 48_000.0, 1);
                (
                    Arc::new(Mutex::new(Live {
                        engine,
                        scratch: Vec::with_capacity(2048),
                        vu_l: 0.0,
                        vu_r: 0.0,
                        peak_l: 0.0,
                        peak_r: 0.0,
                        ring_l: [0.0; RING_LEN],
                        ring_r: [0.0; RING_LEN],
                        ring_pos: 0,
                    })),
                    None,
                    Some(e),
                )
            }
        };
        // Default to the iconic cracktro demo song if available!
        let default_song = songs
            .iter()
            .position(|s| s.name == "demo-01-cracktro")
            .unwrap_or(0);
        let status = if let Some(ref dir) = sketch_dir {
            format!(
                "READY // {} SONGS, {} INSTS (LIVE: {})",
                songs.len(),
                inst_names.len(),
                dir.display()
            )
        } else {
            format!(
                "READY // {} SONGS, {} INSTS (BUILTIN)",
                songs.len(),
                inst_names.len()
            )
        };
        App {
            live,
            _stream: stream,
            lib,
            songs,
            inst_names,
            hz,
            sketch_dir,
            selected: default_song,
            bank_filter: None,
            collapsed_banks: HashSet::new(),
            track_filter: TrackFilter::All,
            search: String::new(),
            follow: true,
            browse: None,
            tab: WorkspaceTab::Pattern,
            viz_mode: VizMode::Both,
            stage_mode: false,
            show_piano: false,
            raw_view: false,
            edit_mode: false,
            cursor_row: 0,
            cursor_track: 0,
            edit_step: 1,
            edit_octave: 4,
            cell_buf: String::new(),
            cell_buf_key: (usize::MAX, 0, 0, 0),
            chords_buf: String::new(),
            chords_buf_key: (usize::MAX, 0),
            form_buf: String::new(),
            form_buf_key: (usize::MAX, 0),
            history: History::default(),
            dirty_songs: HashSet::new(),
            held_midi: HashSet::new(),
            mouse_piano_midi: None,
            selected_inst: 0,
            inst_filter: None,
            demo: DemoState::new(),
            last_frame: Instant::now(),
            audio_error,
            status,
            status_color: PHOSPHOR,
            export_status: Arc::new(Mutex::new(None)),
            exporting: false,
        }
    }

    fn set_status(&mut self, msg: impl Into<String>, color: Color32) {
        self.status = msg.into();
        self.status_color = color;
    }

    /// Pulls all live audio telemetry in ONE brief mutex lock.
    fn view(&self) -> View {
        let g = self.live.lock().unwrap_or_else(|p| p.into_inner());
        let mut scope_l = Vec::with_capacity(RING_LEN);
        let mut scope_r = Vec::with_capacity(RING_LEN);
        let pos = g.ring_pos % RING_LEN;
        scope_l.extend_from_slice(&g.ring_l[pos..]);
        scope_l.extend_from_slice(&g.ring_l[..pos]);
        scope_r.extend_from_slice(&g.ring_r[pos..]);
        scope_r.extend_from_slice(&g.ring_r[..pos]);
        View {
            fallback: !g.engine.asset_errors.is_empty(),
            snap: g.engine.playhead(),
            vu_l: g.vu_l,
            vu_r: g.vu_r,
            peak_l: g.peak_l,
            peak_r: g.peak_r,
            scope_l,
            scope_r,
            playing: g.engine.playing(),
            paused: g.engine.paused(),
            master: g.engine.master(),
            seed: g.engine.seed(),
            loop_mode: g.engine.loop_mode(),
            tempo_scale: g.engine.tempo_scale(),
            transpose: g.engine.transpose(),
            sr: g.engine.sr,
        }
    }

    fn with_engine(&self, f: impl FnOnce(&mut Engine)) {
        let mut g = self.live.lock().unwrap_or_else(|p| p.into_inner());
        f(&mut g.engine);
    }

    /// Recompiles `self.lib.songs[idx]` and hot-pushes it into the audio engine.
    fn commit_song_edit(&mut self, idx: usize) {
        let by_name: BTreeMap<&str, usize> = self
            .lib
            .instruments
            .iter()
            .enumerate()
            .map(|(i, x)| (x.name.as_str(), i))
            .collect();
        let compiled = SongData::new(&self.lib.songs[idx], &|n| {
            by_name.get(n).copied().unwrap_or(0)
        });
        if let Some(slot) = self.songs.get_mut(idx) {
            *slot = compiled.clone();
        }
        self.with_engine(|e| e.update_song(idx, compiled));
        self.dirty_songs.insert(idx);
        self.cell_buf_key.0 = usize::MAX;
        self.chords_buf_key.0 = usize::MAX;
        self.form_buf_key.0 = usize::MAX;
    }

    fn commit_inst_edit(&mut self, idx: usize) {
        if let Some(inst) = self.lib.instruments.get(idx).cloned() {
            if let Some(h) = self.hz.get_mut(idx) {
                *h = inst.hz;
            }
            self.with_engine(|e| e.update_instrument(idx, inst));
        }
    }

    /// Returns the instrument index currently targeted by QWERTY / piano jamming.
    fn active_audition_inst(&self, v: &View) -> usize {
        if self.tab == WorkspaceTab::SynthLab {
            return self
                .selected_inst
                .min(self.lib.instruments.len().saturating_sub(1));
        }
        let song = &self.songs[self.selected];
        if let Some(snap) = v.snap.as_ref().filter(|s| s.song == self.selected)
            && let Some(&inst_i) = snap.inst.get(self.cursor_track)
        {
            return inst_i;
        }
        song.tracks
            .get(self.cursor_track)
            .and_then(|t| t.insts.first().copied())
            .unwrap_or(0)
    }

    fn select_song(&mut self, idx: usize) {
        if idx < self.songs.len() && idx != self.selected {
            self.selected = idx;
            self.browse = None;
            self.cursor_row = 0;
            self.cursor_track = 0;
            self.history.clear();
            self.cell_buf_key.0 = usize::MAX;
            self.chords_buf_key.0 = usize::MAX;
            self.form_buf_key.0 = usize::MAX;
        }
    }

    fn reload_from_disk(&mut self) {
        let dir = self
            .sketch_dir
            .clone()
            .unwrap_or_else(|| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/data/sketch")));
        match engine::library_live(&dir) {
            Ok(lib) => {
                let errs = crate::model::check(&lib);
                if !errs.is_empty() {
                    self.set_status(format!("RELOAD ERR: {}", errs[0]), RED_LED);
                    return;
                }
                let cur_name = self.songs.get(self.selected).map(|s| s.name.clone());
                let (songs, inst_names, hz) = compile(&lib);
                self.with_engine(|e| e.reload_library(&lib));
                self.lib = lib;
                self.songs = songs;
                self.inst_names = inst_names;
                self.hz = hz;
                self.sketch_dir = Some(dir.clone());
                if let Some(name) = cur_name
                    && let Some(pos) = self.songs.iter().position(|s| s.name == name)
                {
                    self.selected = pos;
                } else {
                    self.selected = self.selected.min(self.songs.len().saturating_sub(1));
                }
                self.dirty_songs.clear();
                self.history.clear();
                self.cell_buf_key.0 = usize::MAX;
                self.set_status(
                    format!("RELOADED {} SONGS FROM {}", self.songs.len(), dir.display()),
                    PHOSPHOR,
                );
            }
            Err(e) => {
                self.set_status(format!("RELOAD FAILED: {e}"), RED_LED);
            }
        }
    }

    fn save_current_song(&mut self) {
        let song = &self.lib.songs[self.selected];
        let toml_text = editor::song_to_toml(song);
        let dir = self
            .sketch_dir
            .clone()
            .unwrap_or_else(|| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/data/sketch")));
        let safe_name: String = song
            .name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        let path = dir.join(format!("{safe_name}.toml"));
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.set_status(format!("SAVE ERR: {e}"), RED_LED);
            return;
        }
        match std::fs::write(&path, toml_text) {
            Ok(()) => {
                self.dirty_songs.remove(&self.selected);
                self.set_status(format!("SAVED {}", path.display()), PHOSPHOR);
            }
            Err(e) => {
                self.set_status(format!("SAVE ERR: {e}"), RED_LED);
            }
        }
    }

    fn create_new_song(&mut self) {
        let mut n = 1usize;
        let name = loop {
            let cand = format!("custom-{n:02}");
            if self.lib.songs.iter().all(|s| s.name != cand) {
                break cand;
            }
            n += 1;
        };
        let song = editor::new_song_template(&name, &self.inst_names);
        let by_name: BTreeMap<&str, usize> = self
            .lib
            .instruments
            .iter()
            .enumerate()
            .map(|(i, x)| (x.name.as_str(), i))
            .collect();
        let compiled = SongData::new(&song, &|k| by_name.get(k).copied().unwrap_or(0));
        self.lib.songs.push(song);
        self.songs.push(compiled.clone());
        let idx = self.songs.len() - 1;
        self.with_engine(|e| {
            e.add_song(compiled);
            e.play(idx);
        });
        self.bank_filter = None;
        self.search.clear();
        self.select_song(idx);
        self.dirty_songs.insert(idx);
        self.edit_mode = true;
        self.follow = false;
        self.set_status(
            format!("CREATED {name} // EDIT MODE ON — PRESS QWERTY KEYS TO WRITE NOTES!"),
            AMBER,
        );
    }

    fn start_wav_export(&mut self, seed: u32) {
        if self.exporting {
            return;
        }
        let lib = self.lib.clone();
        let song_idx = self.selected;
        let name = lib.songs[song_idx].name.clone();
        let out_dir = PathBuf::from("exports");
        let out_path = out_dir.join(format!("{name}-s{seed}.wav"));
        let slot = Arc::clone(&self.export_status);
        self.exporting = true;
        self.set_status(
            format!("RENDERING {name} -> {} ...", out_path.display()),
            AMBER,
        );
        std::thread::spawn(move || {
            let mut x = crate::render::play_once(&lib, song_idx, seed);
            let _gain = crate::render::level(&mut x, -15.0, -1.5);
            let result = match crate::render::write_wav(&out_path, &x) {
                Ok(written) => {
                    let st = crate::render::stats(&written);
                    (
                        format!(
                            "EXPORTED {} ({:.1}s // {:.1} LUFS // PEAK {:.1} dBFS)",
                            out_path.display(),
                            st.seconds,
                            st.lufs,
                            st.peak_db
                        ),
                        true,
                    )
                }
                Err(e) => (format!("WAV EXPORT ERR: {e}"), false),
            };
            if let Ok(mut g) = slot.lock() {
                *g = Some(result);
            }
        });
    }

    fn poll_export(&mut self) {
        if !self.exporting {
            return;
        }
        let done = self.export_status.lock().ok().and_then(|mut g| g.take());
        if let Some((msg, ok)) = done {
            self.exporting = false;
            self.set_status(msg, if ok { PHOSPHOR } else { RED_LED });
        }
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

    /// Finds the first order index in the active form that plays `sec_idx`.
    fn order_pos_for_section(&self, v: &View, sec_idx: usize) -> usize {
        let song = &self.songs[self.selected];
        let form_ix = v
            .snap
            .as_ref()
            .filter(|s| s.song == self.selected)
            .map(|s| s.form)
            .unwrap_or(0)
            .min(song.forms.len().saturating_sub(1));
        song.forms
            .get(form_ix)
            .and_then(|f| f.iter().position(|&s| s == sec_idx))
            .unwrap_or(0)
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.poll_export();
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32();
        self.last_frame = now;

        // Smooth 60 FPS for silky demoscene effects and tracker scrolling.
        ui.ctx().request_repaint_after(Duration::from_millis(16));

        let mut v = self.view();
        self.demo
            .update(dt, &v.scope_l, &v.scope_r, v.vu_l, v.vu_r, v.sr);

        // 1. Paint full-window audio-reactive demoscene backdrop on the background layer!
        let screen_rect = ui.max_rect();
        let bg_painter = ui.ctx().layer_painter(egui::LayerId::background());
        self.demo
            .paint_backdrop(&bg_painter, screen_rect, self.stage_mode);

        // Handle keyboard input (transport, cursor, edit mode, QWERTY synth jamming).
        self.handle_keys(ui.ctx(), &v);

        if self.stage_mode {
            self.stage_ui(ui, &mut v);
        } else {
            self.tracker_ui(ui, &mut v);
        }

        // Subtle CRT scanline overlay across the viewport.
        let fg_painter = ui.ctx().layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("crt_scanlines"),
        ));
        self.demo.paint_scanlines(&fg_painter, screen_rect);
    }
}

impl App {
    fn tracker_ui(&mut self, ui: &mut Ui, v: &mut View) {
        let chrome_frame = || {
            Frame::NONE
                .fill(PANEL)
                .stroke(Stroke::new(1.0, theme::BEVEL_HI))
                .inner_margin(Margin::same(6))
        };

        egui::Panel::top("top_bar")
            .frame(chrome_frame())
            .resizable(false)
            .show(ui, |ui| {
                theme::paint_panel_chrome(ui.painter(), ui.max_rect(), PANEL);
                self.top_bar(ui, v);
            });

        egui::Panel::bottom("deck")
            .frame(chrome_frame())
            .resizable(false)
            .show(ui, |ui| {
                theme::paint_panel_chrome(ui.painter(), ui.max_rect(), PANEL);
                self.bottom_deck(ui, v);
            });

        egui::Panel::left("library")
            .frame(chrome_frame())
            .default_size(292.0)
            .min_size(264.0)
            .max_size(390.0)
            .show(ui, |ui| {
                theme::paint_panel_chrome(ui.painter(), ui.max_rect(), PANEL);
                self.song_browser(ui, v);
            });

        egui::Panel::right("order_panel")
            .frame(chrome_frame())
            .default_size(236.0)
            .min_size(214.0)
            .max_size(320.0)
            .show(ui, |ui| {
                theme::paint_panel_chrome(ui.painter(), ui.max_rect(), PANEL);
                self.order_panel(ui, v);
            });

        egui::CentralPanel::default()
            .frame(
                Frame::NONE
                    .fill(Color32::from_rgba_unmultiplied(8, 12, 24, 198))
                    .stroke(Stroke::new(1.0, theme::BEVEL_HI))
                    .inner_margin(Margin::same(6)),
            )
            .show(ui, |ui| {
                self.center_workspace(ui, v);
            });
    }

    /// Full-screen 1993 Cracktro / Demoscene Stage Mode!
    fn stage_ui(&mut self, ui: &mut Ui, v: &mut View) {
        let snap = v
            .snap
            .as_ref()
            .filter(|s| s.song == self.selected && v.playing);
        let scroller_msg = self.scroller_text(v);
        let song_header = {
            let song = &self.songs[self.selected];
            format!(
                "{}  //  {} {}  //  {:.0} BPM",
                song.name.to_uppercase(),
                song.key,
                song.mode.name().to_uppercase(),
                song.bpm() * v.tempo_scale
            )
        };
        let sec_name = snap
            .and_then(|s| self.songs[self.selected].sections.get(s.section))
            .map(|x| x.name.clone())
            .unwrap_or_else(|| "-".into());

        // Top floating demoscene scroller bar.
        egui::Panel::top("stage_top")
            .frame(Frame::NONE.inner_margin(Margin::symmetric(14, 10)))
            .resizable(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("RT // 93  DEMO STAGE")
                            .monospace()
                            .size(20.0)
                            .color(AMBER),
                    );
                    ui.add_space(8.0);
                    let spacing = ui.spacing().item_spacing.x;
                    let right_w = theme::button_width(ui, "TRACKER [F11]", FONT, true).max(46.0)
                        + theme::button_width(ui, self.demo.scene.label(), FONT, true).max(46.0)
                        + theme::button_width(ui, "CRT", FONT, true).max(46.0)
                        + spacing * 4.0
                        + 6.0;
                    let scroller_w = (ui.available_width() - right_w).max(60.0);
                    let (srect, _) = ui.allocate_exact_size(vec2(scroller_w, 28.0), Sense::hover());
                    self.demo
                        .paint_sine_scroller(ui.painter(), srect, &scroller_msg);
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if theme::tracker_button(ui, "TRACKER [F11]", true, CYAN).clicked() {
                            self.stage_mode = false;
                        }
                        if theme::tracker_button(ui, self.demo.scene.label(), false, MAGENTA)
                            .clicked()
                        {
                            self.demo.scene = self.demo.scene.next();
                        }
                        if theme::tracker_button(ui, "CRT", self.demo.scanlines, PHOSPHOR).clicked()
                        {
                            self.demo.scanlines = !self.demo.scanlines;
                        }
                    });
                });
            });

        // Bottom translucent HUD with Spectrum + Triggered Scope + Live Channel Bars + Transport.
        egui::Panel::bottom("stage_hud")
            .frame(
                Frame::NONE
                    .fill(Color32::from_rgba_unmultiplied(8, 12, 26, 206))
                    .stroke(Stroke::new(1.0, theme::BEVEL_HI))
                    .inner_margin(Margin::same(10)),
            )
            .resizable(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let playing_this = v.playing && !v.paused && snap.is_some();
                    if theme::tracker_button(ui, "PLAY", playing_this, PHOSPHOR).clicked() {
                        if v.paused {
                            self.with_engine(|e| e.set_paused(false));
                        } else {
                            let i = self.selected;
                            self.with_engine(|e| e.play(i));
                        }
                    }
                    if theme::tracker_button(ui, "PAUSE", v.paused, AMBER).clicked() {
                        self.with_engine(|e| e.toggle_pause());
                    }
                    if theme::tracker_button(ui, "STOP", false, RED_LED).clicked() {
                        self.with_engine(|e| e.stop());
                    }
                    if theme::tracker_button(ui, "< PREV", false, CYAN).clicked() {
                        let prev = (self.selected + self.songs.len() - 1) % self.songs.len();
                        self.select_song(prev);
                        self.with_engine(|e| e.play(prev));
                    }
                    if theme::tracker_button(ui, "NEXT >", false, CYAN).clicked() {
                        let next = (self.selected + 1) % self.songs.len();
                        self.select_song(next);
                        self.with_engine(|e| e.play(next));
                    }
                    ui.add_space(8.0);
                    let lcd_reserve = if snap.is_some() { 290.0 } else { 0.0 };
                    let hdr_w = (ui.available_width() - lcd_reserve).max(40.0);
                    let fitted_hdr = theme::fit_text(ui, &song_header, FONT_SM, hdr_w - 4.0);
                    let (hr, _) = ui.allocate_exact_size(vec2(hdr_w, 24.0), Sense::hover());
                    ui.painter().with_clip_rect(hr).text(
                        pos2(hr.left(), hr.center().y),
                        Align2::LEFT_CENTER,
                        fitted_hdr,
                        FontId::monospace(FONT_SM),
                        AMBER_HOT,
                    );
                    if let Some(s) = snap {
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            theme::lcd_readout(
                                ui,
                                "ROW",
                                &format!("{:02X}", s.step),
                                PHOSPHOR,
                                84.0,
                            );
                            theme::lcd_readout(ui, "SEC", &sec_name, CYAN, 84.0);
                            theme::lcd_readout(ui, "VCE", &format!("{:02}", s.voices), AMBER, 80.0);
                        });
                    }
                });
                ui.add_space(6.0);
                let avail = ui.available_width();
                ui.horizontal(|ui| {
                    let half = ((avail - 36.0) * 0.5).max(160.0);
                    let (r1, _) = ui.allocate_exact_size(vec2(half, 74.0), Sense::hover());
                    demo_bg::paint_scope(ui.painter(), r1, &v.scope_l, &v.scope_r);
                    let (r2, _) = ui.allocate_exact_size(vec2(half, 74.0), Sense::hover());
                    demo_bg::paint_spectrum(
                        ui.painter(),
                        r2,
                        &self.demo.bands,
                        &self.demo.band_peaks,
                    );
                    let (rvu, _) = ui.allocate_exact_size(vec2(24.0, 74.0), Sense::hover());
                    theme::paint_stereo_vu(ui.painter(), rvu, v.vu_l, v.vu_r, v.peak_l, v.peak_r);
                });
            });

        // Transparent CentralPanel so the unobstructed demoscene shines cleanly!
        egui::CentralPanel::default()
            .frame(Frame::NONE)
            .show(ui, |ui| {
                // Live channel note ticker hovering subtly near the bottom of the stage.
                if let Some(s) = snap {
                    let song = &self.songs[self.selected];
                    let rect = ui.max_rect();
                    let n = song.tracks.len().max(1);
                    let chip_w = ((rect.width() - 40.0) / n as f32).clamp(72.0, 140.0);
                    let total_w = chip_w * n as f32;
                    let x0 = rect.center().x - total_w * 0.5;
                    let y0 = rect.bottom() - 44.0;
                    let p = ui.painter();
                    for (ti, tr) in song.tracks.iter().enumerate() {
                        let r = Rect::from_min_size(
                            pos2(x0 + ti as f32 * chip_w + 2.0, y0),
                            vec2(chip_w - 4.0, 34.0),
                        );
                        let pk = s.track_peaks.get(ti).copied().unwrap_or(0.0);
                        let muted = s.muted.get(ti).copied().unwrap_or(false);
                        theme::draw_bevel(
                            p,
                            r,
                            Color32::from_rgba_unmultiplied(10, 16, 34, 188),
                            true,
                        );
                        p.with_clip_rect(r).text(
                            pos2(r.left() + 6.0, r.top() + 10.0),
                            Align2::LEFT_CENTER,
                            tr.name.to_uppercase(),
                            FontId::monospace(FONT_SM),
                            if muted { FAINT } else { CYAN },
                        );
                        let vu_r = Rect::from_min_size(
                            pos2(r.left() + 5.0, r.bottom() - 10.0),
                            vec2(r.width() - 10.0, 6.0),
                        );
                        theme::paint_channel_vu(p, vu_r, pk, muted);
                    }
                }
            });
    }

    fn scroller_text(&self, v: &View) -> String {
        let song = &self.songs[self.selected];
        let dirty = if self.dirty_songs.contains(&self.selected) {
            " [MODIFIED]"
        } else {
            ""
        };
        format!(
            "*** RT // 93 TRACKER ***  NOW SELECTED: {}{}  ---  {}  ---  KEY: {} {}  ---  {:.0} BPM  ---  {} TRACKS  ---  SEED #{}  ---  PRESS [TAB] TO EDIT PATTERNS, [F11] FOR DEMO STAGE, [SPACE] PLAY/PAUSE, [QWERTY] TO JAM!   ",
            song.name.to_uppercase(),
            dirty,
            song.mood.to_uppercase(),
            song.key,
            song.mode.name().to_uppercase(),
            song.bpm() * v.tempo_scale,
            song.tracks.len(),
            v.seed,
        )
    }

    fn top_bar(&mut self, ui: &mut Ui, v: &View) {
        let snap = v
            .snap
            .as_ref()
            .filter(|s| s.song == self.selected && v.playing);
        let eff_bpm = self.songs[self.selected].bpm() * v.tempo_scale;
        let pos_txt = if let Some(s) = snap {
            let flen = self.songs[self.selected]
                .forms
                .get(s.form)
                .map(|f| f.len())
                .unwrap_or(1)
                .max(1);
            format!("{:02}/{:02}", s.form_pos + 1, flen)
        } else {
            "--/--".into()
        };
        let row_txt = snap
            .map(|s| format!("{:02X}", s.step))
            .unwrap_or_else(|| format!("{:02X}", self.cursor_row));
        let vce_txt = snap
            .map(|s| format!("{:02}", s.voices))
            .unwrap_or_else(|| "00".into());
        let elapsed = snap.map(|s| s.elapsed_s).unwrap_or(0.0);
        let mins = (elapsed as u32) / 60;
        let secs = (elapsed as u32) % 60;
        let scroller_msg = self.scroller_text(v);

        ui.horizontal(|ui| {
            // Iconic early-90s RT logo badge (measured dynamically from real font widths)
            let rt_w = theme::text_size(ui, "RT", 24.0).x;
            let ver_w = theme::text_size(ui, "//93", FONT).x;
            let logo_w = (8.0 + rt_w + 4.0 + ver_w + 8.0).ceil();
            let (logo_r, _) = ui.allocate_exact_size(vec2(logo_w, 28.0), Sense::hover());
            theme::draw_bevel(ui.painter(), logo_r, PANEL_HI, true);
            ui.painter().with_clip_rect(logo_r).text(
                pos2(logo_r.left() + 8.0, logo_r.center().y),
                Align2::LEFT_CENTER,
                "RT",
                FontId::monospace(24.0),
                PHOSPHOR,
            );
            ui.painter().with_clip_rect(logo_r).text(
                pos2(logo_r.left() + 8.0 + rt_w + 4.0, logo_r.center().y + 1.0),
                Align2::LEFT_CENTER,
                "//93",
                FontId::monospace(FONT),
                AMBER,
            );

            // Recessed LCD readouts (auto-widened if label + value need more space)
            theme::lcd_readout(ui, "BPM", &format!("{eff_bpm:03.0}"), AMBER, 84.0);
            theme::lcd_readout(ui, "POS", &pos_txt, CYAN, 96.0);
            theme::lcd_readout(
                ui,
                "ROW",
                &row_txt,
                if snap.is_some() { PHOSPHOR } else { AMBER },
                76.0,
            );
            theme::lcd_readout(ui, "VCE", &vce_txt, MAGENTA, 76.0);
            theme::lcd_readout(ui, "CLK", &format!("{mins:02}:{secs:02}"), STEEL, 96.0);

            // Classic Amiga Sine-Wave Scroller filling the exact remaining middle space!
            let spacing = ui.spacing().item_spacing.x;
            let right_controls_w = theme::button_width(ui, "STAGE", FONT, true).max(46.0)
                + theme::button_width(ui, "CRT", FONT, true).max(46.0)
                + theme::button_width(ui, self.demo.scene.label(), FONT, true).max(46.0)
                + spacing * 4.0
                + 4.0;
            let scroller_w = (ui.available_width() - right_controls_w).max(60.0);
            let (srect, _) = ui.allocate_exact_size(vec2(scroller_w, 28.0), Sense::hover());
            self.demo
                .paint_sine_scroller(ui.painter(), srect, &scroller_msg);

            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if theme::tracker_button(ui, "STAGE", self.stage_mode, MAGENTA).clicked() {
                    self.stage_mode = !self.stage_mode;
                }
                if theme::tracker_button(ui, "CRT", self.demo.scanlines, PHOSPHOR).clicked() {
                    self.demo.scanlines = !self.demo.scanlines;
                }
                if theme::tracker_button(ui, self.demo.scene.label(), false, CYAN).clicked() {
                    self.demo.scene = self.demo.scene.next();
                }
            });
        });

        if let Some(err) = &self.audio_error {
            ui.label(
                RichText::new(format!("AUDIO DEVICE ERROR: {err}"))
                    .monospace()
                    .size(FONT_SM)
                    .color(RED_LED),
            );
        }
    }

    fn visible_tracks(&self, song_i: usize, sec_i: usize) -> Vec<usize> {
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
                TrackFilter::Active => sec
                    .and_then(|s| s.pats.get(ti))
                    .is_some_and(|alts| {
                        alts.iter().any(|p| {
                            p.iter()
                                .any(|st| !matches!(st, crate::pattern::Step::Rest))
                        })
                    }),
            })
            .collect();
        if out.is_empty() {
            (0..n).collect()
        } else {
            out
        }
    }

    fn song_browser(&mut self, ui: &mut Ui, v: &View) {
        theme::section_bar(ui, "MODULES", Some(&format!("{:02}", self.songs.len())));
        ui.add_space(4.0);

        // Count songs per bank for scalable navigation.
        let mut counts: BTreeMap<SongBank, usize> = BTreeMap::new();
        for (i, s) in self.songs.iter().enumerate() {
            *counts.entry(SongBank::for_song(&s.name, i)).or_insert(0) += 1;
        }

        // Bank filter tabs (only show non-empty optional banks like BOOT2 when populated).
        ui.horizontal_wrapped(|ui| {
            let candidates: [(Option<SongBank>, &str); 8] = [
                (None, "ALL"),
                (Some(SongBank::Orch2), "O2"),
                (Some(SongBank::Boot2), "B2"),
                (Some(SongBank::Bootstrap), "BOOT"),
                (Some(SongBank::Sketch), "SKET"),
                (Some(SongBank::Orch), "O1"),
                (Some(SongBank::Demo), "DEMO"),
                (Some(SongBank::Jane), "JANE"),
            ];
            for (bank, lbl) in candidates {
                if let Some(b) = bank
                    && counts.get(&b).copied().unwrap_or(0) == 0
                {
                    continue;
                }
                let n = bank
                    .map(|b| counts.get(&b).copied().unwrap_or(0))
                    .unwrap_or(self.songs.len());
                let text = format!("{lbl} {n}");
                let col = match bank {
                    Some(SongBank::Orch2) => PHOSPHOR,
                    Some(SongBank::Boot2) => AMBER,
                    _ => CYAN,
                };
                if theme::tracker_button_sm(ui, &text, self.bank_filter == bank, col).clicked() {
                    self.bank_filter = bank;
                }
            }
        });

        // Instant search box + Prev/Next song stepper
        ui.horizontal(|ui| {
            ui.label(RichText::new("FLT").monospace().size(FONT_SM).color(DIM));
            ui.add(
                TextEdit::singleline(&mut self.search)
                    .desired_width((ui.available_width() - 78.0).max(56.0))
                    .hint_text("search..."),
            );
            if !self.search.is_empty() && ui.small_button("X").clicked() {
                self.search.clear();
            }
            if theme::tracker_button_sm(ui, "<", false, STEEL).clicked() && !self.songs.is_empty()
            {
                let next = (self.selected + self.songs.len() - 1) % self.songs.len();
                self.select_song(next);
            }
            if theme::tracker_button_sm(ui, ">", false, STEEL).clicked() && !self.songs.is_empty()
            {
                let next = (self.selected + 1) % self.songs.len();
                self.select_song(next);
            }
        });
        ui.add_space(2.0);

        // File ops strip: NEW / SAVE / RELOAD / WAV
        ui.horizontal_wrapped(|ui| {
            if theme::tracker_button_sm(ui, "NEW", false, PHOSPHOR).clicked() {
                self.create_new_song();
            }
            let dirty = self.dirty_songs.contains(&self.selected);
            if theme::tracker_button_sm(ui, if dirty { "SAVE*" } else { "SAVE" }, dirty, AMBER)
                .clicked()
            {
                self.save_current_song();
            }
            if theme::tracker_button_sm(ui, "LOAD", false, CYAN).clicked() {
                self.reload_from_disk();
            }
            if theme::tracker_button_sm(
                ui,
                if self.exporting { "WAV.." } else { "WAV" },
                self.exporting,
                MAGENTA,
            )
            .clicked()
            {
                self.start_wav_export(v.seed);
            }
        });
        ui.add_space(4.0);

        // Scrollable song list (grouped by collapsible bank headers when viewing ALL without search).
        let playing_song = v.snap.as_ref().filter(|_| v.playing).map(|s| s.song);
        let q = self.search.to_lowercase();
        let list_h = (ui.available_height() - 128.0).max(76.0);
        let mut chosen = None;
        let mut played = None;
        let mut toggle_bank: Option<SongBank> = None;
        let scroll_to_sel = !self.edit_mode
            && ui.input(|inp| inp.key_pressed(Key::PageUp) || inp.key_pressed(Key::PageDown));

        let (well_rect, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), list_h), Sense::hover());
        theme::draw_bevel(ui.painter(), well_rect, WELL, false);
        let inner = well_rect.shrink(3.0);
        let grouped = self.bank_filter.is_none() && q.is_empty();
        let bank_order = [
            SongBank::Orch2,
            SongBank::Boot2,
            SongBank::Bootstrap,
            SongBank::Sketch,
            SongBank::Orch,
            SongBank::Demo,
            SongBank::Jane,
            SongBank::Custom,
        ];
        ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
            ScrollArea::vertical()
                .id_salt("song-list")
                .max_height(inner.height())
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let row_tag = |s: &SongData| -> String {
                        let eng = if s.hall.is_some() {
                            "O2"
                        } else if s.stage.is_some() {
                            "H1"
                        } else if s.space {
                            "SP"
                        } else {
                            "FM"
                        };
                        format!("{eng} {:>2}T", s.tracks.len())
                    };
                    if grouped {
                        for bank in bank_order {
                            let members: Vec<usize> = self
                                .songs
                                .iter()
                                .enumerate()
                                .filter(|(i, s)| SongBank::for_song(&s.name, *i) == bank)
                                .map(|(i, _)| i)
                                .collect();
                            if members.is_empty() {
                                continue;
                            }
                            let collapsed = self.collapsed_banks.contains(&bank);
                            let arrow = if collapsed { ">" } else { "v" };
                            let hdr = format!("{arrow} {} ({})", bank.title(), members.len());
                            let (hr, hresp) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 19.0),
                                Sense::click(),
                            );
                            let hp = ui.painter();
                            hp.rect_filled(hr, 0.0, Color32::from_rgb(16, 24, 42));
                            let hdr_col = match bank {
                                SongBank::Orch2 => PHOSPHOR,
                                SongBank::Boot2 => AMBER,
                                _ => CYAN,
                            };
                            let fit = theme::fit_text(ui, &hdr, 11.0, (hr.width() - 8.0).max(20.0));
                            hp.with_clip_rect(hr).text(
                                pos2(hr.left() + 4.0, hr.center().y),
                                Align2::LEFT_CENTER,
                                fit,
                                FontId::monospace(11.0),
                                hdr_col,
                            );
                            if hresp.clicked() {
                                toggle_bank = Some(bank);
                            }
                            if collapsed {
                                continue;
                            }
                            for i in members {
                                let song = &self.songs[i];
                                let is_dirty = self.dirty_songs.contains(&i);
                                let label = if is_dirty {
                                    format!("{i:02} {}*", song.name)
                                } else {
                                    format!("{i:02} {}", song.name)
                                };
                                let resp = song_row(
                                    ui,
                                    &label,
                                    &row_tag(song),
                                    self.selected == i,
                                    playing_song == Some(i),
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
                        }
                    } else {
                        for (i, song) in self.songs.iter().enumerate() {
                            let bank = SongBank::for_song(&song.name, i);
                            if let Some(f) = self.bank_filter
                                && bank != f
                            {
                                continue;
                            }
                            if !q.is_empty()
                                && !song.name.to_lowercase().contains(&q)
                                && !song.mood.to_lowercase().contains(&q)
                            {
                                continue;
                            }
                            let is_dirty = self.dirty_songs.contains(&i);
                            let label = if is_dirty {
                                format!("{i:02} {}*", song.name)
                            } else {
                                format!("{i:02} {}", song.name)
                            };
                            let resp = song_row(
                                ui,
                                &label,
                                &row_tag(song),
                                self.selected == i,
                                playing_song == Some(i),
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
                    }
                });
        });

        if let Some(b) = toggle_bank
            && !self.collapsed_banks.remove(&b)
        {
            self.collapsed_banks.insert(b);
        }

        if let Some(i) = played {
            self.select_song(i);
            self.follow = true;
            self.with_engine(|e| e.play(i));
        } else if let Some(i) = chosen {
            self.select_song(i);
        }

        ui.add_space(6.0);
        // Selected Song Info / Mood Card
        let sec_i = self.shown_section(v);
        let song = &self.songs[self.selected];
        let sec_model = self.lib.songs.get(self.selected).and_then(|s| {
            song.sections
                .get(sec_i)
                .and_then(|sd| s.sections.get(&sd.name))
        });
        let hdr_key = sec_model
            .and_then(|s| s.key.as_deref())
            .unwrap_or(song.key.as_str());
        let hdr_mode = song
            .sections
            .get(sec_i)
            .map(|s| s.mode)
            .unwrap_or(song.mode);
        let hdr_bar = song.sections.get(sec_i).map(|s| s.bar).unwrap_or(song.bar);
        let room_lbl = if song.hall.is_some() {
            if v.fallback { "FALLBACK" } else { "HALL 2" }
        } else if song.stage.is_some() {
            "HALL"
        } else if song.space {
            "SPACE FX"
        } else {
            "ROOM"
        };
        let info_h = ui.available_height().max(72.0);
        let (ir, _) = ui.allocate_exact_size(vec2(ui.available_width(), info_h), Sense::hover());
        theme::draw_bevel(ui.painter(), ir, WELL, false);
        let i_inner = ir.shrink(6.0);
        ui.scope_builder(egui::UiBuilder::new().max_rect(i_inner), |ui| {
            ui.label(
                RichText::new(format!(
                    "{} {}  //  {} ST/B  //  {}",
                    hdr_key,
                    hdr_mode.name().to_uppercase(),
                    hdr_bar,
                    room_lbl
                ))
                .monospace()
                .size(FONT_SM)
                .color(CYAN),
            );
            ui.add_space(2.0);
            ScrollArea::vertical()
                .id_salt("mood-scroll")
                .max_height((i_inner.height() - 22.0).max(20.0))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(&song.mood)
                            .monospace()
                            .size(FONT_SM)
                            .color(STEEL),
                    );
                });
        });
    }

    fn order_panel(&mut self, ui: &mut Ui, v: &View) {
        let song_idx = self.selected;
        let song = &self.songs[song_idx];
        let snap = v.snap.as_ref().filter(|s| s.song == song_idx && v.playing);
        let form_ix = snap
            .map(|s| s.form)
            .unwrap_or(0)
            .min(song.forms.len().saturating_sub(1));
        let form = song.forms.get(form_ix).cloned().unwrap_or_default();

        theme::section_bar(
            ui,
            "ORDER",
            Some(&format!(
                "T{}/{} L{}",
                form_ix + 1,
                song.forms.len().max(1),
                snap.map(|s| s.loop_n + 1).unwrap_or(1)
            )),
        );
        ui.add_space(4.0);

        // Quick section actions: +SEC / DUP / LOOP
        ui.horizontal_wrapped(|ui| {
            if theme::tracker_button_sm(ui, "+SEC", false, PHOSPHOR).clicked() {
                let before = self.lib.songs[song_idx].clone();
                let name = editor::add_blank_section(&mut self.lib.songs[song_idx], 4);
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
                self.set_status(format!("ADDED SECTION {name}"), PHOSPHOR);
            }
            if theme::tracker_button_sm(ui, "DUP", false, CYAN).clicked() {
                let shown = self.shown_section(v);
                if let Some(sec_name) = self.songs[song_idx]
                    .sections
                    .get(shown)
                    .map(|s| s.name.clone())
                {
                    let before = self.lib.songs[song_idx].clone();
                    match editor::duplicate_section(&mut self.lib.songs[song_idx], &sec_name) {
                        Ok(new_name) => {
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
                            self.set_status(format!("DUPLICATED {sec_name} -> {new_name}"), CYAN);
                        }
                        Err(e) => self.set_status(e, RED_LED),
                    }
                }
            }
            let sect_loop = v.loop_mode == LoopMode::LoopSection;
            if theme::tracker_button_sm(ui, "LOOP", sect_loop, AMBER).clicked() {
                let next = if sect_loop {
                    LoopMode::SongDefault
                } else {
                    LoopMode::LoopSection
                };
                self.with_engine(|e| e.set_loop_mode(next));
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
            ui.label(RichText::new("FRM").monospace().size(FONT_SM).color(DIM));
            let resp = ui.add(
                TextEdit::singleline(&mut self.form_buf).desired_width(ui.available_width() - 4.0),
            );
            if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                let before = self.lib.songs[song_idx].clone();
                match editor::set_form(&mut self.lib.songs[song_idx], form_ix, &self.form_buf) {
                    Ok(()) => {
                        self.history.push(before);
                        self.commit_song_edit(song_idx);
                        self.set_status(format!("UPDATED FORM: {}", self.form_buf), PHOSPHOR);
                    }
                    Err(e) => {
                        self.set_status(format!("FORM ERR: {e}"), RED_LED);
                        self.form_buf_key.0 = usize::MAX;
                    }
                }
            }
        });
        ui.add_space(4.0);

        // Order list well
        let shown = self.shown_section(v);
        let list_h = (ui.available_height() - 186.0).max(110.0);
        let (wr, _) = ui.allocate_exact_size(vec2(ui.available_width(), list_h), Sense::hover());
        theme::draw_bevel(ui.painter(), wr, WELL, false);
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
                        let looking = !self.follow && shown == sec_i;
                        let resp = song_row(
                            ui,
                            &format!("{pos:02}  SEC {sec_name}"),
                            &format!("{bars}B"),
                            here || looking,
                            here,
                        );
                        if resp.double_clicked() {
                            click_order = Some((pos, sec_i, true));
                        } else if resp.clicked() {
                            click_order = Some((pos, sec_i, false));
                        }
                    }
                });
        });

        if let Some((pos, sec_i, dbl)) = click_order {
            if v.playing && snap.is_some() {
                self.with_engine(|e| {
                    e.seek(pos, 0);
                    if dbl {
                        e.set_loop_mode(LoopMode::LoopSection);
                    }
                });
                self.follow = true;
                self.browse = None;
            } else if dbl {
                self.follow = true;
                self.browse = None;
                self.with_engine(|e| {
                    e.play_from(song_idx, pos, 0);
                    e.set_loop_mode(LoopMode::LoopSection);
                });
            } else {
                self.browse = Some(sec_i);
                self.follow = false;
                self.cursor_row = 0;
            }
        }

        ui.add_space(6.0);
        theme::section_bar(ui, "FX & KEYS", None);
        ui.add_space(4.0);
        let legend: [(&str, Color32); 9] = [
            ("a47/k24  arpeggio", MAGENTA),
            ("p / u / d  glide/bend", MAGENTA),
            ("v46  vibrato", MAGENTA),
            ("s4 / f4  swell/fade", MAGENTA),
            ("r3  retrigger roll", MAGENTA),
            ("TAB  edit mode", AMBER),
            ("SPACE  play/pause", PHOSPHOR),
            ("F11  demo stage", CYAN),
            ("Z..M / Q..P  jam", STEEL),
        ];
        for (line, col) in legend {
            ui.label(RichText::new(line).monospace().size(FONT_SM).color(col));
        }
    }

    fn center_workspace(&mut self, ui: &mut Ui, v: &View) {
        // Workspace tab bar
        ui.horizontal(|ui| {
            if theme::tracker_button(ui, "1:PATTERN", self.tab == WorkspaceTab::Pattern, CYAN)
                .clicked()
            {
                self.tab = WorkspaceTab::Pattern;
            }
            if theme::tracker_button(ui, "2:SYNTH", self.tab == WorkspaceTab::SynthLab, MAGENTA)
                .clicked()
            {
                self.tab = WorkspaceTab::SynthLab;
            }
            if theme::tracker_button(ui, "3:MIXER", self.tab == WorkspaceTab::Mixer, AMBER)
                .clicked()
            {
                self.tab = WorkspaceTab::Mixer;
            }

            let avail = ui.available_width();
            if avail > 90.0 {
                let song = &self.songs[self.selected];
                let title = format!(
                    "{} // {} {}",
                    song.name.to_uppercase(),
                    song.key,
                    song.mode.name().to_uppercase()
                );
                let fitted = theme::fit_text(ui, &title, FONT_SM, avail - 4.0);
                let (tr, _) = ui.allocate_exact_size(vec2(avail, 24.0), Sense::hover());
                ui.painter().with_clip_rect(tr).text(
                    pos2(tr.right() - 2.0, tr.center().y),
                    Align2::RIGHT_CENTER,
                    fitted,
                    FontId::monospace(FONT_SM),
                    AMBER_HOT,
                );
            }
        });
        ui.add_space(4.0);

        match self.tab {
            WorkspaceTab::Pattern => self.pattern_view(ui, v),
            WorkspaceTab::SynthLab => self.synth_lab_view(ui, v),
            WorkspaceTab::Mixer => self.mixer_view(ui, v),
        }
    }

    fn pattern_view(&mut self, ui: &mut Ui, v: &View) {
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
                RichText::new(format!("SEC {sec_name}"))
                    .monospace()
                    .size(FONT)
                    .color(PHOSPHOR),
            );
            let cur_bars = self.songs[song_i].sections[sec_i].bars;
            if theme::tracker_button_sm(ui, "-", false, STEEL).clicked() && cur_bars > 1 {
                let before = self.lib.songs[song_i].clone();
                if editor::resize_section_bars(&mut self.lib.songs[song_i], &sec_name, cur_bars - 1)
                    .is_ok()
                {
                    self.history.push(before);
                    self.commit_song_edit(song_i);
                }
            }
            ui.label(
                RichText::new(format!("{cur_bars}B"))
                    .monospace()
                    .size(FONT)
                    .color(AMBER),
            );
            if theme::tracker_button_sm(ui, "+", false, STEEL).clicked() && cur_bars < 32 {
                let before = self.lib.songs[song_i].clone();
                if editor::resize_section_bars(&mut self.lib.songs[song_i], &sec_name, cur_bars + 1)
                    .is_ok()
                {
                    self.history.push(before);
                    self.commit_song_edit(song_i);
                }
            }

            ui.add_space(4.0);
            ui.label(RichText::new("CHORDS").monospace().size(FONT_SM).color(DIM));
            if self.chords_buf_key != (song_i, sec_i) {
                self.chords_buf = self.songs[song_i].sections[sec_i].chords_text.clone();
                self.chords_buf_key = (song_i, sec_i);
            }
            let c_resp = ui.add(
                TextEdit::singleline(&mut self.chords_buf)
                    .desired_width(168.0)
                    .text_color(CYAN),
            );
            if c_resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                let before = self.lib.songs[song_i].clone();
                match editor::set_section_chords(
                    &mut self.lib.songs[song_i],
                    &sec_name,
                    &self.chords_buf,
                ) {
                    Ok(()) => {
                        self.history.push(before);
                        self.commit_song_edit(song_i);
                        self.set_status(format!("CHORDS UPDATED: {}", self.chords_buf), PHOSPHOR);
                    }
                    Err(e) => {
                        self.set_status(format!("CHORD ERR: {e}"), RED_LED);
                        self.chords_buf_key.0 = usize::MAX;
                    }
                }
            }

            if theme::tracker_button_sm(ui, "UNDO", self.history.can_undo(), STEEL).clicked()
                && let Some(prev) = self.history.undo(self.lib.songs[song_i].clone())
            {
                self.lib.songs[song_i] = prev;
                self.commit_song_edit(song_i);
            }
            if theme::tracker_button_sm(ui, "REDO", self.history.can_redo(), STEEL).clicked()
                && let Some(next) = self.history.redo(self.lib.songs[song_i].clone())
            {
                self.lib.songs[song_i] = next;
                self.commit_song_edit(song_i);
            }
            if theme::tracker_button_sm(ui, &format!("STP:{}", self.edit_step), false, AMBER)
                .clicked()
            {
                self.edit_step = match self.edit_step {
                    0 => 1,
                    1 => 2,
                    2 => 4,
                    _ => 0,
                };
            }
            if theme::tracker_button_sm(ui, "EDIT", self.edit_mode, RED_LED).clicked() {
                self.edit_mode = !self.edit_mode;
                if self.edit_mode {
                    self.follow = false;
                    self.browse = Some(sec_i);
                }
            }
            if theme::tracker_button_sm(
                ui,
                if self.raw_view { "RAW" } else { "NOTE" },
                self.raw_view,
                CYAN,
            )
            .clicked()
            {
                self.raw_view = !self.raw_view;
            }
        });

        // Quick Cell & Effect Editor bar (always accessible when editing or inspecting a cell)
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
        let key = (song_i, sec_i, self.cursor_track, self.cursor_row);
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
                    "R:{:02X} CH:{:02} {}",
                    self.cursor_row,
                    self.cursor_track + 1,
                    cur_track_name
                ))
                .monospace()
                .size(FONT_SM)
                .color(if self.edit_mode { RED_LED } else { AMBER }),
            );
            let t_resp = ui.add(
                TextEdit::singleline(&mut self.cell_buf)
                    .desired_width(92.0)
                    .text_color(AMBER_HOT),
            );
            if t_resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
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
                                "SET [{:02X} {cur_track_name}] = {}",
                                self.cursor_row, self.cell_buf
                            ),
                            PHOSPHOR,
                        );
                    }
                    Err(e) => {
                        self.set_status(format!("TOKEN ERR: {e}"), RED_LED);
                        self.cell_buf_key.0 = usize::MAX;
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
                    ("@sus", "@sus"),
                    ("@leg", "@leg"),
                    ("@spic", "@spic"),
                    ("@stac", "@stac"),
                    ("@pizz", "@pizz"),
                    ("@trem", "@trem"),
                    ("@marc", "@marc"),
                    ("@roll", "@roll"),
                    ("pp", "e2"),
                    ("mf", "e5"),
                    ("ff", "e7"),
                    ("CLR", ""),
                ]
            } else {
                &[
                    ("ARP", "k24"),
                    ("047", "a47"),
                    ("PRT", "p"),
                    ("LEG", "l"),
                    ("DYN", "e6"),
                    ("STC", "g3"),
                    ("VIB", "v46"),
                    ("UP", "u2"),
                    ("SWL", "s2"),
                    ("FAD", "f2"),
                    ("RTR", "r2"),
                    ("CLR", ""),
                ]
            };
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
                        Err(e) => self.set_status(format!("FX ERR: {e}"), RED_LED),
                    }
                }
            }
        });

        // Orchestral / large-track filter bar (hide silent tracks or focus one choir bus).
        let orchestral_like = self.songs[song_i].hall.is_some()
            || self.songs[song_i].stage.is_some()
            || n_tracks > 8;
        let vis_tracks = self.visible_tracks(song_i, sec_i);
        if orchestral_like {
            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!("VIEW {}/{n_tracks}", vis_tracks.len()))
                        .monospace()
                        .size(FONT_SM)
                        .color(DIM),
                );
                if theme::tracker_button_sm(
                    ui,
                    "ALL",
                    self.track_filter == TrackFilter::All,
                    CYAN,
                )
                .clicked()
                {
                    self.track_filter = TrackFilter::All;
                }
                if theme::tracker_button_sm(
                    ui,
                    "ACTIVE",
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
                        "FALLBACK SYNTH"
                    } else {
                        "PACK OK // HALL 2"
                    };
                    ui.label(
                        RichText::new(badge)
                            .monospace()
                            .size(FONT_SM)
                            .color(if v.fallback { AMBER } else { PHOSPHOR }),
                    );
                }
            });
        }
        ui.add_space(4.0);

        // Pattern Grid Well
        let avail_h = ui.available_height().max(80.0);
        let total_w = GUTTER_W + CHORD_W + vis_tracks.len() as f32 * COL_W;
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
                let grid_h = (avail_h - HEAD_H - 6.0).max(60.0);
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
                                        ((rx - GUTTER_W - CHORD_W) / COL_W).floor() as usize;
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
                        self.paint_pattern_rows(
                            ui,
                            rect,
                            song_i,
                            sec_i,
                            &vis_tracks,
                            rows,
                            play_row,
                            live,
                        );
                    });
            });

        if let Some(ti) = mute_toggle {
            self.with_engine(|e| e.toggle_mute(ti));
        }
        if let Some(ti) = solo_toggle {
            self.with_engine(|e| e.toggle_solo(ti));
        }
        if let Some(row) = jump_to_row {
            let fpos = self.order_pos_for_section(v, sec_i);
            self.cursor_row = row as usize;
            if v.playing && live.is_some() {
                self.with_engine(|e| e.seek(fpos, row));
            } else {
                self.with_engine(|e| e.play_from(song_i, fpos, row));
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
                    self.with_engine(|e| e.play_from(song_i, fpos, row as u32));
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
                    self.with_engine(|e| e.audition_hit(inst_i, midi, 0.7, 160.0));
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_channel_headers(
        &self,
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
        theme::draw_bevel(p, rect, PANEL_HI, true);

        // Gutter & Chord column titles
        p.text(
            pos2(rect.left() + 6.0, rect.center().y),
            Align2::LEFT_CENTER,
            "ROW",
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
            "CHD",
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
            let x = rect.left() + GUTTER_W + CHORD_W + col_i as f32 * COL_W;
            let col_r = Rect::from_min_size(pos2(x, rect.top()), vec2(COL_W, HEAD_H));
            let muted = snap.and_then(|s| s.muted.get(i).copied()).unwrap_or(false);
            let solo = snap.and_then(|s| s.solo.get(i).copied()).unwrap_or(false);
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
                    Rect::from_min_size(pos2(x + 1.0, rect.top() + 1.0), vec2(COL_W - 2.0, 2.0)),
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
                Rect::from_min_size(pos2(x + COL_W - 38.0, rect.top() + 3.0), vec2(16.0, 16.0));
            let s_rect =
                Rect::from_min_size(pos2(x + COL_W - 20.0, rect.top() + 3.0), vec2(16.0, 16.0));

            if let Some(pos) = clicked_pos {
                if m_rect.contains(pos) {
                    *mute_toggle = Some(i);
                } else if s_rect.contains(pos) {
                    *solo_toggle = Some(i);
                } else if col_r.contains(pos) {
                    *mute_toggle = Some(i);
                }
            }
            if let Some(pos) = rclicked_pos
                && col_r.contains(pos)
            {
                *solo_toggle = Some(i);
            }

            // Track number + name
            let name_clip =
                Rect::from_min_size(pos2(x + 4.0, rect.top() + 2.0), vec2(COL_W - 44.0, 18.0));
            let title_col = if muted {
                RED_LED
            } else if solo {
                AMBER_HOT
            } else {
                CYAN
            };
            let name_txt = theme::fit_text(
                ui,
                &format!("{:02} {}", i + 1, tr.name),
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
            theme::draw_bevel(
                p,
                m_rect,
                if muted {
                    Color32::from_rgb(120, 22, 42)
                } else {
                    Color32::from_rgb(18, 24, 44)
                },
                !muted,
            );
            p.text(
                m_rect.center(),
                Align2::CENTER_CENTER,
                "M",
                FontId::monospace(10.0),
                if muted { AMBER_HOT } else { DIM },
            );

            theme::draw_bevel(
                p,
                s_rect,
                if solo {
                    Color32::from_rgb(120, 82, 16)
                } else {
                    Color32::from_rgb(18, 24, 44)
                },
                !solo,
            );
            p.text(
                s_rect.center(),
                Align2::CENTER_CENTER,
                "S",
                FontId::monospace(10.0),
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
                Rect::from_min_size(pos2(x + 4.0, rect.top() + 19.0), vec2(COL_W - 8.0, 15.0));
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
                Rect::from_min_size(pos2(x + 4.0, rect.bottom() - 8.0), vec2(COL_W - 8.0, 5.0));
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
                Rect::from_min_size(pos2(rect.left(), y), vec2(10.0, ROW_H)),
                Some(Align::Center),
            );
        }

        // Viewport culling: only paint visible rows!
        let clip = ui.clip_rect();
        let first_row = (((clip.top() - rect.top()) / ROW_H).floor().max(0.0) as usize).min(rows);
        let last_row = (((clip.bottom() - rect.top()) / ROW_H).ceil().max(0.0) as usize).min(rows);

        let p = ui.painter();
        let cols = vis_tracks.len();

        for row in first_row..last_row {
            let y = rect.top() + row as f32 * ROW_H;
            let row_rect = Rect::from_min_size(pos2(rect.left(), y), vec2(rect.width(), ROW_H));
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
                let x = (rect.left() + GUTTER_W + CHORD_W + i as f32 * COL_W).round();
                p.line_segment(
                    [pos2(x, row_rect.top()), pos2(x, row_rect.bottom())],
                    Stroke::new(1.0, RULE),
                );
            }

            // Row number (hex)
            let label = if row < 256 {
                format!("{row:02X}")
            } else {
                format!("{row:03X}")
            };
            let num_col = if is_play {
                PHOSPHOR
            } else if is_cursor_row {
                AMBER_HOT
            } else if row.is_multiple_of(bar) {
                CYAN
            } else if row.is_multiple_of(beat) {
                STEEL
            } else {
                FAINT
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
                let x = rect.left() + GUTTER_W + CHORD_W + col_i as f32 * COL_W;
                let cell_rect = Rect::from_min_size(pos2(x, y), vec2(COL_W, ROW_H));
                if is_cursor_row && ti == self.cursor_track {
                    p.rect_filled(cell_rect.shrink(1.0), 0.0, CURSOR_CELL);
                    p.rect_stroke(
                        cell_rect.shrink(0.5),
                        0.0,
                        Stroke::new(1.0, if self.edit_mode { RED_LED } else { AMBER }),
                        egui::StrokeKind::Inside,
                    );
                }
                let muted = snap.and_then(|s| s.muted.get(ti).copied()).unwrap_or(false);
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
                    let clip_r = Rect::from_min_size(pos2(x + 4.0, y), vec2(COL_W - 8.0, ROW_H));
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
                    let fx_clip = Rect::from_min_size(pos2(x + 74.0, y), vec2(COL_W - 78.0, ROW_H));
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

    /// Synth Lab: browse all 60+ instruments, tweak parameters live, and audition immediately!
    fn synth_lab_view(&mut self, ui: &mut Ui, _v: &View) {
        let total_w = ui.available_width();
        let total_h = ui.available_height();
        let left_w = 248.0f32.min(total_w * 0.42).max(196.0);

        ui.horizontal_top(|ui| {
            // Left: Instrument list & VoiceKind filter
            ui.allocate_ui_with_layout(
                vec2(left_w, total_h),
                egui::Layout::top_down(Align::LEFT),
                |ui| {
                    theme::section_bar(
                        ui,
                        "INSTRUMENTS",
                        Some(&format!("{}", self.lib.instruments.len())),
                    );
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        let kinds: [(Option<VoiceKind>, &str); 11] = [
                            (None, "ALL"),
                            (Some(VoiceKind::Ens), "ENS"),(Some(VoiceKind::Sample),"SMP"),
                            (Some(VoiceKind::Dx), "DX"),
                            (Some(VoiceKind::Va), "VA"),
                            (Some(VoiceKind::Fm), "FM"),
                            (Some(VoiceKind::Table), "TBL"),
                            (Some(VoiceKind::Pluck), "PLK"),
                            (Some(VoiceKind::Bell), "BEL"),
                            (Some(VoiceKind::Drum), "DRM"),
                            (Some(VoiceKind::Noise), "NSE"),
                        ];
                        for (k, lbl) in kinds {
                            if theme::tracker_button_sm(ui, lbl, self.inst_filter == k, MAGENTA)
                                .clicked()
                            {
                                self.inst_filter = k;
                            }
                        }
                    });
                    ui.add_space(4.0);
                    let list_h = (ui.available_height() - 4.0).max(80.0);
                    let (wr, _) = ui.allocate_exact_size(vec2(left_w, list_h), Sense::hover());
                    theme::draw_bevel(ui.painter(), wr, WELL, false);
                    let inner = wr.shrink(3.0);
                    let mut picked = None;
                    ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
                        ScrollArea::vertical()
                            .id_salt("inst-list")
                            .max_height(inner.height())
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                for (i, inst) in self.lib.instruments.iter().enumerate() {
                                    if let Some(f) = self.inst_filter
                                        && inst.voice != f
                                    {
                                        continue;
                                    }
                                    let resp = song_row(
                                        ui,
                                        &format!("{i:02} {}", inst.name),
                                        voice_tag(inst.voice),
                                        self.selected_inst == i,
                                        false,
                                    );
                                    if resp.clicked() {
                                        picked = Some(i);
                                    }
                                }
                            });
                    });
                    if let Some(i) = picked {
                        self.selected_inst = i;
                        let midi = 12 * (self.edit_octave + 1);
                        self.with_engine(|e| e.audition_hit(i, midi, 0.9, 320.0));
                    }
                },
            );

            ui.add_space(6.0);

            // Right: Live Parameter Editor for the selected instrument
            let right_w = (ui.available_width() - 4.0).max(200.0);
            ui.allocate_ui_with_layout(
                vec2(right_w, total_h),
                egui::Layout::top_down(Align::LEFT),
                |ui| {
                    let idx = self.selected_inst.min(self.lib.instruments.len().saturating_sub(1));
                    let mut changed = false;
                    let mut audition = false;

                    ScrollArea::vertical()
                        .id_salt("synth-params")
                        .max_height(total_h)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let inst = &mut self.lib.instruments[idx];
                            ui.horizontal(|ui| {
                                let btn_w = theme::button_width(ui, "TEST C", FONT, true).max(46.0);
                                let title_w = (ui.available_width() - btn_w - 10.0).max(60.0);
                                let raw_title = format!(
                                    "{} [{}]",
                                    inst.name.to_uppercase(),
                                    voice_tag(inst.voice)
                                );
                                let fitted = theme::fit_text(ui, &raw_title, FONT, title_w);
                                let (tr, _) = ui.allocate_exact_size(vec2(title_w, 24.0), Sense::hover());
                                ui.painter().with_clip_rect(tr).text(
                                    pos2(tr.left(), tr.center().y),
                                    Align2::LEFT_CENTER,
                                    fitted,
                                    FontId::monospace(FONT),
                                    AMBER,
                                );
                                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                    if theme::tracker_button(ui, "TEST C", false, PHOSPHOR).clicked() {
                                        audition = true;
                                    }
                                });
                            });
                            ui.add_space(4.0);

                            // ADSR Envelope + Live Curve Graph
                            theme::section_bar(ui, "AMP ENVELOPE & MIXER", None);
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    changed |= ui
                                        .add(Slider::new(&mut inst.env.a, 0.5..=2000.0).logarithmic(true).text("ATK ms"))
                                        .changed();
                                    changed |= ui
                                        .add(Slider::new(&mut inst.env.d, 10.0..=3000.0).logarithmic(true).text("DEC ms"))
                                        .changed();
                                    changed |= ui
                                        .add(Slider::new(&mut inst.env.s, 0.0..=1.0).text("SUS"))
                                        .changed();
                                    changed |= ui
                                        .add(Slider::new(&mut inst.env.r, 10.0..=4000.0).logarithmic(true).text("REL ms"))
                                        .changed();
                                });
                                ui.add_space(12.0);
                                // Live ADSR curve preview
                                let (er, _) = ui.allocate_exact_size(vec2(170.0, 86.0), Sense::hover());
                                paint_adsr_preview(ui.painter(), er, inst.env);
                                ui.add_space(12.0);
                                ui.vertical(|ui| {
                                    changed |= ui
                                        .add(Slider::new(&mut inst.gain, 0.05..=2.5).text("GAIN"))
                                        .changed();
                                    changed |= ui
                                        .add(Slider::new(&mut inst.send, 0.0..=1.0).text("REVERB"))
                                        .changed();
                                    changed |= ui
                                        .add(Slider::new(&mut inst.echo, 0.0..=1.0).text("ECHO"))
                                        .changed();
                                    changed |= ui
                                        .add(Slider::new(&mut inst.chorus, 0.0..=1.0).text("CHORUS"))
                                        .changed();
                                });
                            });

                            ui.add_space(6.0);
                            // Filter Section
                            theme::section_bar(ui, "STATE-VARIABLE FILTER", None);
                            ui.add_space(4.0);
                            let mut has_flt = inst.filter.is_some();
                            ui.horizontal(|ui| {
                                if theme::tracker_button(ui, if has_flt { "FILTER ON" } else { "FILTER OFF" }, has_flt, CYAN).clicked() {
                                    has_flt = !has_flt;
                                    inst.filter = if has_flt { Some(InstFilter::default()) } else { None };
                                    changed = true;
                                }
                                if let Some(f) = &mut inst.filter {
                                    for (k, lbl) in [(FilterKind::Lp, "LP"), (FilterKind::Bp, "BP"), (FilterKind::Hp, "HP")] {
                                        if theme::tracker_button_sm(ui, lbl, f.kind == k, AMBER).clicked() {
                                            f.kind = k;
                                            changed = true;
                                        }
                                    }
                                }
                            });
                            if let Some(f) = &mut inst.filter {
                                ui.horizontal_wrapped(|ui| {
                                    changed |= ui
                                        .add(Slider::new(&mut f.cutoff, 60.0..=16000.0).logarithmic(true).text("CUT Hz"))
                                        .changed();
                                    changed |= ui
                                        .add(Slider::new(&mut f.q, 0.5..=12.0).text("RES Q"))
                                        .changed();
                                    changed |= ui
                                        .add(Slider::new(&mut f.env, -4.0..=5.0).text("ENV oct"))
                                        .changed();
                                    changed |= ui
                                        .add(Slider::new(&mut f.env_ms, 10.0..=3000.0).logarithmic(true).text("ENV ms"))
                                        .changed();
                                });
                            }

                            ui.add_space(6.0);
                            // Engine-specific synth parameters
                            theme::section_bar(ui, &format!("{} SYNTHESIS ENGINE", voice_tag(inst.voice)), None);
                            ui.add_space(4.0);
                            match inst.voice {
                                VoiceKind::Va => {
                                    ui.horizontal(|ui| {
                                        for (w, lbl) in [
                                            (Wave::Saw, "SAW"),
                                            (Wave::Pulse, "PULSE"),
                                            (Wave::Tri, "TRI"),
                                            (Wave::Sync, "SYNC"),
                                        ] {
                                            if theme::tracker_button(ui, lbl, inst.va.wave == w, MAGENTA).clicked() {
                                                inst.va.wave = w;
                                                changed = true;
                                            }
                                        }
                                    });
                                    ui.horizontal_wrapped(|ui| {
                                        changed |= ui.add(Slider::new(&mut inst.unison, 1..=7).text("UNISON")).changed();
                                        changed |= ui.add(Slider::new(&mut inst.detune, 0.0..=60.0).text("DETUNE c")).changed();
                                        changed |= ui.add(Slider::new(&mut inst.spread, 0.0..=1.0).text("SPREAD")).changed();
                                        changed |= ui.add(Slider::new(&mut inst.pw, 0.0..=0.95).text("PW")).changed();
                                        changed |= ui.add(Slider::new(&mut inst.va.sub, 0.0..=1.0).text("SUB")).changed();
                                        changed |= ui.add(Slider::new(&mut inst.va.noise, 0.0..=1.0).text("NOISE")).changed();
                                    });
                                    if inst.va.wave == Wave::Sync {
                                        ui.horizontal_wrapped(|ui| {
                                            changed |= ui.add(Slider::new(&mut inst.va.sync, 0.0..=36.0).text("SYNC st")).changed();
                                            changed |= ui.add(Slider::new(&mut inst.va.sync_env, -24.0..=36.0).text("SYNC ENV")).changed();
                                            changed |= ui.add(Slider::new(&mut inst.va.sync_ms, 10.0..=2000.0).logarithmic(true).text("SYNC ms")).changed();
                                        });
                                    }
                                }
                                VoiceKind::Fm => {
                                    ui.horizontal_wrapped(|ui| {
                                        changed |= ui.add(Slider::new(&mut inst.ratio, 0.25..=14.0).text("RATIO")).changed();
                                        changed |= ui.add(Slider::new(&mut inst.index, 0.0..=10.0).text("INDEX")).changed();
                                        changed |= ui.add(Slider::new(&mut inst.index_ms, 10.0..=3000.0).logarithmic(true).text("IDX ms")).changed();
                                        changed |= ui.add(Slider::new(&mut inst.index_sustain, 0.0..=1.0).text("IDX SUS")).changed();
                                        changed |= ui.add(Slider::new(&mut inst.feedback, 0.0..=2.0).text("FEEDBK")).changed();
                                    });
                                }
                                VoiceKind::Dx => {
                                    for (oi, op) in inst.ops.iter_mut().enumerate() {
                                        let role = if op.to < 0 {
                                            "CAR -> OUT".to_string()
                                        } else {
                                            format!("MOD -> OP{}", op.to)
                                        };
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(
                                                RichText::new(format!("OP{oi} [{role}]"))
                                                    .monospace()
                                                    .size(FONT_SM)
                                                    .color(if op.to < 0 { PHOSPHOR } else { CYAN }),
                                            );
                                            changed |= ui.add(Slider::new(&mut op.ratio, 0.5..=16.0).text("RAT")).changed();
                                            changed |= ui.add(Slider::new(&mut op.level, 0.0..=5.0).text("LVL")).changed();
                                            changed |= ui.add(Slider::new(&mut op.fb, 0.0..=2.5).text("FB")).changed();
                                        });
                                    }
                                }
                                VoiceKind::Table => {
                                    ui.horizontal_wrapped(|ui| {
                                        changed |= ui.add(Slider::new(&mut inst.partials, 1..=32).text("PARTIALS")).changed();
                                        changed |= ui.add(Slider::new(&mut inst.rolloff, 0.2..=3.0).text("ROLLOFF")).changed();
                                        changed |= ui.add(Slider::new(&mut inst.unison, 1..=7).text("UNISON")).changed();
                                        changed |= ui.add(Slider::new(&mut inst.detune, 0.0..=50.0).text("DETUNE c")).changed();
                                        changed |= ui.add(Slider::new(&mut inst.pw, 0.0..=0.95).text("PW")).changed();
                                        changed |= ui.add(Slider::new(&mut inst.breath, 0.0..=1.0).text("BREATH")).changed();
                                    });
                                }
                                VoiceKind::Pluck => {
                                    ui.horizontal_wrapped(|ui| {
                                        changed |= ui.add(Slider::new(&mut inst.bright, 0.0..=1.0).text("BRIGHT")).changed();
                                        changed |= ui.add(Slider::new(&mut inst.sustain_s, 0.2..=12.0).text("SUST s")).changed();
                                        changed |= ui.add(Slider::new(&mut inst.pick, 0.0..=0.5).text("PICK")).changed();
                                    });
                                }
                                VoiceKind::Drum => {
                                    ui.horizontal_wrapped(|ui| {
                                        changed |= ui.add(Slider::new(&mut inst.hz, 30.0..=440.0).text("HZ")).changed();
                                        changed |= ui.add(Slider::new(&mut inst.drop, 0.0..=36.0).text("DROP st")).changed();
                                        changed |= ui.add(Slider::new(&mut inst.drop_ms, 5.0..=300.0).text("DROP ms")).changed();
                                        changed |= ui.add(Slider::new(&mut inst.click, 0.0..=2.0).text("CLICK")).changed();
                                    });
                                }
                                VoiceKind::Bell => {
                                    ui.horizontal_wrapped(|ui| {
                                        changed |= ui.add(Slider::new(&mut inst.beat, 0.0..=8.0).text("BEAT Hz")).changed();
                                        changed |= ui.add(Slider::new(&mut inst.strike, 0.0..=1.5).text("STRIKE")).changed();
                                    });
                                    ui.label(
                                        RichText::new(format!("{} inharmonic partials active", inst.modes.len()))
                                            .monospace()
                                            .size(FONT_SM)
                                            .color(STEEL),
                                    );
                                }
                                VoiceKind::Noise => {
                                    ui.label(
                                        RichText::new("Filtered pink noise voice — shape with Filter & ADSR above.")
                                            .monospace()
                                            .size(FONT_SM)
                                            .color(STEEL),
                                    );
                                }
                                VoiceKind::Sample=>{if let Some(p)=&inst.sample{ui.label(format!("{} / {}  MIDI {:?}   {}  (scripted legato)",p.pack,p.id,p.range,p.arts.join(" ")));}}
 VoiceKind::Ens => {
                                    ui.horizontal_wrapped(|ui| {
                                        changed |= ui.add(Slider::new(&mut inst.ens.players, 1..=12).text("PLAYERS")).changed();
                                        changed |= ui.add(Slider::new(&mut inst.ens.stagger_ms, 0.0..=100.0).text("STAGGER")).changed();
                                        changed |= ui.add(Slider::new(&mut inst.ens.drift, 0.0..=20.0).text("DRIFT")).changed();
                                        changed |= ui.add(Slider::new(&mut inst.detune, 0.0..=40.0).text("DETUNE")).changed();
                                        changed |= ui.add(Slider::new(&mut inst.spread, 0.0..=1.0).text("SPREAD")).changed();
                                        changed |= ui.add(Slider::new(&mut inst.ens.tilt, 0.0..=24.0).text("TILT")).changed();
                                        changed |= ui.add(Slider::new(&mut inst.ens.bright, 0.0..=2.5).text("BRIGHT")).changed();
                                        changed |= ui.add(Slider::new(&mut inst.breath, 0.0..=0.5).text("BREATH")).changed();
                                    });
                                }
                            }
                            if !inst.body.is_empty() {
                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    changed |= ui
                                        .add(Slider::new(&mut inst.body_mix, 0.0..=1.0).text("BODY MIX"))
                                        .changed();
                                });
                            }
                        });

                    if changed {
                        self.commit_inst_edit(idx);
                    }
                    if audition {
                        let midi = 12 * (self.edit_octave + 1);
                        self.with_engine(|e| e.audition_hit(idx, midi, 0.95, 420.0));
                    }
                },
            );
        });
    }

    /// 90s Mixing Desk + Song Key/Mode/Space FX Rack!
    fn mixer_view(&mut self, ui: &mut Ui, v: &View) {
        let song_i = self.selected;
        let live = v.snap.as_ref().filter(|s| s.song == song_i && v.playing);
        let mut song_changed = false;
        let mut add_trk = false;
        let mut remove_trk: Option<usize> = None;
        let mut toggle_m: Option<usize> = None;
        let mut toggle_s: Option<usize> = None;

        // Song Master & Space FX Rack
        theme::section_bar(ui, "SONG MASTER & SPACE FX RACK", None);
        ui.add_space(4.0);
        {
            let song = &mut self.lib.songs[song_i];
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("KEY").monospace().size(FONT_SM).color(DIM));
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
                ui.label(RichText::new("MODE").monospace().size(FONT_SM).color(DIM));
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
                    song_changed |= ui.add(Slider::new(bpm, 20.0..=300.0).text("BPM")).changed();
                } else {
                    let mut ticks = song.step_ticks;
                    if ui
                        .add(Slider::new(&mut ticks, 3..=30).text("TICKS"))
                        .changed()
                    {
                        song.step_ticks = ticks;
                        song_changed = true;
                    }
                }
                if ui
                    .add(Slider::new(&mut song.gain, 0.3..=2.2).text("GAIN"))
                    .changed()
                {
                    song_changed = true;
                }
                if theme::tracker_button(
                    ui,
                    if song.space { "SPACE FX" } else { "ROOM FX" },
                    song.space,
                    CYAN,
                )
                .clicked()
                {
                    song.space = !song.space;
                    song_changed = true;
                }
                if song.hall.is_some() {
                    ui.label("HALL 2");
                } else {
                    let has_hall = song.stage.is_some();
                    if theme::tracker_button(ui, "HALL", has_hall, AMBER).clicked() {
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
                    song_changed |= ui.checkbox(&mut p.lookahead, "LOOKAHEAD").changed();
                    song_changed |= ui
                        .add(Slider::new(&mut p.human, 0.0..=2.0).text("HUMAN"))
                        .changed();
                    song_changed |= ui
                        .add(Slider::new(&mut p.phrase, 0.0..=1.5).text("PHRASE"))
                        .changed();
                    song_changed |= ui.checkbox(&mut p.vibrato, "VIBRATO").changed();
                });
            }
            if let Some(st) = song
                .hall
                .as_mut()
                .map(|h| &mut h.stage)
                .or(song.stage.as_mut())
            {
                ui.horizontal_wrapped(|ui| {
                    song_changed |= ui
                        .add(Slider::new(&mut st.reverb_s, 0.3..=12.0).text("REV s"))
                        .changed();
                    song_changed |= ui
                        .add(Slider::new(&mut st.size, 0.5..=2.0).text("SIZE"))
                        .changed();
                    song_changed |= ui
                        .add(Slider::new(&mut st.early, 0.0..=2.0).text("EARLY"))
                        .changed();
                    song_changed |= ui
                        .add(Slider::new(&mut st.predelay_ms, 0.0..=120.0).text("PRE ms"))
                        .changed();
                    song_changed |= ui
                        .add(Slider::new(&mut st.wet, 0.0..=1.2).text("WET"))
                        .changed();
                    song_changed |= ui
                        .add(Slider::new(&mut st.width, 0.4..=1.6).text("WIDTH"))
                        .changed();
                    song_changed |= ui
                        .add(
                            Slider::new(&mut st.damp_hz, 2000.0..=16000.0)
                                .logarithmic(true)
                                .text("DAMP Hz"),
                        )
                        .changed();
                });
                // Named room presets matching compose/halls.toml.
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("ROOM").monospace().size(FONT_SM).color(DIM));
                    for (lbl, size, pre, early, wet, width, damp) in [
                        ("CONCERT", 1.0, 15.0, 0.47, 0.64, 1.1, 8200.0),
                        ("ZONE", 1.0, 18.0, 0.50, 0.68, 1.12, 8000.0),
                        ("CHAMBER", 0.90, 12.0, 0.44, 0.50, 1.0, 9000.0),
                        ("TAVERN", 0.70, 7.0, 0.50, 0.36, 0.92, 6400.0),
                        ("CATHEDRAL", 1.18, 24.0, 0.42, 0.78, 1.18, 7200.0),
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
                    song_changed |= ui
                        .add(Slider::new(&mut song.fx.reverb_s, 0.4..=18.0).text("REV s"))
                        .changed();
                    song_changed |= ui
                        .add(Slider::new(&mut song.fx.echo_steps, 0.5..=6.0).text("ECHO st"))
                        .changed();
                    song_changed |= ui
                        .add(Slider::new(&mut song.fx.echo_feedback, 0.0..=0.85).text("ECHO FB"))
                        .changed();
                    song_changed |= ui
                        .add(
                            Slider::new(&mut song.fx.echo_tone, 600.0..=10000.0)
                                .logarithmic(true)
                                .text("ECHO Hz"),
                        )
                        .changed();
                });
            }
        }

        ui.add_space(6.0);
        let mut bus_mute_toggle: Option<usize> = None;
        let mut bus_solo_toggle: Option<usize> = None;
        let show_bus_bar = self.songs[song_i].hall.is_some()
            || self.songs[song_i].stage.is_some()
            || self.songs[song_i].tracks.len() > 8;
        if show_bus_bar {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("CHOIR BUSES")
                        .monospace()
                        .size(FONT_SM)
                        .color(DIM),
                );
                if theme::tracker_button_sm(
                    ui,
                    "ALL",
                    self.track_filter == TrackFilter::All,
                    CYAN,
                )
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
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("CHANNEL MIXER STRIPS")
                    .monospace()
                    .size(FONT)
                    .color(AMBER),
            );
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if theme::tracker_button(ui, "+ ADD TRACK", false, PHOSPHOR).clicked() {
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
        let avail_h = ui.available_height().max(180.0);
        ScrollArea::horizontal()
            .id_salt("mixer-x")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    let n_tr = self.lib.songs[song_i].tracks.len();
                    for &ti in &mixer_tracks {
                        let strip_w = 176.0;
                        let (sr, _) = ui.allocate_exact_size(
                            vec2(strip_w, (avail_h - 14.0).max(240.0)),
                            Sense::hover(),
                        );
                        theme::draw_bevel(ui.painter(), sr, PANEL_HI, true);
                        let inner = sr.shrink(6.0);
                        ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
                            let muted =
                                live.and_then(|s| s.muted.get(ti).copied()).unwrap_or(false);
                            let solo = live.and_then(|s| s.solo.get(ti).copied()).unwrap_or(false);
                            let pk = live
                                .and_then(|s| s.track_peaks.get(ti).copied())
                                .unwrap_or(0.0);
                            let tr = &mut self.lib.songs[song_i].tracks[ti];

                            ui.horizontal(|ui| {
                                let del_w = if n_tr > 1 { 32.0 } else { 0.0 };
                                let hdr_w = (inner.width() - del_w).max(40.0);
                                let hdr_txt = theme::fit_text(
                                    ui,
                                    &format!("{:02} {}", ti + 1, tr.name),
                                    FONT_SM,
                                    hdr_w - 2.0,
                                );
                                let (hr, _) =
                                    ui.allocate_exact_size(vec2(hdr_w, 20.0), Sense::hover());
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
                                            .clicked()
                                    {
                                        remove_trk = Some(ti);
                                    }
                                });
                            });

                            ui.horizontal(|ui| {
                                if theme::tracker_button_sm(ui, "MUTE", muted, RED_LED).clicked() {
                                    toggle_m = Some(ti);
                                }
                                if theme::tracker_button_sm(ui, "SOLO", solo, AMBER).clicked() {
                                    toggle_s = Some(ti);
                                }
                            });
                            ui.add_space(2.0);

                            // Instrument picker
                            ComboBox::from_id_salt(("trk-inst", ti))
                                .width(158.0)
                                .selected_text(&tr.inst)
                                .show_ui(ui, |ui| {
                                    for name in &self.inst_names {
                                        if ui
                                            .selectable_value(&mut tr.inst, name.clone(), name)
                                            .changed()
                                        {
                                            song_changed = true;
                                        }
                                    }
                                });

                            // Track kind
                            ComboBox::from_id_salt(("trk-kind", ti))
                                .width(158.0)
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
                            let vu_h = 54.0;
                            let (vr, _) = ui.allocate_exact_size(vec2(158.0, vu_h), Sense::hover());
                            theme::paint_stereo_vu(ui.painter(), vr, pk, pk, pk, pk);

                            song_changed |= ui
                                .add(Slider::new(&mut tr.vel, 0.0..=1.3).text("VOL"))
                                .changed();
                            song_changed |= ui
                                .add(Slider::new(&mut tr.pan, -1.0..=1.0).text("PAN"))
                                .changed();
                            song_changed |= ui
                                .add(Slider::new(&mut tr.depth, 0.0..=1.0).text("DEP"))
                                .changed();
                            song_changed |= ui
                                .add(Slider::new(&mut tr.gate, 0.1..=1.0).text("GAT"))
                                .changed();
                            song_changed |= ui
                                .add(Slider::new(&mut tr.octave, 0..=7).text("OCT"))
                                .changed();
                        });
                    }
                });
            });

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
                    let cur = e
                        .playhead()
                        .and_then(|s| s.muted.get(ti).copied())
                        .unwrap_or(false);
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
                    let cur = e
                        .playhead()
                        .and_then(|s| s.solo.get(ti).copied())
                        .unwrap_or(false);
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
            self.set_status("ADDED NEW SYNTH TRACK", PHOSPHOR);
        }
        if let Some(ti) = remove_trk {
            let before = self.lib.songs[song_i].clone();
            if let Err(e) = editor::remove_track(&mut self.lib.songs[song_i], ti) {
                self.set_status(e, RED_LED);
            } else {
                self.history.push(before);
                self.commit_song_edit(song_i);
                self.set_status("REMOVED TRACK", AMBER);
            }
        } else if song_changed {
            self.commit_song_edit(song_i);
        }
    }

    fn bottom_deck(&mut self, ui: &mut Ui, v: &mut View) {
        // Row 1: Transport + Playback Controls (splits cleanly into 2 tidy rows on narrow windows)
        let wide_deck = ui.available_width() >= 1460.0;
        ui.horizontal(|ui| {
            let playing_this =
                v.playing && !v.paused && v.snap.as_ref().is_some_and(|s| s.song == self.selected);
            if theme::tracker_button(ui, "PLAY", playing_this, PHOSPHOR).clicked() {
                if v.paused && v.snap.as_ref().is_some_and(|s| s.song == self.selected) {
                    self.with_engine(|e| e.set_paused(false));
                } else {
                    let i = self.selected;
                    self.follow = true;
                    self.browse = None;
                    self.with_engine(|e| e.play(i));
                }
            }
            if theme::tracker_button(ui, "PAUSE", v.paused, AMBER).clicked() && v.playing {
                self.with_engine(|e| e.toggle_pause());
            }
            if theme::tracker_button(ui, "STOP", false, RED_LED).clicked() {
                self.with_engine(|e| {
                    e.stop();
                    e.audition_panic();
                });
            }
            if theme::tracker_button(
                ui,
                &format!("LOOP:{}", v.loop_mode.label()),
                v.loop_mode != LoopMode::SongDefault,
                CYAN,
            )
            .clicked()
            {
                let next = v.loop_mode.next();
                self.with_engine(|e| e.set_loop_mode(next));
            }
            if theme::tracker_button(
                ui,
                if self.follow { "FOLLOW" } else { "FREE" },
                self.follow,
                PHOSPHOR,
            )
            .clicked()
            {
                self.follow = !self.follow;
                if self.follow {
                    self.browse = None;
                }
            }

            // Seed stepper (- / SEED / +)
            if theme::tracker_button_sized(ui, "-", false, STEEL, vec2(22.0, 24.0)).clicked() {
                let i = self.selected;
                let next = v.seed.saturating_sub(1).max(1);
                self.with_engine(|e| {
                    e.set_seed(next);
                    if e.playing() {
                        e.play(i);
                    }
                });
            }
            if theme::tracker_button(ui, &format!("SEED:{}", v.seed), false, AMBER).clicked() {
                let i = self.selected;
                self.with_engine(|e| {
                    e.set_seed(e.seed().wrapping_add(1).max(1));
                    e.play(i);
                });
                self.follow = true;
                self.browse = None;
            }
            if theme::tracker_button_sized(ui, "+", false, STEEL, vec2(22.0, 24.0)).clicked() {
                let i = self.selected;
                self.with_engine(|e| {
                    e.set_seed(e.seed().wrapping_add(1).max(1));
                    if e.playing() {
                        e.play(i);
                    }
                });
            }

            // Clear Mute/Solo button when any channel is muted or soloed
            let any_ms = v
                .snap
                .as_ref()
                .is_some_and(|s| s.muted.iter().any(|&m| m) || s.solo.iter().any(|&x| x));
            if any_ms && theme::tracker_button(ui, "UNMUTE ALL", true, COPPER).clicked() {
                self.with_engine(|e| e.clear_mute_solo());
            }

            if wide_deck {
                ui.add_space(6.0);
                self.deck_sliders_and_modes(ui, v);
            }
        });
        if !wide_deck {
            ui.horizontal_wrapped(|ui| {
                self.deck_sliders_and_modes(ui, v);
            });
        }

        ui.add_space(4.0);

        // Row 2: Triggered Oscilloscope + 32-Band FFT Spectrum + Master Stereo VU
        let avail_w = ui.available_width();
        let vu_w = 24.0;
        let viz_h = 62.0;
        let viz_w = (avail_w - vu_w - 10.0).max(160.0);
        ui.horizontal(|ui| {
            match self.viz_mode {
                VizMode::Both => {
                    let half = (viz_w - 6.0) * 0.5;
                    let (r1, _) = ui.allocate_exact_size(vec2(half, viz_h), Sense::hover());
                    demo_bg::paint_scope(ui.painter(), r1, &v.scope_l, &v.scope_r);
                    let (r2, _) = ui.allocate_exact_size(vec2(half, viz_h), Sense::hover());
                    demo_bg::paint_spectrum(
                        ui.painter(),
                        r2,
                        &self.demo.bands,
                        &self.demo.band_peaks,
                    );
                }
                VizMode::Scope => {
                    let (r1, _) = ui.allocate_exact_size(vec2(viz_w, viz_h), Sense::hover());
                    demo_bg::paint_scope(ui.painter(), r1, &v.scope_l, &v.scope_r);
                }
                VizMode::Spectrum => {
                    let (r2, _) = ui.allocate_exact_size(vec2(viz_w, viz_h), Sense::hover());
                    demo_bg::paint_spectrum(
                        ui.painter(),
                        r2,
                        &self.demo.bands,
                        &self.demo.band_peaks,
                    );
                }
            }
            let (rvu, _) = ui.allocate_exact_size(vec2(vu_w, viz_h), Sense::hover());
            theme::paint_stereo_vu(ui.painter(), rvu, v.vu_l, v.vu_r, v.peak_l, v.peak_r);
        });

        // Optional collapsible interactive 2-octave Pixel Piano Strip for instant jamming!
        if self.show_piano {
            ui.add_space(4.0);
            self.piano_strip(ui, v);
        }

        // Status bar: single allocated full-width strip so left status & right JAM INST never collide or overflow
        ui.add_space(2.0);
        let inst_i = self.active_audition_inst(v);
        let iname = self
            .inst_names
            .get(inst_i)
            .map(String::as_str)
            .unwrap_or("-");
        let jam_txt = format!("JAM INST: {iname} (OCT {})", self.edit_octave);
        let total_w = ui.available_width().max(120.0);
        let (bar_r, _) = ui.allocate_exact_size(vec2(total_w, 16.0), Sense::hover());
        let jam_fitted = theme::fit_text(ui, &jam_txt, FONT_SM, (total_w * 0.45).max(80.0));
        let jam_w = theme::text_size(ui, &jam_fitted, FONT_SM).x + 12.0;
        let status_w = (bar_r.width() - jam_w).max(20.0);
        let fitted_status = theme::fit_text(ui, &self.status, FONT_SM, status_w);
        let p = ui.painter();
        p.with_clip_rect(bar_r).text(
            pos2(bar_r.left(), bar_r.center().y),
            Align2::LEFT_CENTER,
            fitted_status,
            FontId::monospace(FONT_SM),
            self.status_color,
        );
        p.with_clip_rect(bar_r).text(
            pos2(bar_r.right() - 2.0, bar_r.center().y),
            Align2::RIGHT_CENTER,
            jam_fitted,
            FontId::monospace(FONT_SM),
            DIM,
        );
    }

    fn deck_sliders_and_modes(&mut self, ui: &mut Ui, v: &mut View) {
        let mut vol = v.master;
        if ui
            .add(
                Slider::new(&mut vol, 0.0..=1.0)
                    .text("VOL")
                    .fixed_decimals(2),
            )
            .changed()
        {
            self.with_engine(|e| e.set_master(vol));
            v.master = vol;
        }
        let mut spd = (v.tempo_scale * 100.0).round();
        if ui
            .add(
                Slider::new(&mut spd, 50.0..=200.0)
                    .text("SPD%")
                    .fixed_decimals(0),
            )
            .changed()
        {
            self.with_engine(|e| e.set_tempo_scale(spd / 100.0));
        }
        if (v.tempo_scale - 1.0).abs() > 0.01
            && theme::tracker_button_sm(ui, "1X", false, STEEL).clicked()
        {
            self.with_engine(|e| e.set_tempo_scale(1.0));
        }
        let mut xp = v.transpose;
        if ui.add(Slider::new(&mut xp, -12..=12).text("XP")).changed() {
            self.with_engine(|e| e.set_transpose(xp));
        }
        ui.label(
            RichText::new(format!("OCT:{}", self.edit_octave))
                .monospace()
                .size(FONT_SM)
                .color(CYAN),
        );
        if theme::tracker_button(ui, "KEYS", self.show_piano, MAGENTA).clicked() {
            self.show_piano = !self.show_piano;
        }
        if theme::tracker_button(ui, self.viz_mode.label(), false, CYAN).clicked() {
            self.viz_mode = self.viz_mode.next();
        }
    }

    fn piano_strip(&mut self, ui: &mut Ui, v: &View) {
        let base_midi = 12 * (self.edit_octave + 1);
        let white_offsets: [i32; 14] = [0, 2, 4, 5, 7, 9, 11, 12, 14, 16, 17, 19, 21, 23];
        let black_slots: [(usize, i32); 10] = [
            (0, 1),
            (1, 3),
            (3, 6),
            (4, 8),
            (5, 10),
            (7, 13),
            (8, 15),
            (10, 18),
            (11, 20),
            (12, 22),
        ];
        let w = ui.available_width();
        let h = 44.0;
        let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click_and_drag());
        let p = ui.painter();
        theme::draw_bevel(p, rect, WELL, false);
        let inner = rect.shrink(2.0);
        let kw = inner.width() / 14.0;

        let mut hit_midi: Option<i32> = None;
        if resp.is_pointer_button_down_on()
            && let Some(pos) = resp.interact_pointer_pos()
        {
            // Check black keys first (on top)
            for &(wi, semi) in &black_slots {
                let bx = inner.left() + (wi as f32 + 0.65) * kw;
                let br = Rect::from_min_size(
                    pos2(bx, inner.top()),
                    vec2(kw * 0.7, inner.height() * 0.6),
                );
                if br.contains(pos) {
                    hit_midi = Some(base_midi + semi);
                    break;
                }
            }
            if hit_midi.is_none() {
                let wi = ((pos.x - inner.left()) / kw).floor() as isize;
                if (0..14).contains(&wi) {
                    hit_midi = Some(base_midi + white_offsets[wi as usize]);
                }
            }
        }

        if hit_midi != self.mouse_piano_midi {
            if let Some(old) = self.mouse_piano_midi.take() {
                self.with_engine(|e| e.audition_off(old));
            }
            if let Some(m) = hit_midi {
                let inst_i = self.active_audition_inst(v);
                self.with_engine(|e| e.audition_on(inst_i, m, 0.9));
                self.mouse_piano_midi = Some(m);
            }
        }

        // Paint white keys
        for (wi, &semi) in white_offsets.iter().enumerate() {
            let midi = base_midi + semi;
            let active = self.held_midi.contains(&midi) || self.mouse_piano_midi == Some(midi);
            let kr = Rect::from_min_size(
                pos2(inner.left() + wi as f32 * kw, inner.top()),
                vec2(kw - 1.0, inner.height()),
            );
            let fill = if active {
                PHOSPHOR
            } else {
                Color32::from_rgb(198, 212, 238)
            };
            theme::draw_bevel(p, kr, fill, !active);
            if semi % 12 == 0 {
                p.text(
                    pos2(kr.center().x, kr.bottom() - 8.0),
                    Align2::CENTER_CENTER,
                    view::note_name(midi),
                    FontId::monospace(10.0),
                    theme::VOID,
                );
            }
        }
        // Paint black keys
        for &(wi, semi) in &black_slots {
            let midi = base_midi + semi;
            let active = self.held_midi.contains(&midi) || self.mouse_piano_midi == Some(midi);
            let bx = inner.left() + (wi as f32 + 0.65) * kw;
            let br =
                Rect::from_min_size(pos2(bx, inner.top()), vec2(kw * 0.7, inner.height() * 0.6));
            let fill = if active {
                AMBER
            } else {
                Color32::from_rgb(14, 18, 34)
            };
            theme::draw_bevel(p, br, fill, !active);
        }
    }

    fn handle_keys(&mut self, ctx: &egui::Context, v: &View) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let song_i = self.selected;
        let sec_i = self.shown_section(v);
        let rows = self.songs[song_i]
            .sections
            .get(sec_i)
            .map(|s| (s.bars * s.bar.max(1)) as usize)
            .unwrap_or(1);
        let n_tracks = self.songs[song_i].tracks.len().max(1);

        let mut pressed_notes: Vec<i32> = Vec::new();
        let mut released_notes: Vec<i32> = Vec::new();
        let mut action_toggle_play = false;
        let mut action_restart = false;
        let mut action_stop = false;
        let mut action_toggle_edit = false;
        let mut action_toggle_stage = false;
        let mut action_save = false;
        let mut action_reload = false;
        let mut action_undo = false;
        let mut action_redo = false;
        let mut action_clear_cell = false;
        let mut action_hold_cell = false;
        let mut move_row = 0isize;
        let mut move_col = 0isize;
        let mut move_song = 0isize;
        let mut octave_delta = 0i32;

        ctx.input(|inp| {
            let ctrl = inp.modifiers.ctrl || inp.modifiers.command;
            let shift = inp.modifiers.shift;

            if inp.key_pressed(Key::F11) {
                action_toggle_stage = true;
            }
            if inp.key_pressed(Key::Tab) {
                action_toggle_edit = true;
            }
            if inp.key_pressed(Key::Space) {
                if shift {
                    action_restart = true;
                } else {
                    action_toggle_play = true;
                }
            }
            if inp.key_pressed(Key::Escape) {
                action_stop = true;
            }
            if inp.key_pressed(Key::Enter) {
                action_restart = true;
            }
            if ctrl && inp.key_pressed(Key::S) {
                action_save = true;
            }
            if ctrl && inp.key_pressed(Key::R) {
                action_reload = true;
            }
            if ctrl && inp.key_pressed(Key::Z) {
                action_undo = true;
            }
            if ctrl && inp.key_pressed(Key::Y) {
                action_redo = true;
            }
            if inp.key_pressed(Key::OpenBracket) {
                octave_delta = -1;
            }
            if inp.key_pressed(Key::CloseBracket) {
                octave_delta = 1;
            }
            if inp.key_pressed(Key::PageDown) {
                move_song = 1;
            }
            if inp.key_pressed(Key::PageUp) {
                move_song = -1;
            }

            if self.edit_mode || self.tab == WorkspaceTab::Pattern {
                if inp.key_pressed(Key::ArrowDown) {
                    move_row = 1;
                }
                if inp.key_pressed(Key::ArrowUp) {
                    move_row = -1;
                }
                if inp.key_pressed(Key::ArrowRight) {
                    move_col = 1;
                }
                if inp.key_pressed(Key::ArrowLeft) {
                    move_col = -1;
                }
            }

            if self.edit_mode {
                if inp.key_pressed(Key::Delete)
                    || inp.key_pressed(Key::Backspace)
                    || inp.key_pressed(Key::Period)
                {
                    action_clear_cell = true;
                }
                if inp.key_pressed(Key::Minus) {
                    action_hold_cell = true;
                }
            } else if !ctrl && inp.key_pressed(Key::F) {
                self.follow = !self.follow;
                if self.follow {
                    self.browse = None;
                }
            }

            // QWERTY Piano: active in Edit Mode OR Synth Lab OR whenever Piano Strip is open!
            let piano_active =
                !ctrl && (self.edit_mode || self.tab == WorkspaceTab::SynthLab || self.show_piano);
            if piano_active {
                let base = 12 * (self.edit_octave + 1);
                for &(key, semi) in QWERTY_PIANO {
                    let midi = base + semi;
                    if inp.key_pressed(key) && !self.held_midi.contains(&midi) {
                        pressed_notes.push(midi);
                    }
                    if inp.key_released(key) && self.held_midi.contains(&midi) {
                        released_notes.push(midi);
                    }
                }
            }
        });

        if action_toggle_stage {
            self.stage_mode = !self.stage_mode;
        }
        if action_toggle_edit {
            self.edit_mode = !self.edit_mode;
            if self.edit_mode {
                self.tab = WorkspaceTab::Pattern;
                self.follow = false;
                self.browse = Some(sec_i);
                self.set_status(
                    "EDIT MODE ON // QWERTY ENTERS NOTES, '.' REST, '-' HOLD, '['/']' OCTAVE",
                    RED_LED,
                );
            } else {
                self.set_status("EDIT MODE OFF", STEEL);
            }
        }
        if octave_delta != 0 {
            self.edit_octave = (self.edit_octave + octave_delta).clamp(1, 6);
            self.set_status(format!("KEYBOARD OCTAVE: {}", self.edit_octave), CYAN);
        }
        if action_save {
            self.save_current_song();
        }
        if action_reload {
            self.reload_from_disk();
        }
        if action_undo && let Some(prev) = self.history.undo(self.lib.songs[song_i].clone()) {
            self.lib.songs[song_i] = prev;
            self.commit_song_edit(song_i);
            self.set_status("UNDO", AMBER);
        }
        if action_redo && let Some(next) = self.history.redo(self.lib.songs[song_i].clone()) {
            self.lib.songs[song_i] = next;
            self.commit_song_edit(song_i);
            self.set_status("REDO", AMBER);
        }

        if move_song != 0 {
            let n = self.songs.len() as isize;
            let next = (self.selected as isize + move_song).rem_euclid(n) as usize;
            self.select_song(next);
        }
        if move_row != 0 {
            self.cursor_row =
                (self.cursor_row as isize + move_row).rem_euclid(rows as isize) as usize;
        }
        if move_col != 0 {
            self.cursor_track =
                (self.cursor_track as isize + move_col).rem_euclid(n_tracks as isize) as usize;
        }

        if action_stop {
            self.with_engine(|e| {
                e.stop();
                e.audition_panic();
            });
            self.held_midi.clear();
        } else if action_restart {
            self.follow = true;
            self.browse = None;
            self.with_engine(|e| e.play(song_i));
        } else if action_toggle_play {
            if v.playing && v.snap.as_ref().is_some_and(|s| s.song == song_i) {
                self.with_engine(|e| e.toggle_pause());
            } else {
                self.follow = true;
                self.browse = None;
                self.with_engine(|e| e.play(song_i));
            }
        }

        // Pattern cell clear / hold shortcuts in Edit Mode
        if (action_clear_cell || action_hold_cell)
            && let Some(sec_name) = self.songs[song_i]
                .sections
                .get(sec_i)
                .map(|s| s.name.clone())
            && let Some(tr_name) = self.songs[song_i]
                .tracks
                .get(self.cursor_track)
                .map(|t| t.name.clone())
        {
            let tok = if action_hold_cell { "-" } else { "." };
            let alt = v
                .snap
                .as_ref()
                .filter(|s| s.song == song_i)
                .and_then(|s| {
                    s.choice
                        .get(sec_i)
                        .and_then(|c| c.get(self.cursor_track))
                        .copied()
                })
                .unwrap_or(0);
            let before = self.lib.songs[song_i].clone();
            if editor::set_cell(
                &mut self.lib.songs[song_i],
                &sec_name,
                &tr_name,
                alt,
                self.cursor_row,
                tok,
            )
            .is_ok()
            {
                self.history.push(before);
                self.commit_song_edit(song_i);
                self.cursor_row = (self.cursor_row + self.edit_step) % rows;
            }
        }

        // Handle QWERTY piano press & step-record!
        let inst_i = self.active_audition_inst(v);
        for midi in pressed_notes {
            self.held_midi.insert(midi);
            self.with_engine(|e| e.audition_on(inst_i, midi, 0.9));
            if self.edit_mode
                && self.tab == WorkspaceTab::Pattern
                && let Some(sec) = self.songs[song_i].sections.get(sec_i).cloned()
                && let Some(tr_name) = self.songs[song_i]
                    .tracks
                    .get(self.cursor_track)
                    .map(|t| t.name.clone())
            {
                let tok = view::midi_to_token(
                    midi,
                    &self.songs[song_i],
                    &sec,
                    self.cursor_track,
                    self.cursor_row as u32,
                );
                let alt = v
                    .snap
                    .as_ref()
                    .filter(|s| s.song == song_i)
                    .and_then(|s| {
                        s.choice
                            .get(sec_i)
                            .and_then(|c| c.get(self.cursor_track))
                            .copied()
                    })
                    .unwrap_or(0);
                let before = self.lib.songs[song_i].clone();
                if editor::set_cell(
                    &mut self.lib.songs[song_i],
                    &sec.name,
                    &tr_name,
                    alt,
                    self.cursor_row,
                    &tok,
                )
                .is_ok()
                {
                    self.history.push(before);
                    self.commit_song_edit(song_i);
                    self.set_status(
                        format!(
                            "WROTE {} ({}) AT {:02X} {}",
                            view::note_name(midi),
                            tok,
                            self.cursor_row,
                            tr_name
                        ),
                        PHOSPHOR,
                    );
                    self.cursor_row = (self.cursor_row + self.edit_step) % rows;
                }
            }
        }
        for midi in released_notes {
            self.held_midi.remove(&midi);
            self.with_engine(|e| e.audition_off(midi));
        }
    }
}

fn cell_color(kind: CellKind) -> Color32 {
    match kind {
        CellKind::Rest => FAINT,
        CellKind::Hold => DIM,
        CellKind::Note => CYAN,
        CellKind::Accent => AMBER_HOT,
        CellKind::Soft => SOFT_NOTE,
        CellKind::Chord => PHOSPHOR,
        CellKind::Drift => COPPER,
    }
}

fn voice_tag(v: VoiceKind) -> &'static str {
    match v {
        VoiceKind::Fm => "FM",
        VoiceKind::Table => "TBL",
        VoiceKind::Pluck => "PLK",
        VoiceKind::Bell => "BEL",
        VoiceKind::Drum => "DRM",
        VoiceKind::Noise => "NSE",
        VoiceKind::Dx => "DX6",
        VoiceKind::Va => "VA",
        VoiceKind::Ens => "ENS",
        VoiceKind::Sample => "SMP",
    }
}

fn song_row(
    ui: &mut Ui,
    left: &str,
    right_tag: &str,
    selected: bool,
    playing: bool,
) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 22.0), Sense::click());
    let p = ui.painter();
    let bg = if selected {
        Color32::from_rgba_unmultiplied(36, 62, 108, 220)
    } else if resp.hovered() {
        Color32::from_rgba_unmultiplied(24, 38, 72, 190)
    } else {
        Color32::TRANSPARENT
    };
    if bg != Color32::TRANSPARENT {
        p.rect_filled(rect, 0.0, bg);
    }
    if playing {
        p.rect_filled(
            Rect::from_min_size(rect.min, vec2(4.0, rect.height())),
            0.0,
            PHOSPHOR,
        );
    }
    let tag_w = (theme::text_size(ui, right_tag, 11.0).x + 12.0).max(36.0);
    let text_w = (rect.width() - tag_w - 10.0).max(20.0);
    let text_clip = Rect::from_min_size(
        pos2(rect.left() + 8.0, rect.top()),
        vec2(text_w, rect.height()),
    );
    let fitted_left = theme::fit_text(ui, left, FONT_SM, text_w - 2.0);
    p.with_clip_rect(text_clip).text(
        pos2(rect.left() + 8.0, rect.center().y),
        Align2::LEFT_CENTER,
        fitted_left,
        FontId::monospace(FONT_SM),
        if playing {
            PHOSPHOR
        } else if selected {
            AMBER_HOT
        } else {
            INK
        },
    );
    p.with_clip_rect(rect).text(
        pos2(rect.right() - 5.0, rect.center().y),
        Align2::RIGHT_CENTER,
        right_tag,
        FontId::monospace(11.0),
        if selected { CYAN } else { DIM },
    );
    resp
}

fn paint_adsr_preview(p: &egui::Painter, rect: Rect, env: crate::model::Env) {
    theme::draw_bevel(p, rect, WELL, false);
    let inner = rect.shrink(6.0);
    let a = env.a.max(1.0);
    let d = env.d.max(1.0);
    let r = env.r.max(1.0);
    let hold = (a + d + r) * 0.25;
    let total = a + d + hold + r;
    let x0 = inner.left();
    let x1 = x0 + inner.width() * (a / total);
    let x2 = x1 + inner.width() * (d / total);
    let x3 = x2 + inner.width() * (hold / total);
    let x4 = inner.right();
    let yb = inner.bottom();
    let yt = inner.top();
    let ys = yb - (yb - yt) * env.s.clamp(0.0, 1.0);
    let pts = vec![
        pos2(x0, yb),
        pos2(x1, yt),
        pos2(x2, ys),
        pos2(x3, ys),
        pos2(x4, yb),
    ];
    p.add(egui::Shape::line(
        pts.clone(),
        Stroke::new(3.0, Color32::from_rgba_unmultiplied(68, 255, 138, 60)),
    ));
    p.add(egui::Shape::line(pts, Stroke::new(1.5, PHOSPHOR)));
    p.text(
        pos2(inner.right(), inner.top()),
        Align2::RIGHT_TOP,
        "ADSR",
        FontId::monospace(10.0),
        DIM,
    );
}

fn compile(lib: &Library) -> (Vec<SongData>, Vec<String>, Vec<f32>) {
    let by_name: BTreeMap<&str, usize> = lib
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
    let names = lib.instruments.iter().map(|i| i.name.clone()).collect();
    let hz = lib.instruments.iter().map(|i| i.hz).collect();
    (songs, names, hz)
}

/// The rate the songs are rendered at and the recordings were made at.
const RATE: u32 = 48_000;
/// How far ahead the device is asked to hold, in frames: about 43 ms, so one slow block in a
/// full tutti is not heard as a click.
const AHEAD: u32 = 2048;

/// The device's format to play in: 32-bit float, with the channels it normally runs at if it
/// can, at the rate nearest to [`RATE`]. Windows lists a range for every rate, from 8 kHz up,
/// so the first of them would play everything like a telephone.
fn pick_format(
    ranges: &[cpal::SupportedStreamConfigRange],
    channels: u16,
) -> Option<cpal::SupportedStreamConfig> {
    ranges
        .iter()
        .filter(|r| r.sample_format() == cpal::SampleFormat::F32)
        .map(|r| r.with_sample_rate(RATE.clamp(r.min_sample_rate(), r.max_sample_rate())))
        .min_by_key(|c| (c.channels() != channels, c.sample_rate().abs_diff(RATE)))
}

fn start_audio(lib: &Library) -> Result<(Arc<Mutex<Live>>, cpal::Stream), String> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "no output device".to_string())?;
    let ranges: Vec<_> = device
        .supported_output_configs()
        .map_err(|e| e.to_string())?
        .collect();
    let usual = device.default_output_config().map_or(2, |c| c.channels());
    let supported = pick_format(&ranges, usual)
        .ok_or_else(|| "the output device has no 32-bit float format".to_string())?;
    let sr = supported.sample_rate() as f32;
    let channels = supported.channels() as usize;
    let ahead = match *supported.buffer_size() {
        cpal::SupportedBufferSize::Range { min, max } if min <= max => {
            cpal::BufferSize::Fixed(AHEAD.clamp(min, max))
        }
        _ => cpal::BufferSize::Default,
    };
    let config = cpal::StreamConfig {
        buffer_size: ahead,
        ..supported.into()
    };
    let live = Arc::new(Mutex::new(Live {
        engine: Engine::new(lib, sr, 1),
        scratch: Vec::with_capacity(4 * AHEAD as usize),
        vu_l: 0.0,
        vu_r: 0.0,
        peak_l: 0.0,
        peak_r: 0.0,
        ring_l: [0.0; RING_LEN],
        ring_r: [0.0; RING_LEN],
        ring_pos: 0,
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
    let need = frames * 2;
    if live.scratch.len() < need {
        live.scratch.resize(need, 0.0);
    }
    live.engine.render(&mut live.scratch[..need]);
    let mut peak_l = 0.0f32;
    let mut peak_r = 0.0f32;
    for i in 0..frames {
        let l = live.scratch[2 * i];
        let r = live.scratch[2 * i + 1];
        peak_l = peak_l.max(l.abs());
        peak_r = peak_r.max(r.abs());
        let rp = live.ring_pos;
        live.ring_l[rp] = l;
        live.ring_r[rp] = r;
        live.ring_pos = (rp + 1) % RING_LEN;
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
    // Sample-rate accurate time-constant decay (~140ms VU fall, ~950ms peak-hold fall).
    let dt = frames as f32 / live.engine.sr.max(1.0);
    let vu_decay = (-dt / 0.14).exp();
    let pk_decay = (-dt / 0.95).exp();
    live.vu_l = (live.vu_l * vu_decay).max(peak_l);
    live.vu_r = (live.vu_r * vu_decay).max(peak_r);
    live.peak_l = (live.peak_l * pk_decay).max(peak_l);
    live.peak_r = (live.peak_r * pk_decay).max(peak_r);
}

#[cfg(test)]
mod layout_tests {
    use super::*;
    use eframe::egui::epaint::Shape;

    impl App {
        fn new_headless(ctx: &egui::Context) -> App {
            theme::install(ctx);
            let lib = engine::library();
            let (songs, inst_names, hz) = compile(&lib);
            let mut engine = Engine::new(&lib, 48_000.0, 1);
            let default_song = songs
                .iter()
                .position(|s| s.name == "demo-01-cracktro")
                .unwrap_or(0);
            engine.play(default_song);
            let _ = engine.render_secs(0.1);
            let live = Arc::new(Mutex::new(Live {
                engine,
                scratch: Vec::with_capacity(2048),
                vu_l: 0.4,
                vu_r: 0.35,
                peak_l: 0.5,
                peak_r: 0.45,
                ring_l: [0.0; RING_LEN],
                ring_r: [0.0; RING_LEN],
                ring_pos: 0,
            }));
            App {
                live,
                _stream: None,
                lib,
                songs,
                inst_names,
                hz,
                sketch_dir: None,
                selected: default_song,
                bank_filter: None,
                collapsed_banks: HashSet::new(),
                track_filter: TrackFilter::All,
                search: String::new(),
                follow: true,
                browse: None,
                tab: WorkspaceTab::Pattern,
                viz_mode: VizMode::Both,
                stage_mode: false,
                show_piano: false,
                raw_view: false,
                edit_mode: false,
                cursor_row: 0,
                cursor_track: 0,
                edit_step: 1,
                edit_octave: 4,
                cell_buf: String::new(),
                cell_buf_key: (usize::MAX, 0, 0, 0),
                chords_buf: String::new(),
                chords_buf_key: (usize::MAX, 0),
                form_buf: String::new(),
                form_buf_key: (usize::MAX, 0),
                history: History::default(),
                dirty_songs: HashSet::new(),
                held_midi: HashSet::new(),
                mouse_piano_midi: None,
                selected_inst: 0,
                inst_filter: None,
                demo: DemoState::new(),
                last_frame: Instant::now(),
                audio_error: None,
                status: "READY // 35 SONGS, 92 INSTS".into(),
                status_color: PHOSPHOR,
                export_status: Arc::new(Mutex::new(None)),
                exporting: false,
            }
        }

        fn draw_frame(&mut self, ui: &mut Ui) {
            let mut v = self.view();
            let screen_rect = ui.max_rect();
            let bg_painter = ui.ctx().layer_painter(egui::LayerId::background());
            self.demo
                .paint_backdrop(&bg_painter, screen_rect, self.stage_mode);
            if self.stage_mode {
                self.stage_ui(ui, &mut v);
            } else {
                self.tracker_ui(ui, &mut v);
            }
        }
    }

    struct DrawnText {
        text: String,
        bbox: Rect,
        clip: Rect,
    }

    fn collect_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<DrawnText> {
        fn walk(shape: &Shape, clip: Rect, out: &mut Vec<DrawnText>) {
            match shape {
                Shape::Text(ts) => {
                    let text = ts.galley.text().to_string();
                    let raw_rect = if ts.galley.mesh_bounds.is_positive() {
                        ts.galley.mesh_bounds
                    } else {
                        ts.galley.rect
                    };
                    let bbox = raw_rect.translate(ts.pos.to_vec2());
                    out.push(DrawnText { text, bbox, clip });
                }
                Shape::Vec(v) => {
                    for s in v {
                        walk(s, clip, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for cs in shapes {
            walk(&cs.shape, cs.clip_rect, &mut out);
        }
        out
    }

    fn run_headless(size: [f32; 2], f: impl FnMut(&mut Ui)) -> Vec<DrawnText> {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(size[0], size[1]))),
            ..Default::default()
        };
        // Two passes so egui settles panel sizes cleanly.
        let mut f = f;
        let mut first = ctx.run_ui(raw.clone(), |ui| f(ui));
        first.textures_delta.clear();
        let mut out = ctx.run_ui(raw, |ui| f(ui));
        out.textures_delta.clear();
        collect_texts(&out.shapes)
    }

    #[test]
    fn the_device_plays_at_the_rate_the_songs_are_rendered_at() {
        use cpal::SampleFormat::{F32, I16};
        let range = |ch, min, max, format| {
            let any = cpal::SupportedBufferSize::Unknown;
            cpal::SupportedStreamConfigRange::new(ch, min, max, any, format)
        };
        let pick = |ranges: &[cpal::SupportedStreamConfigRange], ch| {
            pick_format(ranges, ch).map(|c| (c.channels(), c.sample_rate()))
        };
        // Windows: one entry for each rate, the lowest first.
        let rates = [8_000, 11_025, 16_000, 44_100, 48_000, 96_000, 192_000];
        let windows: Vec<_> = rates
            .iter()
            .flat_map(|&r| [range(2, r, r, I16), range(2, r, r, F32)])
            .collect();
        assert_eq!(pick(&windows, 2), Some((2, 48_000)));
        // One wide range, in stereo and in the device's own eight channels.
        let wide = [range(2, 8_000, 192_000, F32), range(8, 8_000, 192_000, F32)];
        assert_eq!(pick(&wide, 8), Some((8, 48_000)));
        assert_eq!(pick(&wide, 2), Some((2, 48_000)));
        // Without 48 kHz, the nearest rate it has.
        let cd = [range(2, 8_000, 8_000, F32), range(2, 44_100, 44_100, F32)];
        assert_eq!(pick(&cd, 2), Some((2, 44_100)));
        assert_eq!(pick(&[range(2, 48_000, 48_000, I16)], 2), None);
    }

    #[test]
    fn theme_widgets_fit_every_label_without_clipping_or_overlap() {
        let texts = run_headless([1200.0, 800.0], |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for active in [false, true] {
                        for lbl in [
                            "PLAY",
                            "PAUSE",
                            "STOP",
                            "LOOP:AUTO",
                            "LOOP:SECT",
                            "FOLLOW",
                            "SEED:999",
                            "UNMUTE ALL",
                            "SCOPE+FFT",
                            "CRACKTRO",
                            "TRACKER [F11]",
                            "1:PATTERN",
                            "2:SYNTH",
                            "3:MIXER",
                            "+ ADD TRACK",
                            "FILTER OFF",
                        ] {
                            theme::tracker_button(ui, lbl, active, CYAN);
                        }
                        for lbl in [
                            "ALL", "SKETCH", "BOOT", "DEMO", "JANE", "NEW", "SAVE*", "LOAD",
                            "WAV..", "+SEC", "DUP", "LOOP", "UNDO", "REDO", "STP:4", "EDIT",
                            "NOTE", "RAW", "ARP", "047", "PRT", "VIB", "UP", "SWL", "FAD", "RTR",
                            "CLR", "MUTE", "SOLO", "LP", "BP", "HP", "1X", "-", "+", "X",
                        ] {
                            theme::tracker_button_sm(ui, lbl, active, AMBER);
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    theme::lcd_readout(ui, "BPM", "200", AMBER, 84.0);
                    theme::lcd_readout(ui, "POS", "12/12", CYAN, 96.0);
                    theme::lcd_readout(ui, "ROW", "1FF", PHOSPHOR, 76.0);
                    theme::lcd_readout(ui, "VCE", "48", MAGENTA, 76.0);
                    theme::lcd_readout(ui, "CLK", "59:59", STEEL, 96.0);
                    theme::lcd_readout(ui, "SEC", "INTRO", CYAN, 84.0);
                });
                ui.allocate_ui(vec2(260.0, 120.0), |ui| {
                    theme::section_bar(ui, "MODULES", Some("32"));
                    theme::section_bar(ui, "ORDER", Some("T3/4 L12"));
                    theme::section_bar(ui, "INSTRUMENTS", Some("92"));
                    theme::section_bar(ui, "FX & KEYS", None);
                });
            });
        });

        assert!(!texts.is_empty());
        // 1. Every single widget text must fit strictly within its clip rect!
        for t in &texts {
            assert!(
                t.bbox.left() >= t.clip.left() - 0.5 && t.bbox.right() <= t.clip.right() + 0.5,
                "horizontal clip on {:?}: bbox {:?} vs clip {:?}",
                t.text,
                t.bbox,
                t.clip
            );
            assert!(
                t.bbox.top() >= t.clip.top() - 0.5 && t.bbox.bottom() <= t.clip.bottom() + 0.5,
                "vertical clip on {:?}: bbox {:?} vs clip {:?}",
                t.text,
                t.bbox,
                t.clip
            );
        }
        // 2. No two texts inside the same LCD readout or section bar may overlap!
        for i in 0..texts.len() {
            for j in (i + 1)..texts.len() {
                let (a, b) = (&texts[i], &texts[j]);
                let y_overlap =
                    a.bbox.top() < b.bbox.bottom() - 1.0 && b.bbox.top() < a.bbox.bottom() - 1.0;
                let x_overlap =
                    a.bbox.left() < b.bbox.right() - 0.5 && b.bbox.left() < a.bbox.right() - 0.5;
                assert!(
                    !(y_overlap && x_overlap),
                    "text overlap between {:?} ({:?}) and {:?} ({:?})",
                    a.text,
                    a.bbox,
                    b.text,
                    b.bbox
                );
            }
        }
    }

    #[test]
    fn pattern_grid_columns_fit_worst_case_cells() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 400.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            // Gutter must fit "ROW" and 3-digit hex row numbers like "1FF".
            let row_w = theme::text_size(ui, "1FF", FONT).x;
            assert!(
                row_w + 12.0 <= GUTTER_W,
                "gutter {GUTTER_W} too narrow for 1FF ({row_w})"
            );
            // Chord column must fit longest chords like "F#sus4", "C#m7", and orchestral chords.
            for ch in ["F#sus4", "C#m7", "Bbsus2", "Dm7", "C#M7", "F#°7", "Bb9/D"] {
                let w = theme::text_size(ui, ch, FONT_SM).x;
                assert!(
                    w + 10.0 <= CHORD_W,
                    "chord col {CHORD_W} too narrow for {ch} ({w})"
                );
            }
            // Note sub-column (68px) must fit "C#5~" and "Dm7~".
            for note in ["C#5~", "D-5", "Dm7~", "Fsus4"] {
                let w = theme::text_size(ui, note, FONT).x;
                assert!(w <= 68.0, "note sub-col 68 too narrow for {note} ({w})");
            }
            // Effect sub-column (COL_W - 78) must fit common and chained effects.
            let fx_w = COL_W - 78.0;
            for fx in ["k24", "a47", "v46", "p:v46", "K24:f14", "e6:l", "l:e3:v46"] {
                let w = theme::text_size(ui, fx, FONT_SM).x;
                assert!(
                    w <= fx_w,
                    "fx sub-col {fx_w} too narrow for {fx} ({w}); increase COL_W"
                );
            }
        });
        out.textures_delta.clear();
    }

    #[test]
    fn full_ui_fits_all_chrome_text_at_default_and_min_sizes() {
        for &[w, h] in &[[1560.0f32, 920.0], [1024.0, 640.0]] {
            let ctx = egui::Context::default();
            let mut app = App::new_headless(&ctx);
            let viewport = Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h));
            let raw = egui::RawInput {
                screen_rect: Some(viewport),
                ..Default::default()
            };

            let scenarios: &[(WorkspaceTab, bool, bool, bool)] = &[
                (WorkspaceTab::Pattern, false, false, false),
                (WorkspaceTab::Pattern, true, true, false),
                (WorkspaceTab::SynthLab, false, false, false),
                (WorkspaceTab::Mixer, false, false, false),
                (WorkspaceTab::Pattern, false, false, true),
            ];

            for &(tab, edit, piano, stage) in scenarios {
                app.tab = tab;
                app.edit_mode = edit;
                app.show_piano = piano;
                app.stage_mode = stage;
                // Settle layout across two frames.
                let mut first = ctx.run_ui(raw.clone(), |ui| app.draw_frame(ui));
                first.textures_delta.clear();
                let mut out = ctx.run_ui(raw.clone(), |ui| app.draw_frame(ui));
                out.textures_delta.clear();
                let texts = collect_texts(&out.shapes);
                assert!(!texts.is_empty());

                let mut failures: Vec<String> = Vec::new();
                // Check every fixed chrome label stays inside its clip rect and viewport,
                // and verify no two visible texts overlap!
                let mut visible_texts: Vec<&DrawnText> = Vec::new();
                for t in &texts {
                    if t.text.trim().is_empty() || !t.clip.is_positive() {
                        continue;
                    }
                    // Skip moving single-char sine-wave scroller glyphs inside the scroller well.
                    if t.text.chars().count() == 1 && t.clip.width() > 50.0 && t.bbox.top() < 52.0 {
                        continue;
                    }
                    // Skip rows partially scrolled off the top or bottom of a vertical ScrollArea
                    // (which produces a thin vertical clip sliver < 16px tall).
                    let in_vert_scroll = t.bbox.top() > 95.0
                        && t.bbox.bottom() < h - 105.0
                        && (t.clip.height() < 16.0
                            || ((t.bbox.bottom() > t.clip.bottom() + 1.0
                                || t.bbox.top() < t.clip.top() - 1.0)
                                && t.clip.height() > 50.0));
                    if in_vert_scroll {
                        continue;
                    }
                    // Skip columns/strips partially clipped at the right edge of a horizontal
                    // ScrollArea (inside the central workspace, strictly between top & bottom chrome).
                    let in_center_scroll = !stage
                        && t.bbox.top() > 95.0
                        && t.bbox.bottom() < h - 120.0
                        && t.bbox.left() > 260.0
                        && t.bbox.right() > t.clip.right() + 1.0
                        && (t.clip.right() - (w - 242.0)).abs() < 40.0;
                    if in_center_scroll {
                        continue;
                    }
                    visible_texts.push(t);
                    if t.bbox.left() < t.clip.left() - 1.0 || t.bbox.right() > t.clip.right() + 1.0
                    {
                        failures.push(format!(
                            "H-CLIP at {w}x{h} (tab={tab:?} edit={edit} piano={piano} stage={stage}): {:?} bbox={:?} clip={:?}",
                            t.text, t.bbox, t.clip
                        ));
                    }
                    if t.bbox.top() < t.clip.top() - 1.0 || t.bbox.bottom() > t.clip.bottom() + 1.0
                    {
                        failures.push(format!(
                            "V-CLIP at {w}x{h} (tab={tab:?} edit={edit} piano={piano} stage={stage}): {:?} bbox={:?} clip={:?}",
                            t.text, t.bbox, t.clip
                        ));
                    }
                    if t.bbox.left() < viewport.left() - 1.0
                        || t.bbox.right() > viewport.right() + 1.0
                    {
                        failures.push(format!(
                            "VIEWPORT OVERFLOW at {w}x{h} (tab={tab:?} stage={stage}): {:?} bbox={:?}",
                            t.text, t.bbox
                        ));
                    }
                }
                // Check for any accidental pairwise overlap between visible chrome texts!
                for i in 0..visible_texts.len() {
                    for j in (i + 1)..visible_texts.len() {
                        let (a, b) = (visible_texts[i], visible_texts[j]);
                        let y_ov = a.bbox.top() < b.bbox.bottom() - 2.0
                            && b.bbox.top() < a.bbox.bottom() - 2.0;
                        let x_ov = a.bbox.left() < b.bbox.right() - 1.0
                            && b.bbox.left() < a.bbox.right() - 1.0;
                        if y_ov && x_ov {
                            failures.push(format!(
                                "OVERLAP at {w}x{h} (tab={tab:?} edit={edit} piano={piano} stage={stage}): {:?} ({:?}) vs {:?} ({:?})",
                                a.text, a.bbox, b.text, b.bbox
                            ));
                        }
                    }
                }
                assert!(
                    failures.is_empty(),
                    "Found {} layout issues:\n{}",
                    failures.len(),
                    failures.join("\n")
                );
            }
        }
    }
}
