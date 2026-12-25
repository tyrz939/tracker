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
            docs: files::Documents::load(&lib, None),
            picker: Default::default(),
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
        for dialog in [
            Dialog::Help,
            Dialog::Reload,
            Dialog::Close,
            Dialog::New,
            Dialog::Rename,
            Dialog::PickInstrument,
            Dialog::UseInstrument,
        ] {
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
    let rows = a.matches();
    let pos = rows.iter().position(|i| *i == start).unwrap();
    frame(&c, &mut a, vec![]);
    for _ in 0..5 {
        frame(&c, &mut a, vec![key(Key::PageDown, true)]);
    }
    assert_eq!(a.view().snap.unwrap().song, start);
    assert_eq!(
        a.interaction.pending.unwrap().0,
        rows[(pos + 1) % rows.len()]
    );
    frame(&c, &mut a, vec![key(Key::PageDown, false)]);
    tap(&c, &mut a, Key::PageDown);
    assert_eq!(a.view().snap.unwrap().song, start);
    a.settle_navigation(&c, Instant::now() + Duration::from_secs(1));
    assert_eq!(a.view().snap.unwrap().song, rows[(pos + 2) % rows.len()]);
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
        "Exporting",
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
    click(&c, &mut a, "Apply");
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

// Tests exercise the real library loader in a private sketchbook. No test
// writes to the user's songs, exports or preferences.
struct Sketchbook(PathBuf);
impl Sketchbook {
    fn new(a: &mut App) -> Self {
        use std::fs;
        let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target");
        fs::create_dir_all(&parent).unwrap();
        let dir = parent.join(format!(
            "test-sketch-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let book = Self(dir);
        for entry in fs::read_dir("data/sketch").unwrap().flatten() {
            if entry.path().extension().is_some_and(|x| x == "toml") {
                fs::copy(entry.path(), book.0.join(entry.file_name())).unwrap();
            }
        }
        a.stop();
        a.install_library(engine::library_live(&book.0).unwrap(), book.0.clone());
        book
    }
}
impl Drop for Sketchbook {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}
#[test]
fn edit_save_reload_and_restart_every_collection() {
    let mut a = App::new_headless(&Default::default());
    let book = Sketchbook::new(&mut a);
    let mut banks = HashSet::new();
    let ids = a
        .songs
        .iter()
        .enumerate()
        .filter(|(i, s)| banks.insert(SongBank::for_song(&s.name, *i)))
        .map(|(_, s)| s.name.clone())
        .collect::<Vec<_>>();
    for id in ids {
        let index = a.songs.iter().position(|s| s.name == id).unwrap();
        a.select_song(index);
        let owned = a.docs.owns(index);
        let original = a.lib.songs[index].gain;
        a.lib.songs[index].gain = 0.81;
        a.commit_song_edit(index);
        let path = a.save_song(index).unwrap_or_else(|e| panic!("{id}: {e}"));
        let saved = a.songs[a.selected].name.clone();
        assert_eq!(path.parent().unwrap(), book.0);
        assert_eq!(owned, id == saved);
        if !owned {
            assert_eq!(a.lib.songs[index].gain, original);
            assert!(player::title(&saved).contains("edited"));
        }
        a.lib.songs[a.selected].gain = 0.82;
        a.commit_song_edit(a.selected);
        assert_eq!(a.save_song(a.selected).unwrap(), path);
        a.reload_from_disk();
        assert_eq!(a.songs[a.selected].name, saved);
        assert!(a.status.starts_with("Reloaded"), "{}", a.status);
        let startup = engine::library_live(&book.0).unwrap();
        assert!(crate::model::check(&startup).is_empty());
        assert_eq!(
            startup.songs.iter().find(|s| s.name == saved).unwrap().gain,
            0.82
        );
        if !owned {
            assert_eq!(
                startup.songs.iter().find(|s| s.name == id).unwrap().gain,
                original
            );
        }
    }
}
#[test]
fn invalid_save_and_numbered_exports_protect_existing_files() {
    let mut a = App::new_headless(&Default::default());
    let book = Sketchbook::new(&mut a);
    let i = a.selected;
    let path = a.save_song(i).unwrap();
    let before = std::fs::read(&path).unwrap();
    a.lib.songs[i].forms = vec!["MissingSection".into()];
    assert!(a.save_song(i).is_err());
    assert_eq!(std::fs::read(path).unwrap(), before);
    let publish = |bytes: &str| {
        files::publish_wav(&book.0, "demo", |p| {
            std::fs::write(p, bytes).map_err(|e| e.to_string())
        })
        .unwrap()
        .0
    };
    let wav = publish("old");
    assert!(files::publish_wav::<()>(&book.0, "cancel", |_| Err("cancelled".into())).is_err());
    assert!(!book.0.join("cancel.wav").exists());

    assert!(publish("new").ends_with("demo-2.wav"));
    assert_eq!(std::fs::read(wav).unwrap(), b"old");
}
#[test]
fn changes_preserve_other_effects_and_bar_lanes() {
    let lib = engine::library();
    let mut s = lib
        .songs
        .iter()
        .find(|s| s.sections.values().any(|x| x.tempo.is_some()))
        .unwrap()
        .clone();
    let name = s
        .sections
        .iter()
        .find(|(_, x)| x.tempo.is_some())
        .unwrap()
        .0
        .clone();
    let bar = s.sec_bar(&s.sections[&name]);
    let bars = s.sections[&name].bars;
    let original =
        crate::pattern::tempo(s.sections[&name].tempo.as_ref().unwrap(), bars, bar).unwrap();
    for n in [bars + 1, bars, 1] {
        editor::resize_section_bars(&mut s, &name, n).unwrap();
        let lane =
            crate::pattern::tempo(s.sections[&name].tempo.as_ref().unwrap(), n, bar).unwrap();
        if n == bars {
            assert_eq!(lane, original);
        }
    }
    let t = s.tracks[0].name.clone();
    let token = editor::replace_pitch("5!:e6:v46", "5,");
    assert_eq!(token, "5,!:e6:v46");
    editor::set_cell(&mut s, &name, &t, 0, 0, &token).unwrap();
    editor::set_cell_fx(&mut s, &name, &t, 0, 0, "e4").unwrap();
    assert_eq!(editor::expanded_tokens(&s, &name, &t, 0)[0], "5,!:v46:e4");
}
#[test]
fn key_repeats_do_not_trigger_transport_or_commands() {
    let c = egui::Context::default();
    let mut a = App::new_headless(&c);
    a.stop();
    for k in [Key::Enter, Key::Space, Key::F6, Key::F9, Key::F10, Key::F11] {
        // egui calculates repeat from keys_down, regardless of the incoming flag.
        let _ = c.run_ui(
            egui::RawInput {
                events: vec![key(k, true)],
                ..Default::default()
            },
            |_| {},
        );
        frame(&c, &mut a, vec![key(k, true)]);

        frame(&c, &mut a, vec![key(k, false)]);
        assert!(
            a.dialog.is_none() && !a.stage_mode && !a.view().playing,
            "{k:?}"
        );
    }
}
#[test]
fn escape_blurs_fields_before_stopping() {
    let c = egui::Context::default();
    let mut a = App::new_headless(&c);
    frame(&c, &mut a, vec![]);
    for field in ["note-field", "chord-field", "order-field"] {
        let id = egui::Id::new(field);
        c.memory_mut(|m| m.request_focus(id));
        frame(&c, &mut a, vec![]);
        assert!(c.memory(|m| m.has_focus(id)));
        tap(&c, &mut a, Key::Escape);
        assert!(a.view().playing, "{field}");
        assert!(!c.memory(|m| m.has_focus(id)));
    }
    tap(&c, &mut a, Key::Escape);
    assert!(!a.view().playing);
}
#[test]
fn pending_song_wins_over_old_playback_and_respects_filters() {
    let c = egui::Context::default();
    let mut a = App::new_headless(&c);
    for k in [Key::Space, Key::Enter] {
        a.search = if k == Key::Space {
            "jane-1"
        } else {
            "demo-01-cracktro"
        }
        .into();
        let expected = a.matches()[0];
        tap(&c, &mut a, Key::PageDown);
        assert_eq!(a.interaction.pending.unwrap().0, expected);
        tap(&c, &mut a, k);
        assert_eq!(a.view().snap.unwrap().song, expected);
        assert!(a.interaction.pending.is_none());
    }
    a.tab = WorkspaceTab::Listen;
    a.songs[a.selected].forms.clear();
    tap(&c, &mut a, Key::ArrowRight);
}
#[test]
fn edit_and_export_highlight_and_name_new_song_without_playback_change() {
    let c = egui::Context::default();
    let mut a = App::new_headless(&c);
    a.tab = WorkspaceTab::Listen;
    let old = a.selected;
    let other = a.matches().into_iter().find(|&i| i != old).unwrap();
    a.interaction.highlight = Some(other);
    assert_eq!(a.export_target(), other);
    click(&c, &mut a, "Edit");
    assert_eq!(a.selected, other);
    assert_eq!(a.view().snap.unwrap().song, old);
    tap(&c, &mut a, Key::F6);
    assert!(a.dialog == Some(Dialog::New));
    a.docs.name = "New Test".into();
    a.name_song(false).unwrap();
    assert_eq!(a.songs[a.selected].name, "custom-new-test");
    a.docs.name = "Another Day".into();
    a.name_song(true).unwrap();
    assert_eq!(player::title(&a.songs[a.selected].name), "Another Day");
    assert_eq!(a.view().snap.unwrap().song, old);
}

#[test]
fn repeated_part_and_new_sections_use_the_active_arrangement() {
    let c = egui::Context::default();
    let mut a = App::new_headless(&c);
    let i = a.selected;
    a.stop();
    let first = a.lib.songs[i].forms[0].clone();
    let src = first.split_whitespace().next().unwrap();
    a.lib.songs[i].forms = vec![first.clone(), format!("{src} {src}")];
    let name = editor::duplicate_in(&mut a.lib.songs[i], src, 1).unwrap();
    let blank = editor::blank_in(&mut a.lib.songs[i], 2, 1);
    assert_eq!(a.lib.songs[i].forms[0], first);
    assert!(a.lib.songs[i].forms[1].ends_with(&format!("{name} {blank}")));
    a.commit_song_edit(i);
    for seed in 1..100 {
        a.change_seed(seed, false);
        if a.active_form(&a.view()) == 1 {
            break;
        }
    }
    assert_eq!(a.active_form(&a.view()), 1);
    for pos in [1, 2] {
        let sec = a.songs[i].forms[1][pos];
        a.browse = Some(sec);
        a.follow = false;
        a.interaction.order_pos = Some(pos);
        a.loop_shown(&a.view());
        let v = a.view();
        assert_eq!(v.snap.unwrap().form_pos, pos);
        assert!(v.loop_mode == LoopMode::LoopSection);
        a.follow = true;
        a.stop();
        assert_eq!(a.shown_section(&a.view()), sec);
    }
}
#[test]
fn picker_assignment_history_is_local_to_each_song() {
    let c = egui::Context::default();
    let mut a = App::new_headless(&c);
    let i = a.selected;
    let old = a.lib.songs[i].tracks[0].inst.clone();
    let j = a.inst_names.iter().position(|n| n != &old).unwrap();
    a.tab = WorkspaceTab::Mixer;
    a.dialog = Some(Dialog::PickInstrument);
    a.picker.search = a.inst_names[j].clone();
    for _ in 0..4 {
        frame(&c, &mut a, vec![]);
    }
    click(&c, &mut a, "Use");
    assert_eq!(a.lib.songs[i].tracks[0].inst, a.inst_names[j]);
    a.select_song((i + 1) % a.songs.len());
    assert!(!a.history.can_undo());
    a.select_song(i);
    assert_eq!(
        a.history.undo(a.lib.songs[i].clone()).unwrap().tracks[0].inst,
        old
    );
    assert_eq!(picker::instrument("o2_fl"), "Flute");
    assert_eq!(picker::track("vc"), "Cello");
}
#[test]
fn focused_save_applies_valid_order_and_rejects_bad_text() {
    let c = egui::Context::default();
    let mut a = App::new_headless(&c);
    let book = Sketchbook::new(&mut a);
    frame(&c, &mut a, vec![]);
    let id = egui::Id::new("order-field");
    c.memory_mut(|m| m.request_focus(id));
    let orig = a.form_buf.clone();
    a.form_buf = "NotASection".into();
    a.save_focused(&c, &a.view());
    assert!(a.status.starts_with("Not saved"), "{}", a.status);
    a.form_buf = format!("{orig} {orig}");
    let expected = a.form_buf.clone();
    let form = a.active_form(&a.view());
    a.save_focused(&c, &a.view());
    let disk = engine::library_live(&book.0).unwrap();
    assert_eq!(disk.songs[a.selected].forms[form], expected);
}
#[test]
fn cursor_skips_filtered_tracks_and_alternatives_refresh_the_note() {
    let c = egui::Context::default();
    let mut a = App::new_headless(&c);
    a.stop();
    let i = a
        .songs
        .iter()
        .position(|s| s.tracks.len() > 12 && s.tracks.iter().any(|t| t.bus != s.tracks[0].bus))
        .unwrap();
    a.select_song(i);
    a.track_filter = TrackFilter::Bus(a.songs[i].tracks[0].bus);
    let visible = a.visible_tracks(i, a.shown_section(&a.view()));
    for t in visible.iter().cycle().skip(1).take(visible.len()) {
        tap(&c, &mut a, Key::ArrowRight);
        assert_eq!(a.cursor_track, *t);
    }
    a.track_filter = TrackFilter::All;
    a.cursor_track = a.songs[i].tracks.len() - 1;
    a.interaction.column_reveal = true;
    frame(&c, &mut a, vec![]);
    assert!(!a.interaction.column_reveal);
    a.play_selected();
    let mut v = a.view();
    let sec = a.shown_section(&v);
    let t = a.cursor_track;
    let _ = c.run_ui(Default::default(), |ui| a.tracker_ui(ui, &mut v));
    a.cell_buf = "stale".into();
    v.snap.as_mut().unwrap().choice[sec][t] += 1;
    let _ = c.run_ui(Default::default(), |ui| a.tracker_ui(ui, &mut v));
    assert_ne!(a.cell_buf, "stale");
}
#[test]
fn stopped_track_switches_wait_for_play_and_leave_other_songs_alone() {
    let c = egui::Context::default();
    let mut a = App::new_headless(&c);
    a.stop();
    a.follow = false;
    a.browse = Some(1);
    for (tab, button, solo) in [
        (WorkspaceTab::Pattern, "M", false),
        (WorkspaceTab::Mixer, "Solo", true),
    ] {
        a.tab = tab;
        click(&c, &mut a, button);
        assert!(!a.view().playing);
        assert!(a.switch_on(None, 0, solo));
        assert!(!a.follow);
        assert_eq!(a.browse, Some(1));
    }
    a.stage_mode = true;
    let label = picker::track(&a.songs[a.selected].tracks[0].name);
    click(&c, &mut a, &format!("Off · {label}"));
    assert!(!a.view().playing);
    assert!(!a.switch_on(None, 0, false));
    a.stage_mode = false;
    a.play_selected();
    let old = a.selected;
    assert!(a.view().snap.unwrap().solo[0]);
    a.open_editor((a.selected + 1) % a.songs.len());
    tap(&c, &mut a, Key::F9);
    tap(&c, &mut a, Key::F10);
    assert_eq!(a.view().snap.unwrap().song, old);
    a.start_at(0, 0);
    let s = a.view().snap.unwrap();
    assert!(s.muted[0] && s.solo[0]);
}

#[test]
fn volume_zero_and_closing_mid_export_are_visible() {
    let c = egui::Context::default();
    let mut a = App::new_headless(&c);
    let p: preferences::Preferences = serde_json::from_str(r#"{"volume":0}"#).unwrap();
    p.restore(&mut a);
    assert!(a.status.contains("Volume is zero"));
    a.exporting = true;
    a.docs.export_title = "Example".into();
    a.dialog = Some(Dialog::Close);
    frame(&c, &mut a, vec![]);
    assert!(
        frame(&c, &mut a, vec![])
            .iter()
            .any(|t| t.text.contains("cancels the export of Example"))
    );
}

fn pointer(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    }
}
#[test]
fn mixer_number_drag_undo_and_numeric_escape() {
    let c = egui::Context::default();
    let mut a = App::new_headless(&c);
    a.tab = WorkspaceTab::Mixer;
    frame(&c, &mut a, vec![]);
    let labels = frame(&c, &mut a, vec![]);
    let gain = labels.iter().find(|t| t.text == "Gain").unwrap();
    let pos = labels
        .iter()
        .filter(|t| {
            t.bbox.right() < gain.bbox.left()
                && (t.bbox.center().y - gain.bbox.center().y).abs() < 4.
                && t.text.parse::<f64>().is_ok()
        })
        .max_by(|a, b| a.bbox.right().total_cmp(&b.bbox.right()))
        .unwrap()
        .bbox
        .center();
    let before = a.lib.songs[a.selected].gain;
    frame(&c, &mut a, vec![egui::Event::PointerMoved(pos)]);
    frame(&c, &mut a, vec![pointer(pos, true)]);
    let end = pos + vec2(31., 0.);
    frame(&c, &mut a, vec![egui::Event::PointerMoved(end)]);
    frame(&c, &mut a, vec![pointer(end, false)]);
    assert_ne!(before, a.lib.songs[a.selected].gain);
    assert_eq!(
        a.history
            .undo(a.lib.songs[a.selected].clone())
            .unwrap()
            .gain,
        before
    );
    frame(&c, &mut a, vec![egui::Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        frame(&c, &mut a, vec![pointer(pos, pressed)]);
    }
    assert!(c.egui_wants_keyboard_input());
    tap(&c, &mut a, Key::Escape);
    assert!(a.view().playing);
}
#[test]
fn slider_reset_does_not_cross_document_or_strip_boundaries() {
    let c = egui::Context::default();
    theme::install(&c);
    for (key, start) in [
        ((0, 1, 0), 0.1),
        ((0, 2, 0), 0.2),
        ((0, 2, 1), 0.6),
        ((1, 2, 1), 0.9),
    ] {
        let mut value = start;
        let mut draw = |events| {
            let _ = c.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    ui.push_id(key, |ui| {
                        ui.add(Slider::new(&mut value, 0.0..=1.0).text("Volume"))
                    });
                },
            );
        };
        let pos = pos2(15., 12.);
        // Separate the pairs by more than the multi-click interval.
        for _ in 0..45 {
            draw(vec![]);
        }
        draw(vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false, true, false] {
            draw(vec![pointer(pos, pressed)]);
        }
        assert_eq!(value, start, "{key:?}");
    }
}

#[test]
fn pattern_header_selects_instead_of_muting() {
    let c = egui::Context::default();
    let mut a = App::new_headless(&c);
    let label = format!("02 {}", picker::track(&a.songs[a.selected].tracks[1].name));
    click(&c, &mut a, &label);
    assert_eq!(a.cursor_track, 1);
    assert!(!a.view().snap.unwrap().muted[1]);
}

#[test]
fn held_backspace_delete_and_arrows_reach_the_search_field() {
    let c = egui::Context::default();
    let mut a = App::new_headless(&c);
    a.tab = WorkspaceTab::Listen;
    frame(&c, &mut a, vec![]);
    c.memory_mut(|m| m.request_focus(egui::Id::new("library-search")));
    frame(&c, &mut a, vec![egui::Event::Text("abcdef".into())]);
    for k in [Key::Backspace, Key::ArrowLeft, Key::Delete] {
        for _ in 0..2 {
            frame(&c, &mut a, vec![key(k, true)]);
        }
        frame(&c, &mut a, vec![key(k, false)]);
    }
    assert_eq!(a.search, "ab");
    for _ in 0..2 {
        frame(
            &c,
            &mut a,
            vec![key(Key::C, true), egui::Event::Text("c".into())],
        );
    }
    frame(&c, &mut a, vec![key(Key::C, false)]);
    assert_eq!(a.search, "abcc");
    assert!(a.view().playing);
}
#[test]
fn save_all_reports_every_conflict_and_still_writes_good_songs() {
    let c = egui::Context::default();
    let mut a = App::new_headless(&c);
    let book = Sketchbook::new(&mut a);
    let indices = (0..a.songs.len())
        .filter(|&i| a.docs.owns(i))
        .take(3)
        .collect::<Vec<_>>();
    for &i in indices.iter().rev() {
        a.lib.songs[i].gain = 0.73;
        a.commit_song_edit(i);
    }
    for &i in &indices[..2] {
        a.lib.songs[i].forms = vec!["MissingPart".into()];
    }
    std::fs::write(book.0.join("broken.toml"), "[").unwrap();
    a.dialog = Some(Dialog::Close);
    a.save_and_close(&c);
    let msg = a.interaction.save_error.as_ref().unwrap();
    let positions = indices[..2]
        .iter()
        .map(|&i| msg.find(&player::title(&a.songs[i].name)).unwrap())
        .collect::<Vec<_>>();
    assert!(positions[0] < positions[1]);
    assert!(!a.closing);
    assert_eq!(a.dirty_songs.len(), 2);
    assert!(!a.dirty_songs.contains(&indices[2]));
}
#[test]
fn external_changes_offer_copy_deleted_files_can_be_recreated() {
    let mut a = App::new_headless(&Default::default());
    let _book = Sketchbook::new(&mut a);
    let i = a.selected;
    let path = a.save_song(i).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(a.save_song(i).unwrap(), path);
    let changed = format!(
        "{}\n# another editor\n",
        std::fs::read_to_string(&path).unwrap()
    );
    std::fs::write(&path, &changed).unwrap();
    a.commit_song_edit(i);
    assert!(a.save_song(i).is_err());
    assert_eq!(a.docs.conflict, Some(i));
    assert!(a.dirty_songs.contains(&i));
    a.save_target(i, true);
    assert_eq!(std::fs::read_to_string(path).unwrap(), changed);
    assert!(a.docs.conflict.is_none());
    assert_ne!(a.selected, i);
    assert!(a.songs[a.selected].name.ends_with("-edit"));
}
#[test]
fn rename_then_reuse_numbered_title_and_save_from_highlight() {
    let mut a = App::new_headless(&Default::default());
    let book = Sketchbook::new(&mut a);
    let title = "Symphony 5 Allegro";
    a.docs.name = title.into();
    a.name_song(false).unwrap();
    let i = a.selected;
    assert_eq!(player::title(&a.songs[i].name), title);
    let original = a.save_song(i).unwrap();
    a.tab = WorkspaceTab::Listen;
    a.select_song(0);
    a.interaction.highlight = Some(i);
    a.request_name(true);
    assert_eq!(a.docs.name, title);
    a.docs.name = "Bar".into();
    a.name_song(true).unwrap();
    a.save_current_song();
    assert_eq!(
        engine::read_song(&std::fs::read_to_string(&original).unwrap())
            .unwrap()
            .name,
        "custom-bar"
    );
    a.docs.name = title.into();
    a.name_song(false).unwrap();
    let new_path = a.save_song(a.selected).unwrap();
    assert_ne!(new_path, original);
    assert_eq!(a.matches()[0], i);
    assert!(crate::model::check(&engine::library_live(&book.0).unwrap()).is_empty());
}
#[test]
fn save_copy_keeps_original_player_and_switches() {
    let mut a = App::new_headless(&Default::default());
    let _book = Sketchbook::new(&mut a);
    let i = (0..a.songs.len()).find(|&i| !a.docs.owns(i)).unwrap();
    a.select_song(i);
    let n = a.songs.len();
    a.save_current_song();
    assert_eq!(a.songs.len(), n);
    assert_eq!(a.status, "No changes to save");
    a.start_at(0, 4);
    a.with_engine(|e| {
        e.toggle_mute(0);
        e.toggle_solo(1);
        e.set_paused(true);
    });
    let original = a.view().snap.unwrap();
    a.lib.songs[i].gain = 0.91;
    a.commit_song_edit(i);
    a.save_current_song();
    let v = a.view();
    let now = v.snap.unwrap();
    assert!(v.paused);
    assert_eq!(
        (now.song, now.step, now.form),
        (i, original.step, original.form)
    );
    assert_eq!(now.solo, original.solo);
    assert_eq!(now.muted, original.muted);
    assert_ne!(a.selected, i);
    assert!(a.status.contains("variations"));
}
#[test]
fn temporary_loop_and_edit_position_survive_transport_correctly() {
    let mut a = App::new_headless(&Default::default());
    a.with_engine(|e| e.set_loop_mode(LoopMode::PlayOnce));
    a.edit_mode = true;
    a.browse = Some(1);
    a.follow = false;
    a.play_selected();
    assert!(!a.follow);
    assert_eq!(a.browse, Some(1));
    a.loop_shown(&a.view());
    assert!(a.view().loop_mode == LoopMode::LoopSection);
    a.stop();
    assert!(a.view().loop_mode == LoopMode::PlayOnce);
    a.loop_shown(&a.view());
    a.select_song((a.selected + 1) % a.songs.len());
    a.play_selected();
    assert!(a.view().loop_mode == LoopMode::PlayOnce);
}
#[test]
fn picker_is_bound_to_song_and_assigning_clears_variants() {
    let c = egui::Context::default();
    let mut a = App::new_headless(&c);
    let i = a.selected;
    let other = (i + 1) % a.songs.len();
    a.navigate(other, &a.view());
    a.picker.bind(&mut a.interaction, i, &a.songs[i].name, 0);
    assert!(a.interaction.pending.is_none());
    a.lib.songs[i].tracks[0].alt = vec![a.inst_names[0].clone()];
    a.assign_instrument(0, 0);
    assert!(a.lib.songs[i].tracks[0].alt.is_empty());
    a.dialog = Some(Dialog::PickInstrument);
    a.select_song(other);
    frame(&c, &mut a, vec![]);
    assert!(a.dialog.is_none());
    a.dialog = Some(Dialog::UseInstrument);
    a.selected_inst = usize::MAX;
    a.install_library(a.lib.clone(), PathBuf::new());
    assert!(a.dialog.is_none());
    assert!(a.selected_inst < a.inst_names.len());
}
#[test]
fn vertical_cursor_scroll_reaches_last_row() {
    let c = egui::Context::default();
    let mut a = App::new_headless(&c);
    a.stop();
    a.edit_mode = true;
    let i = a.selected;
    let s = a.shown_section(&a.view());
    let name = a.songs[i].sections[s].name.clone();
    editor::resize_section_bars(&mut a.lib.songs[i], &name, 12).unwrap();
    a.commit_song_edit(i);
    frame(&c, &mut a, vec![]);
    tap(&c, &mut a, Key::ArrowUp);
    assert!(a.cursor_row > 40);
    for _ in 0..30 {
        frame(&c, &mut a, vec![]);
    }
    let number = a.row_text(a.cursor_row);
    let labels = frame(&c, &mut a, vec![]);
    assert!(
        labels
            .iter()
            .any(|t| t.text == number && t.clip.contains_rect(t.bbox))
    );
}

#[test]
fn invalid_instrument_or_octave_is_rejected_before_commit() {
    let mut a = App::new_headless(&Default::default());
    let i = a
        .songs
        .iter()
        .position(|s| s.name.starts_with("orch2-"))
        .unwrap();
    a.select_song(i);
    let (track, octave) = (0..a.lib.songs[i].tracks.len())
        .find_map(|ti| {
            let mut song = a.lib.songs[i].clone();
            song.tracks[ti].octave = 0;
            a.validate_song(&song).is_err().then_some((ti, 0))
        })
        .unwrap();
    let before = a.lib.songs[i].tracks[track].octave;
    assert!(!a.change_octave(track, octave));
    assert_eq!(a.lib.songs[i].tracks[track].octave, before);
    assert_eq!(a.status_color, RED_LED);
    let old = a.lib.songs[i].tracks[track].inst.clone();
    let sound = a
        .inst_names
        .iter()
        .position(|n| {
            let mut song = a.lib.songs[i].clone();
            song.tracks[track].inst = n.clone();
            song.tracks[track].alt.clear();
            a.validate_song(&song).is_err()
        })
        .unwrap();
    a.assign_instrument(track, sound);
    assert_eq!(a.lib.songs[i].tracks[track].inst, old);
    assert!(!a.history.can_undo());
}
#[test]
fn keyboard_cancel_does_not_create_a_song() {
    let c = egui::Context::default();
    let mut a = App::new_headless(&c);
    let n = a.songs.len();
    a.request_name(false);
    a.docs.name = "Do not create".into();
    for _ in 0..4 {
        frame(&c, &mut a, vec![]);
    }
    tap(&c, &mut a, Key::Tab);
    tap(&c, &mut a, Key::Tab);
    tap(&c, &mut a, Key::Enter);
    assert!(a.dialog.is_none());
    assert_eq!(a.songs.len(), n);
}

#[test]
fn listening_switches_are_silent_and_the_scroll_hint_reports_visible_rows() {
    let c = egui::Context::default();
    let mut a = App::new_headless(&c);
    a.stop();
    a.tab = WorkspaceTab::Listen;
    let i = a
        .songs
        .iter()
        .enumerate()
        .max_by_key(|(_, song)| song.tracks.len())
        .unwrap()
        .0;
    a.select_song(i);
    let n = a.songs[i].tracks.len();
    let labels = frame(&c, &mut a, vec![]);
    let visible = labels.iter().filter(|t| t.text == "Mute").count();
    assert!(visible > 0);
    if visible < n {
        assert!(
            labels
                .iter()
                .any(|t| t.text.contains(&format!("of {n}, scroll for more")))
        );
    }
    click(&c, &mut a, "Mute");
    assert!(a.switch_on(None, 0, false));
    assert!(!a.view().playing);
    click(&c, &mut a, "Unmute all");
    assert!(!a.switch_on(None, 0, false));
    assert!(!a.view().playing);
}
#[test]
fn saving_a_copy_keeps_the_cell_being_edited() {
    let mut a = App::new_headless(&Default::default());
    let _book = Sketchbook::new(&mut a);
    let i = (0..a.songs.len())
        .find(|&i| !a.docs.owns(i) && a.songs[i].sections.len() > 1 && a.songs[i].tracks.len() > 2)
        .unwrap();
    a.select_song(i);
    a.tab = WorkspaceTab::Pattern;
    a.edit_mode = true;
    (a.follow, a.browse) = (false, Some(1));
    (a.cursor_row, a.cursor_track) = (7, 2);
    a.commit_song_edit(i);
    a.save_target(i, false);
    assert_ne!(a.selected, i);
    assert_eq!((a.follow, a.browse), (false, Some(1)));
    assert_eq!((a.cursor_row, a.cursor_track), (7, 2));
}
#[test]
fn saving_an_unedited_song_leaves_its_file_and_comments_alone() {
    let mut a = App::new_headless(&Default::default());
    let book = Sketchbook::new(&mut a);
    let i = (0..a.songs.len()).find(|&i| a.docs.owns(i)).unwrap();
    let path = book.0.join(format!("{}.toml", a.songs[i].name));
    let before = std::fs::read(&path).unwrap();
    a.save_target(i, false);
    assert_eq!(a.status, "No changes to save");
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_file(&path).unwrap();
    a.save_target(i, false);
    assert!(path.exists());
}
#[test]
fn an_out_of_range_song_can_still_be_repaired() {
    let mut a = App::new_headless(&Default::default());
    let (i, t) = (0..a.songs.len())
        .find_map(|i| {
            let song = &a.lib.songs[i];
            (0..song.tracks.len()).find_map(|t| {
                let mut worse = song.clone();
                worse.tracks[t].octave += 3;
                a.validate_change(song, &worse).is_err().then_some((i, t))
            })
        })
        .unwrap();
    a.select_song(i);
    let good = a.lib.songs[i].tracks[t].octave;
    assert!(!a.change_octave(t, good + 3));
    assert_eq!(a.lib.songs[i].tracks[t].octave, good);
    a.lib.songs[i].tracks[t].octave = good + 3;
    assert!(a.change_octave(t, good));
    assert!(a.validate_song(&a.lib.songs[i]).is_ok());
}
