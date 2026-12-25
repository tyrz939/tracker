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
            dialog: None,
            closing: false,
            inst_dirty: false,
            sunset: true,
            reveal: false,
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
            status: "Saved song".into(),
            status_color: PHOSPHOR,
            export_status: Arc::new(Mutex::new(None)),
            exporting: false,
        }
    }

    fn draw_frame(&mut self, ui: &mut Ui) {
        let mut v = self.view();
        self.tracker_ui(ui, &mut v);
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
                        "ALL", "SKETCH", "BOOT", "DEMO", "JANE", "NEW", "SAVE*", "LOAD", "WAV..",
                        "+SEC", "DUP", "LOOP", "UNDO", "REDO", "STP:4", "EDIT", "NOTE", "RAW",
                        "ARP", "047", "PRT", "VIB", "UP", "SWL", "FAD", "RTR", "CLR", "MUTE",
                        "SOLO", "LP", "BP", "HP", "1X", "-", "+", "X",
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
    let mut failures: Vec<String> = vec![];
    for &[w, h] in &[[1560.0f32, 920.0], [1024.0, 640.0], [2560., 1440.]] {
        let ctx = egui::Context::default();
        let mut app = App::new_headless(&ctx);
        let viewport = Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h));
        let raw = egui::RawInput {
            screen_rect: Some(viewport),
            ..Default::default()
        };

        let scenarios: &[(WorkspaceTab, bool, bool, bool)] = &[
            (WorkspaceTab::Listen, false, false, false),
            (WorkspaceTab::Listen, true, false, false),
            (WorkspaceTab::Pattern, false, false, false),
            (WorkspaceTab::Pattern, true, true, false),
            (WorkspaceTab::SynthLab, false, false, false),
            (WorkspaceTab::Mixer, false, false, false),
            (WorkspaceTab::Pattern, false, false, true),
        ];

        for &(tab, edit, piano, stage) in scenarios {
            app.tab = tab;
            app.edit_mode = edit && tab == WorkspaceTab::Pattern;
            app.search = if tab == WorkspaceTab::Listen && edit {
                "No such song".into()
            } else {
                String::new()
            };
            app.show_piano = piano;
            app.stage_mode = stage;
            // Settle layout across two frames.
            let mut first = ctx.run_ui(raw.clone(), |ui| app.draw_frame(ui));
            first.textures_delta.clear();
            let mut out = ctx.run_ui(raw.clone(), |ui| app.draw_frame(ui));
            out.textures_delta.clear();
            let texts = collect_texts(&out.shapes);
            assert!(!texts.is_empty());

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
                visible_texts.push(t);
                if t.bbox.left() < t.clip.left() - 1.0 || t.bbox.right() > t.clip.right() + 1.0 {
                    failures.push(format!(
                            "H-CLIP at {w}x{h} (tab={tab:?} edit={edit} piano={piano} stage={stage}): {:?} bbox={:?} clip={:?}",
                            t.text, t.bbox, t.clip
                        ));
                }
                if t.bbox.top() < t.clip.top() - 1.0 || t.bbox.bottom() > t.clip.bottom() + 1.0 {
                    failures.push(format!(
                            "V-CLIP at {w}x{h} (tab={tab:?} edit={edit} piano={piano} stage={stage}): {:?} bbox={:?} clip={:?}",
                            t.text, t.bbox, t.clip
                        ));
                }
                if t.bbox.left() < viewport.left() - 1.0
                    || t.bbox.right() > viewport.right() + 1.0
                    || t.bbox.top() < viewport.top() - 1.
                    || t.bbox.bottom() > viewport.bottom() + 1.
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
        }
    }
    assert!(
        failures.is_empty(),
        "Found {} layout issues:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn titles_preserve_identifiers_and_numbered_names() {
    assert_eq!(player::title("orch2-12-first-touchdown"), "First Touchdown");
    assert_eq!(player::title("jane-1"), "Jane 1");
    assert_eq!(player::title("demo-1"), "Demo 1");
    assert_eq!(player::title("night-side"), "Night Side");
}
#[test]
fn reload_protects_session_changes() {
    let mut app = App::new_headless(&egui::Context::default());
    app.inst_dirty = true;
    app.request_reload();
    assert!(app.dialog == Some(Dialog::Reload));
    app.dialog = None;
    app.inst_dirty = false;
    app.dirty_songs.insert(app.selected);
    app.request_reload();
    assert!(app.dialog == Some(Dialog::Reload));
}

#[test]
fn overlays_fit_the_viewport() {
    let ctx = egui::Context::default();
    let mut app = App::new_headless(&ctx);
    for size in [vec2(1024., 640.), vec2(1560., 920.), vec2(2560., 1440.)] {
        for dialog in [Dialog::Help, Dialog::Reload, Dialog::Close] {
            app.dialog = Some(dialog);
            let screen = Rect::from_min_size(pos2(0., 0.), size);
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            for _ in 0..3 {
                let _ = ctx.run_ui(raw.clone(), |ui| app.overlay(ui));
            }
            let out = ctx.run_ui(raw, |ui| app.overlay(ui));
            let texts = collect_texts(&out.shapes);
            assert!(!texts.is_empty());
            for (i, t) in texts.iter().enumerate() {
                assert!(
                    screen.intersect(t.clip).expand(1.).contains_rect(t.bbox),
                    "clipped {:?} at {size:?}, {:?} vs {:?}",
                    t.text,
                    t.bbox,
                    t.clip
                );
                for b in &texts[..i] {
                    assert!(
                        !b.bbox.shrink(1.).intersects(t.bbox.shrink(1.)),
                        "{} overlaps {}",
                        t.text,
                        b.text
                    );
                }
            }
        }
    }
}
