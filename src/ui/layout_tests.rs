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
            interaction: Default::default(),
            dialog: None,
            closing: false,
            inst_dirty: false,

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
                        "Play",
                        "Pause",
                        "Stop",
                        "Loop: Auto",
                        "Loop: Section",
                        "Follow",
                        "Seed 999",
                        "Unmute all",
                        "Wave + spectrum",
                        "Plasma",
                        "Exit Stage",
                        "Pattern",
                        "Instruments",
                        "Mixer",
                        "Add track",
                        "Filter off",
                    ] {
                        theme::tracker_button(ui, lbl, active, CYAN);
                    }
                    for lbl in [
                        "All",
                        "Sketchbook",
                        "New",
                        "Save",
                        "Reload",
                        "Export WAV",
                        "Add section",
                        "Duplicate",
                        "Loop",
                        "Undo",
                        "Redo",
                        "Step 4",
                        "Edit",
                        "Note",
                        "Raw",
                        "Arpeggio",
                        "Portamento",
                        "Vibrato",
                        "Swell",
                        "Fade",
                        "Retrigger",
                        "Clear",
                        "Mute",
                        "Solo",
                        "-",
                        "+",
                        "×",
                    ] {
                        theme::tracker_button_sm(ui, lbl, active, AMBER);
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                for name in ["Listen", "Pattern", "Instruments", "Mixer"] {
                    theme::tab(ui, name, false);
                }
                theme::icon(ui, theme::Icon::Play, "Play");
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

fn frame(ctx: &egui::Context, app: &mut App, events: Vec<egui::Event>) -> Vec<DrawnText> {
    let raw = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(1560., 920.))),
        events,
        ..Default::default()
    };
    let out = ctx.run_ui(raw, |ui| {
        let mut v = app.view();
        if !app.escape(ui.ctx()) && app.dialog.is_none() {
            app.handle_keys(ui.ctx(), &v);
        }
        app.tracker_ui(ui, &mut v);
    });
    collect_texts(&out.shapes)
}
fn key(key: Key, pressed: bool) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Default::default(),
    }
}
fn tap(ctx: &egui::Context, a: &mut App, k: Key) {
    frame(ctx, a, vec![key(k, true)]);
    frame(ctx, a, vec![key(k, false)]);
}
fn click(ctx: &egui::Context, a: &mut App, label: &str) {
    frame(ctx, a, vec![]);
    let texts = frame(ctx, a, vec![]);
    let pos = texts
        .iter()
        .find(|t| t.text == label)
        .unwrap_or_else(|| panic!("missing {label}"))
        .bbox
        .center();
    frame(ctx, a, vec![egui::Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        frame(
            ctx,
            a,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            }],
        );
    }
}
#[test]
fn tab_edit_accepts_notes_and_space() {
    let c = egui::Context::default();
    let mut a = App::new_headless(&c);
    frame(&c, &mut a, vec![]);
    tap(&c, &mut a, Key::Tab);
    assert!(a.edit_mode && !c.egui_wants_keyboard_input());
    tap(&c, &mut a, Key::Z);
    assert!(a.dirty_songs.contains(&a.selected));
    tap(&c, &mut a, Key::Space);
    assert!(a.view().paused);
    assert_eq!(a.tab, WorkspaceTab::Pattern);
}
#[test]
fn more_stays_open_and_escape_dismisses_one_layer() {
    let c = egui::Context::default();
    let mut a = App::new_headless(&c);
    a.tab = WorkspaceTab::Listen;
    let seed = a.view().seed;
    click(&c, &mut a, "More");
    click(&c, &mut a, "+");
    assert_eq!(a.view().seed, seed + 1);
    assert!(egui::Popup::is_any_open(&c));
    tap(&c, &mut a, Key::Escape);
    assert!(!egui::Popup::is_any_open(&c) && a.view().playing);
    c.memory_mut(|m| m.request_focus(egui::Id::new("library-search")));
    frame(&c, &mut a, vec![]);
    assert!(c.egui_wants_keyboard_input());
    tap(&c, &mut a, Key::Escape);
    assert!(!c.egui_wants_keyboard_input() && a.view().playing);
    a.stage_mode = true;
    a.dialog = Some(Dialog::Help);
    tap(&c, &mut a, Key::Escape);
    assert!(a.stage_mode && a.dialog.is_none() && a.view().playing);
    tap(&c, &mut a, Key::Escape);
    assert!(!a.stage_mode && a.view().playing);
    tap(&c, &mut a, Key::Escape);
    assert!(!a.view().playing);
}
#[test]
fn library_matches_description_and_human_titles() {
    let a = App::new_headless(&egui::Context::default());
    let s = a.songs.iter().find(|s| s.name == "jane-1").unwrap();
    assert!(player::matches_query(s, "felt piano"));
    assert!(player::matches_query(s, "jane-1"));
    assert_eq!(
        player::title("orch2-04-throne-of-the-drowned-king"),
        "Throne of the Drowned King"
    );
    for invalid in ["", "0", "normal", "Stage"] {
        assert_eq!(controls::preview_mode(invalid), None);
    }
}
#[test]
fn navigation_coalesces_until_settled() {
    let c = egui::Context::default();
    let mut a = App::new_headless(&c);
    let start = a.selected;
    frame(&c, &mut a, vec![]);
    for _ in 0..5 {
        frame(&c, &mut a, vec![key(Key::PageDown, true)]);
    }
    assert_eq!(a.view().snap.unwrap().song, start);
    assert_eq!(
        a.interaction.pending.unwrap().0,
        (start + 1) % a.songs.len()
    );
    frame(&c, &mut a, vec![key(Key::PageDown, false)]);
    tap(&c, &mut a, Key::PageDown);
    assert_eq!(a.view().snap.unwrap().song, start);
    a.settle_navigation(&c, Instant::now() + Duration::from_secs(1));
    assert_eq!(a.view().snap.unwrap().song, (start + 2) % a.songs.len());
}
#[test]
fn reload_follows_playing_name() {
    let mut a = App::new_headless(&egui::Context::default());
    let mut lib = a.lib.clone();
    let next = (a.selected + 1) % a.songs.len();
    let name = a.songs[a.selected].name.clone();
    lib.songs.swap(next, a.selected);
    a.install_library(lib, PathBuf::new());
    assert_eq!(a.selected, next);
    assert_eq!(a.songs[a.view().snap.unwrap().song].name, name);
}
#[test]
fn repaint_waits_for_audition_and_peak_decay() {
    let mut a = App::new_headless(&egui::Context::default());
    a.stop();
    let mut v = a.view();
    let now = Instant::now();
    v.vu_l = 0.;
    v.vu_r = 0.;
    assert!(a.animate(&v, now));
    v.peak_l = 0.;
    v.peak_r = 0.;
    a.demo.band_peaks[0] = 0.2;
    assert!(a.animate(&v, now));
    a.demo.band_peaks[0] = 0.;
    assert!(!a.animate(&v, now));
    a.audition(0, 60, 0.5, 320.);
    assert!(a.animate(&v, now + Duration::from_millis(250)));
    assert!(!a.animate(&v, now + Duration::from_secs(2)));
}

#[test]
fn timeline_starts_at_clicked_position_in_seeded_form() {
    let c = egui::Context::default();
    let mut a = App::new_headless(&c);
    a.stop();
    a.tab = WorkspaceTab::Listen;
    let mut lib = a.lib.clone();
    let i = a.songs.iter().position(|s| s.sections.len() > 1).unwrap();
    a.select_song(i);
    let name0 = a.songs[i].sections[0].name.clone();
    let name1 = a.songs[i].sections[1].name.clone();
    lib.songs[i].forms = vec![format!("{name0} {name1}"), format!("{name1} {name0}")];
    a.install_library(lib, PathBuf::new());
    for seed in 1..100 {
        a.change_seed(seed, false);
        if a.active_form(&a.view()) == 1 {
            break;
        }
    }
    assert_eq!(a.active_form(&a.view()), 1);
    assert_eq!(a.order_pos_for_section(&a.view(), 0), 1);
    click(&c, &mut a, &name0);
    let s = a.view().snap.unwrap();
    assert_eq!((s.form, s.form_pos, s.section), (1, 1, 0));
}

#[test]
fn status_survives_simultaneous_audio_export_and_edit_warnings() {
    let ctx = egui::Context::default();
    let mut app = App::new_headless(&ctx);
    app.audio_error = Some("No device".into());
    app.exporting = true;
    app.dirty_songs.insert(app.selected);
    app.set_status("Could not save song", RED_LED);
    app.with_engine(|e| e.toggle_solo(0));
    frame(&ctx, &mut app, vec![]);
    let texts = frame(&ctx, &mut app, vec![]);
    for expected in [
        "No device",
        "Could not save song",
        "Unsaved songs",
        "Exporting WAV",
        "Unmute all",
    ] {
        assert!(
            texts.iter().any(|t| t.text.contains(expected)),
            "missing {expected}"
        );
    }
}

#[test]
fn failed_save_keeps_close_confirmation_open() {
    let ctx = egui::Context::default();
    let mut app = App::new_headless(&ctx);
    app.dirty_songs.insert(app.selected);
    app.dialog = Some(Dialog::Close);
    // An existing regular file can't be used as a song directory.
    app.sketch_dir = Some(PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/Cargo.toml"
    )));
    app.save_and_close(&ctx);
    assert!(!app.closing && app.dialog == Some(Dialog::Close));
    assert!(app.interaction.save_error.is_some());
    assert!(app.dirty_songs.contains(&app.selected));
}

#[test]
fn stage_track_chips_fit_a_large_ensemble() {
    let ctx = egui::Context::default();
    let mut app = App::new_headless(&ctx);
    app.stage_mode = true;
    let tracks = &mut app.songs[app.selected].tracks;
    tracks.resize(28, tracks[0].clone());
    for (i, t) in tracks.iter_mut().enumerate() {
        t.name = format!("Track {i}");
    }
    for size in [vec2(1024., 640.), vec2(1560., 920.), vec2(2560., 1440.)] {
        let screen = Rect::from_min_size(pos2(0., 0.), size);
        let raw = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        app.interaction.stage_activity = None;
        let _ = ctx.run_ui(raw.clone(), |ui| app.draw_frame(ui));
        let out = ctx.run_ui(raw, |ui| app.draw_frame(ui));
        let texts = collect_texts(&out.shapes);
        let names: Vec<_> = texts
            .iter()
            .filter(|t| t.text.starts_with("Track "))
            .collect();
        assert_eq!(names.len(), 28);
        for (i, t) in names.iter().enumerate() {
            assert!(screen.intersect(t.clip).expand(1.).contains_rect(t.bbox));
            assert!(names[..i].iter().all(|b| !b.bbox.intersects(t.bbox)));
        }
    }
}

#[test]
fn search_arrows_and_enter_browse_before_playing() {
    let c = egui::Context::default();
    let mut a = App::new_headless(&c);
    frame(&c, &mut a, vec![]);
    let first = a.selected;
    tap(&c, &mut a, Key::Slash);
    assert_eq!(a.tab, WorkspaceTab::Listen);
    assert!(c.memory(|m| m.has_focus(egui::Id::new("library-search"))));
    frame(&c, &mut a, vec![egui::Event::Text("felt piano".into())]);
    assert_eq!(a.search, "felt piano");
    tap(&c, &mut a, Key::ArrowDown);
    let target = a.interaction.highlight.unwrap();
    assert_eq!(a.view().snap.unwrap().song, first);
    tap(&c, &mut a, Key::Enter);
    assert_eq!(a.view().snap.unwrap().song, target);
    assert!(a.songs[target].mood.to_lowercase().contains("felt piano"));
    tap(&c, &mut a, Key::F2);
    assert!(a.search.is_empty());
}

#[test]
fn listen_mouse_and_function_keys_control_the_same_tracks() {
    let c = egui::Context::default();
    let mut a = App::new_headless(&c);
    a.tab = WorkspaceTab::Listen;
    click(&c, &mut a, "Solo");
    assert!(a.view().snap.unwrap().solo[0]);
    tap(&c, &mut a, Key::F10);
    assert!(!a.view().snap.unwrap().solo[0]);
    tap(&c, &mut a, Key::F9);
    assert!(a.view().snap.unwrap().muted[0]);
    click(&c, &mut a, "Unmute all");
    assert!(!a.view().snap.unwrap().muted[0]);
    tap(&c, &mut a, Key::F8);
    assert_eq!(a.view().loop_mode, LoopMode::LoopSection);
    tap(&c, &mut a, Key::F3);
    assert_eq!(a.tab, WorkspaceTab::Pattern);
    tap(&c, &mut a, Key::F4);
    assert_eq!(a.tab, WorkspaceTab::SynthLab);
    tap(&c, &mut a, Key::F5);
    assert_eq!(a.tab, WorkspaceTab::Mixer);
}
#[test]
fn invalid_order_input_is_preserved_for_repair() {
    let c = egui::Context::default();
    let mut a = App::new_headless(&c);
    frame(&c, &mut a, vec![]);
    let before = a.lib.songs[a.selected].forms.clone();
    a.form_buf = "no-such-section".into();
    click(&c, &mut a, "Set");
    assert_eq!(a.form_buf, "no-such-section");
    assert_eq!(a.status_color, RED_LED);
    assert_eq!(a.lib.songs[a.selected].forms, before);
}
#[test]
fn slider_double_click_restores_initial_value() {
    let c = egui::Context::default();
    theme::install(&c);
    let mut value = 0.6;
    let mut draw = |events| {
        let _ = c.run_ui(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ui| {
                ui.add(Slider::new(&mut value, 0.0..=1.0));
            },
        );
    };
    draw(vec![]);
    let pos = pos2(15., 12.);
    draw(vec![egui::Event::PointerMoved(pos)]);
    for pressed in [true, false, true, false] {
        draw(vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        }]);
    }
    assert_eq!(value, 0.6);
}

#[test]
fn picking_a_library_row_never_restarts_audio_until_play() {
    let ctx = egui::Context::default();
    let mut app = App::new_headless(&ctx);
    app.tab = WorkspaceTab::Listen;
    let current = app.view().snap.unwrap().song;
    let i = app.matches().into_iter().find(|&i| i != current).unwrap();
    let name = player::title(&app.songs[i].name);
    click(&ctx, &mut app, &name);
    assert_eq!(app.interaction.highlight, Some(i));
    app.settle_navigation(&ctx, Instant::now() + Duration::from_secs(2));
    assert_eq!(app.view().snap.unwrap().song, current);
    tap(&ctx, &mut app, Key::Enter);
    assert_eq!(app.view().snap.unwrap().song, i);
    assert!(app.follow && app.browse.is_none());
}
#[test]
fn preferences_restore_only_valid_values() {
    let mut app = App::new_headless(&egui::Context::default());
    let p: preferences::Preferences = serde_json::from_str(
        r#"{"song":"jane-1","workspace":"Mixer","volume":0.4,"size":[1024,640]}"#,
    )
    .unwrap();
    p.restore(&mut app);
    assert_eq!(app.songs[app.selected].name, "jane-1");
    assert_eq!(app.tab, WorkspaceTab::Mixer);
    assert_eq!(app.view().master, 0.4);
    assert_eq!(p.size(), [1024., 640.]);
    let p: preferences::Preferences =
        serde_json::from_str(r#"{"volume":-12,"size":[10,10]}"#).unwrap();
    p.restore(&mut app);
    assert_eq!(app.view().master, 0.4);
    assert_eq!(p.size(), [1560., 920.]);
}

#[test]
fn move_section_and_undo_with_mouse() {
    let ctx = egui::Context::default();
    let mut app = App::new_headless(&ctx);
    app.stop();
    let i = app.selected;
    let before = app.lib.songs[i].forms.clone();
    click(&ctx, &mut app, "Later");
    assert_ne!(app.lib.songs[i].forms, before);
    click(&ctx, &mut app, "Undo");
    assert_eq!(app.lib.songs[i].forms, before);
}
