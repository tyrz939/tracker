//! Listening, live editing and playback. Audio telemetry is sampled once per frame.
mod controls;
mod files;
mod keys;
#[cfg(test)]
mod layout_tests;
mod listening;
mod pattern;
mod picker;
mod player;
mod preferences;
mod slider;
mod stage;
use slider::Slider;
mod studio;
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, Color32, ComboBox, FontId, Frame, Key, Margin, Rect, RichText, ScrollArea,
    Sense, Stroke, TextEdit, Ui, pos2, vec2,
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
const COL_W: f32 = 144.0;
const ROW_H: f32 = 20.0;
const HEAD_H: f32 = 44.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WorkspaceTab {
    Listen,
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
            VizMode::Both => "Wave + spectrum",
            VizMode::Scope => "Wave",
            VizMode::Spectrum => "Spectrum",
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

const BUS_SHORT: [&str; 6] = ["Strings", "Winds", "Brass", "Choir", "Percussion", "Other"];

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

#[derive(Clone, Copy, PartialEq)]
enum Dialog {
    New,
    Rename,
    PickInstrument,
    UseInstrument,
    Help,
    Reload,
    Close,
}
pub struct App {
    docs: files::Documents,
    picker: picker::Picker,
    interaction: controls::Interaction,
    dialog: Option<Dialog>,
    inst_dirty: bool,
    closing: bool,

    reveal: bool,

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
    cell_buf_key: (usize, usize, usize, usize, usize),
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
        .with_inner_size(preferences::Preferences::read().size())
        .with_min_inner_size([810.0, 500.0])
        .with_title("RT / Music Tracker");
    eframe::run_native(
        "RT / Music Tracker",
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
        let preview = std::env::var("RT_UI_PREVIEW")
            .ok()
            .filter(|s| controls::preview_mode(s).is_some());
        let disk_failed = sketch_dir.is_none()
            && [
                std::path::Path::new("data/sketch"),
                std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/data/sketch")),
            ]
            .iter()
            .any(|d| d.is_dir());
        let (live, stream, audio_error) = match if preview.is_some() {
            Err(String::new())
        } else {
            start_audio(&lib)
        } {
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
                    preview.is_none().then_some(e),
                )
            }
        };
        // Default to the iconic cracktro demo song if available!
        let default_song = songs
            .iter()
            .position(|s| s.name == "demo-01-cracktro")
            .unwrap_or(0);

        let mut app = App {
            docs: files::Documents::load(&lib, sketch_dir.as_deref()),
            picker: Default::default(),
            interaction: controls::Interaction {
                preview: preview.is_some(),
                ..Default::default()
            },
            status: String::new(),
            exporting: false,
            dialog: None,
            inst_dirty: false,
            closing: false,

            reveal: false,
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
            tab: WorkspaceTab::Listen,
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
            cell_buf_key: (usize::MAX, 0, 0, 0, 0),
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

            status_color: PHOSPHOR,
            export_status: Arc::new(Mutex::new(None)),
        };
        if disk_failed {
            app.set_status(
                "Could not read the disk library. Using built-in songs. Reload for details.",
                RED_LED,
            );
        }
        if preview.is_none() {
            preferences::Preferences::read().restore(&mut app);
        }
        match preview.as_deref() {
            Some("pattern") => app.tab = WorkspaceTab::Pattern,
            Some("mixer") => app.tab = WorkspaceTab::Mixer,
            Some("instruments") => app.tab = WorkspaceTab::SynthLab,
            Some("help") => app.dialog = Some(Dialog::Help),
            Some("empty") => app.search = "No such song".into(),
            Some(kind @ ("stage" | "playing")) => {
                app.stage_mode = kind == "stage";
                app.demo.scroll_px = 675.;
                let mut g = app.live.lock().unwrap();
                g.engine.play(default_song);
                let mut block = [0.; 2048];
                for _ in 0..280 {
                    render_into(&mut g, &mut block, 2);
                }
            }
            _ => {}
        }
        app
    }
    fn set_status(&mut self, msg: impl Into<String>, color: Color32) {
        self.status = msg.into();
        self.status_color = color;
    }

    /// Pulls all live audio telemetry in ONE brief mutex lock.
    fn view(&self) -> View {
        let mut scope_l = Vec::with_capacity(RING_LEN);
        let mut scope_r = Vec::with_capacity(RING_LEN);
        let g = self.live.lock().unwrap_or_else(|p| p.into_inner());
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
        self.inst_dirty = true;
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
            self.docs.mixer_before = None;
            self.docs
                .histories
                .insert(self.selected, std::mem::take(&mut self.history));
            self.history = self.docs.histories.remove(&idx).unwrap_or_default();
            self.selected = idx;
            self.track_filter = TrackFilter::All;
            self.interaction.column_reveal = true;
            self.interaction.order_pos = None;
            self.browse = None;
            self.cursor_row = 0;
            self.cursor_track = 0;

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
                    self.set_status(format!("Reload failed. {}", errs[0]), RED_LED);
                    return;
                }
                self.install_library(lib, dir);
            }
            Err(e) => self.set_status(format!("Reload failed. {e}"), RED_LED),
        }
    }

    fn install_library(&mut self, lib: Library, dir: PathBuf) {
        self.restore_loop();
        self.interaction.switches.clear();
        self.interaction.pending = None;
        self.picker = Default::default();
        self.dialog = None;
        self.selected_inst = self
            .selected_inst
            .min(lib.instruments.len().saturating_sub(1));
        self.interaction.highlight = None;
        self.interaction.order_pos = None;
        let old = self.view();
        let playing = old.snap.as_ref().filter(|_| old.playing).map(|s| s.song);
        let prior = playing.unwrap_or(self.selected);
        let name = &self.songs[prior].name;
        let new_index = lib.songs.iter().position(|s| &s.name == name);
        let moved = playing.is_some() && new_index != playing;
        let (songs, inst_names, hz) = compile(&lib);
        self.with_engine(|e| {
            if moved {
                e.stop();
            }
            e.reload_library(&lib);
        });
        self.selected =
            new_index.unwrap_or_else(|| self.selected.min(songs.len().saturating_sub(1)));
        let generation = self.docs.generation + 1;
        self.docs = files::Documents::load(&lib, Some(&dir));
        self.docs.generation = generation;
        self.lib = lib;
        self.songs = songs;
        self.inst_names = inst_names;
        self.hz = hz;
        self.sketch_dir = Some(dir.clone());
        self.dirty_songs.clear();
        self.inst_dirty = false;
        self.browse = None;
        self.chords_buf_key.0 = usize::MAX;
        self.form_buf_key.0 = usize::MAX;
        self.history.clear();
        self.cell_buf_key.0 = usize::MAX;
        self.cursor_row = 0;
        self.cursor_track = 0;
        if moved && new_index.is_some() {
            self.play_selected();
            if old.paused {
                self.with_engine(|e| e.set_paused(true));
            }
        }
        self.set_status(
            format!("Reloaded {} songs from {}", self.songs.len(), dir.display()),
            PHOSPHOR,
        );
    }

    fn save_current_song(&mut self) {
        self.save_target(self.export_target(), false);
    }
    fn save_target(&mut self, i: usize, force_copy: bool) {
        let unsaved = self.docs.owns(i) && !self.docs.on_disk(i);
        if !force_copy && !unsaved && !self.dirty_songs.contains(&i) {
            self.set_status("No changes to save", STEEL);
            return;
        }
        let copy = force_copy || !self.docs.owns(i);
        let playing = copy && self.view().snap.is_some_and(|s| s.song == i);
        match self.write_song(i, force_copy) {
            Ok(path) => self.set_status(
                format!(
                    "Saved {}{} to {}{}",
                    if copy { "copy: " } else { "" },
                    player::title(&self.songs[self.docs.saved_index].name),
                    path.strip_prefix(std::env::current_dir().unwrap_or_default())
                        .unwrap_or(&path)
                        .display(),
                    if playing {
                        " · Original still playing. The copy may use different variations."
                    } else {
                        ""
                    }
                ),
                PHOSPHOR,
            ),
            Err(err) => self.set_status(err, RED_LED),
        }
    }
    fn export_target(&self) -> usize {
        if self.tab == WorkspaceTab::Listen && !self.stage_mode {
            self.interaction
                .highlight
                .filter(|i| self.matches().contains(i))
                .unwrap_or(self.selected)
        } else {
            self.selected
        }
    }
    fn start_wav_export(&mut self, seed: u32) {
        let index = self.export_target();
        self.export_song(index, seed);
    }
    fn export_song(&mut self, song_idx: usize, seed: u32) {
        if self.exporting {
            return;
        }
        let lib = self.lib.clone();

        let name = lib.songs[song_idx].name.clone();
        let out_dir = std::env::current_dir().unwrap_or_default().join("exports");
        self.interaction.export_folder = None;

        self.docs.export_title = player::title(&name);
        let stem = format!("{}-s{seed}", files::slug(&name));

        let slot = Arc::clone(&self.export_status);
        self.exporting = true;
        std::thread::spawn(move || {
            let mut x = crate::render::play_once(&lib, song_idx, seed);
            let _gain = crate::render::level(&mut x, -15.0, -1.5);
            let result = match files::publish_wav(&out_dir, &stem, |p| {
                crate::render::write_wav(p, &x).map_err(|e| e.to_string())
            }) {
                Err(err) => (format!("Cannot export {name}. {err}"), false),
                Ok((out_path, written)) => {
                    let st = crate::render::stats(&written);
                    (
                        format!(
                            "Exported {} ({:.1}s, {:.1} LUFS, peak {:.1} dBFS)",
                            out_path.display(),
                            st.seconds,
                            st.lufs,
                            st.peak_db
                        ),
                        true,
                    )
                }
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
            if ok {
                self.interaction.export_folder =
                    std::env::current_dir().ok().map(|p| p.join("exports"));
            }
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
            .get(self.active_form(v))
            .and_then(|f| f.first())
            .copied()
            .unwrap_or(0)
    }

    /// Prefer the exact occurrence selected in the active arrangement.
    fn order_pos_for_section(&self, v: &View, sec_idx: usize) -> usize {
        let song = &self.songs[self.selected];
        let form_ix = self.active_form(v);
        let Some(form) = song.forms.get(form_ix) else {
            return 0;
        };
        if let Some(pos) = v
            .snap
            .as_ref()
            .filter(|s| s.song == self.selected && self.follow)
            .map(|s| s.form_pos)
            .or(self.interaction.order_pos)
            && form.get(pos) == Some(&sec_idx)
        {
            return pos;
        }

        song.forms
            .get(form_ix)
            .and_then(|f| f.iter().position(|&s| s == sec_idx))
            .unwrap_or(0)
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.poll_export();
        if !self.stage_mode
            && ui.input(|i| {
                i.viewport().fullscreen != Some(true) && i.viewport().maximized != Some(true)
            })
        {
            self.interaction.window_size = Some(ui.ctx().content_rect().size().into());
        }
        if ui.input(|i| i.viewport().close_requested()) && !self.unsaved() && !self.exporting {
            self.remember();
        }
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32();
        self.last_frame = now;
        self.settle_navigation(ui.ctx(), now);
        let mut v = self.view();

        if self.animate(&v, now) {
            self.demo
                .update(dt, &v.scope_l, &v.scope_r, v.vu_l, v.vu_r, v.sr);
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        } else if self.exporting {
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
        if ui.input(|i| i.viewport().close_requested())
            && !self.closing
            && (self.unsaved() || self.exporting)
        {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.interaction.save_error = None;
            self.dialog = Some(Dialog::Close);
        }
        if !self.held_midi.is_empty()
            && (self.dialog.is_some()
                || ui.ctx().egui_wants_keyboard_input()
                || !ui.input(|i| i.focused)
                || !(self.edit_mode || self.show_piano || self.tab == WorkspaceTab::SynthLab))
        {
            self.with_engine(|e| e.audition_panic());
            self.held_midi.clear();
        }
        if !self.escape(ui.ctx()) && self.dialog.is_none() {
            self.handle_keys(ui.ctx(), &v);
        }
        if v.playing
            && (self.stage_mode || self.tab == WorkspaceTab::Listen)
            && v.snap.as_ref().is_some_and(|s| s.song != self.selected)
        {
            v = self.view();
        }
        self.tracker_ui(ui, &mut v);
        // An action may start playback or export after the frame snapshot.
        if ui.input(|i| {
            i.pointer.any_released()
                || i.events
                    .iter()
                    .any(|e| matches!(e, egui::Event::Key { pressed: true, .. }))
        }) {
            ui.ctx().request_repaint();
        }
    }
}
impl App {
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
        theme::surface(p, rect, WELL);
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
            theme::surface(p, kr, fill);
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
            theme::surface(p, br, fill);
        }
    }

    fn handle_keys(&mut self, ctx: &egui::Context, v: &View) {
        if self.global_keys(ctx, v) {
            return;
        }
        let song_i = self.selected;
        let sec_i = self.shown_section(v);
        let rows = self.songs[song_i]
            .sections
            .get(sec_i)
            .map(|s| (s.bars * s.bar.max(1)) as usize)
            .unwrap_or(1);
        let tracks = self.visible_tracks(song_i, sec_i);

        let mut pressed_notes: Vec<i32> = Vec::new();
        let mut released_notes: Vec<i32> = Vec::new();
        let mut action_toggle_play = false;
        let mut action_restart = false;
        let action_toggle_edit = ctx.input(|i| controls::pressed(i, Key::Tab))
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Tab));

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

            if controls::pressed(inp, Key::Space) {
                if shift {
                    action_restart = true;
                } else {
                    action_toggle_play = true;
                }
            }
            if controls::pressed(inp, Key::Enter) {
                action_restart = true;
            }

            if ctrl && controls::pressed(inp, Key::R) {
                action_reload = true;
            }
            if ctrl && controls::pressed(inp, Key::Z) {
                action_undo = true;
            }
            if ctrl && controls::pressed(inp, Key::Y) {
                action_redo = true;
            }
            if inp.key_pressed(Key::OpenBracket) {
                octave_delta = -1;
            }
            if inp.key_pressed(Key::CloseBracket) {
                octave_delta = 1;
            }
            for ev in &inp.events {
                if let egui::Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    ..
                } = ev
                {
                    match key {
                        Key::PageDown => move_song = 1,
                        Key::PageUp => move_song = -1,
                        _ => {}
                    }
                }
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
                if controls::pressed(inp, Key::Delete)
                    || controls::pressed(inp, Key::Backspace)
                    || controls::pressed(inp, Key::Period)
                {
                    action_clear_cell = true;
                }
                if controls::pressed(inp, Key::Minus) {
                    action_hold_cell = true;
                }
            } else if !ctrl && controls::pressed(inp, Key::F) {
                self.follow = !self.follow;
                if self.follow {
                    self.browse = None;
                }
            }

            // QWERTY Piano: active in Edit Mode OR Synth Lab OR whenever Piano Strip is open!
            let piano_active =
                !ctrl && (self.edit_mode || self.tab == WorkspaceTab::SynthLab || self.show_piano);
            if piano_active || !self.held_midi.is_empty() {
                let base = 12 * (self.edit_octave + 1);
                for &(key, semi) in QWERTY_PIANO {
                    let midi = base + semi;
                    if piano_active
                        && controls::pressed(inp, key)
                        && !self.held_midi.contains(&midi)
                    {
                        pressed_notes.push(midi);
                    }
                    if inp.key_released(key) && self.held_midi.contains(&midi) {
                        released_notes.push(midi);
                    }
                }
            }
        });

        if action_toggle_edit {
            ctx.memory_mut(|m| {
                m.stop_text_input();
                m.move_focus(egui::FocusDirection::None);
            });
            self.edit_mode = !self.edit_mode;
            if self.edit_mode {
                self.tab = WorkspaceTab::Pattern;
                self.follow = false;
                self.browse = Some(sec_i);
                self.set_status(
                    "Edit mode · Type notes, . for rest, - for hold, [ and ] for octave",
                    AMBER,
                );
            } else {
                self.set_status("Edit mode off", STEEL);
            }
        }
        if octave_delta != 0 {
            self.with_engine(|e| e.audition_panic());
            self.held_midi.clear();
            self.edit_octave = (self.edit_octave + octave_delta).clamp(1, 6);
            self.set_status(format!("Keyboard octave {}", self.edit_octave), CYAN);
        }

        if action_reload {
            self.request_reload();
        }
        if action_undo && let Some(prev) = self.history.undo(self.lib.songs[song_i].clone()) {
            self.lib.songs[song_i] = prev;
            self.commit_song_edit(song_i);
            self.set_status("Undo", AMBER);
        }
        if action_redo && let Some(next) = self.history.redo(self.lib.songs[song_i].clone()) {
            self.lib.songs[song_i] = next;
            self.commit_song_edit(song_i);
            self.set_status("Redo", AMBER);
        }

        if move_song != 0 {
            self.step_song(move_song, v);
        }
        if move_row != 0 {
            self.interaction.row_reveal = true;
            if self.follow {
                self.browse = Some(sec_i);
                self.follow = false;
            }
            self.cursor_row =
                (self.cursor_row as isize + move_row).rem_euclid(rows as isize) as usize;
        }
        if move_col != 0 && !tracks.is_empty() {
            let i = tracks
                .iter()
                .position(|t| *t == self.cursor_track)
                .unwrap_or(0);
            self.cursor_track =
                tracks[(i as isize + move_col).rem_euclid(tracks.len() as isize) as usize];
            self.interaction.column_reveal = true;
        }

        if action_restart {
            self.flush_navigation();
            self.play_selected();
        } else if action_toggle_play {
            self.play_pause(v);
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
                self.interaction.row_reveal = true;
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
                            "Wrote {} ({}) at {} {}",
                            view::note_name(midi),
                            tok,
                            self.row_text(self.cursor_row),
                            tr_name
                        ),
                        PHOSPHOR,
                    );
                    self.interaction.row_reveal = true;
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

fn song_row(
    ui: &mut Ui,
    left: &str,
    right_tag: &str,
    selected: bool,
    playing: bool,
) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 29.0), Sense::click());
    if !ui.clip_rect().contains_rect(rect.shrink(4.)) {
        return resp;
    }
    let p = ui.painter();
    theme::focus(ui, &resp);
    let bg = if selected {
        CYAN
    } else if resp.hovered() {
        RULE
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
    let tag_w = (theme::text_size(ui, right_tag, 12.0).x + 12.0).max(36.0);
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
        FontId::monospace(14.),
        if selected {
            WELL
        } else if playing {
            PHOSPHOR
        } else {
            INK
        },
    );
    p.with_clip_rect(rect).text(
        pos2(rect.right() - 5.0, rect.center().y),
        Align2::RIGHT_CENTER,
        right_tag,
        FontId::monospace(12.0),
        if selected { WELL } else { DIM },
    );
    resp.on_hover_text(left)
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
        VoiceKind::Table => "Table",
        VoiceKind::Pluck => "Pluck",
        VoiceKind::Bell => "Bell",
        VoiceKind::Drum => "Drum",
        VoiceKind::Noise => "Noise",
        VoiceKind::Dx => "DX6",
        VoiceKind::Va => "VA",
        VoiceKind::Ens => "Section",
        VoiceKind::Sample => "Sample",
    }
}

fn paint_adsr_preview(p: &egui::Painter, rect: Rect, env: crate::model::Env) {
    theme::surface(p, rect, WELL);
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
