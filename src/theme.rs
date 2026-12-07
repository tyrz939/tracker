//! Early-90s Tracker / Demoscene visual theme: ProTracker / FastTracker II chiseled 3D bevels,
//! midnight-indigo CRT steel chrome, phosphor accents, LCD readouts, and LED meters.

use eframe::egui::{
    self, Align2, Color32, FontId, Rect, Response, Sense, Stroke, Ui, pos2, vec2,
};

/// Base pixel font size (5x7 bitmap font: 16px = crisp 2x pixel scale).
pub const FONT: f32 = 16.0;
pub const FONT_SM: f32 = 12.0;
pub const FONT_LG: f32 = 24.0;

const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    let pr = ((r as u16 * a as u16 + 127) / 255) as u8;
    let pg = ((g as u16 * a as u16 + 127) / 255) as u8;
    let pb = ((b as u16 * a as u16 + 127) / 255) as u8;
    Color32::from_rgba_premultiplied(pr, pg, pb, a)
}

// --- Early-90s Amiga / PC Tracker Palette ---
/// Deep midnight void behind everything.
pub const VOID: Color32 = Color32::from_rgb(5, 7, 16);
/// Semi-translucent steel panel fill so the demoscene backdrop breathes softly through.
pub const PANEL: Color32 = rgba(15, 21, 40, 224);
/// Slightly brighter raised header / toolbar steel.
pub const PANEL_HI: Color32 = rgba(24, 34, 64, 232);
/// Recessed well (pattern grid, scope, LCD displays).
pub const WELL: Color32 = rgba(6, 9, 20, 232);
pub const WELL_SOLID: Color32 = Color32::from_rgb(7, 10, 22);

/// Chiseled 3D bevel edges (classic ProTracker / FT2 / ScreamTracker metallic steel).
pub const BEVEL_HI: Color32 = Color32::from_rgb(88, 114, 172);
pub const BEVEL_LO: Color32 = Color32::from_rgb(4, 6, 14);
pub const RULE: Color32 = rgba(46, 62, 104, 180);
pub const RULE_BAR: Color32 = rgba(78, 110, 176, 210);

/// Alternating pattern grid bars (translucent enough to catch subtle copper glow).
pub const BAR_A: Color32 = rgba(8, 12, 26, 218);
pub const BAR_B: Color32 = rgba(14, 20, 42, 222);
pub const BEAT_TINT: Color32 = rgba(22, 34, 66, 226);
pub const PLAY_ROW: Color32 = rgba(24, 78, 72, 238);
pub const EDIT_ROW: Color32 = rgba(78, 30, 62, 235);
pub const CURSOR_CELL: Color32 = rgba(255, 200, 72, 56);

/// Phosphor CRT inks.
pub const INK: Color32 = Color32::from_rgb(218, 230, 255);
pub const STEEL: Color32 = Color32::from_rgb(138, 160, 208);
pub const DIM: Color32 = Color32::from_rgb(94, 114, 158);
pub const FAINT: Color32 = Color32::from_rgb(54, 68, 102);

pub const CYAN: Color32 = Color32::from_rgb(66, 244, 255);
pub const AMBER: Color32 = Color32::from_rgb(255, 202, 74);
pub const AMBER_HOT: Color32 = Color32::from_rgb(255, 242, 168);
pub const PHOSPHOR: Color32 = Color32::from_rgb(68, 255, 138);
pub const MAGENTA: Color32 = Color32::from_rgb(255, 80, 188);
pub const COPPER: Color32 = Color32::from_rgb(255, 136, 64);
pub const RED_LED: Color32 = Color32::from_rgb(255, 58, 92);
pub const SOFT_NOTE: Color32 = Color32::from_rgb(136, 174, 198);

/// Installs the embedded pixel font and authentic early-90s egui visual style.
pub fn install(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "pixel".to_owned(),
        std::sync::Arc::new(
            egui::FontData::from_static(include_bytes!("../fonts/TrackerPixel.ttf")).tweak(
                egui::FontTweak {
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
    v.window_fill = Color32::from_rgb(15, 21, 40);
    v.panel_fill = Color32::TRANSPARENT;
    v.extreme_bg_color = WELL_SOLID;
    v.faint_bg_color = Color32::from_rgb(20, 28, 54);
    v.code_bg_color = WELL_SOLID;
    v.override_text_color = Some(INK);
    v.selection.bg_fill = Color32::from_rgb(38, 86, 128);
    v.selection.stroke = Stroke::new(1.0, CYAN);
    v.window_corner_radius = egui::CornerRadius::ZERO;
    v.menu_corner_radius = egui::CornerRadius::ZERO;
    v.window_shadow = egui::Shadow::NONE;
    v.popup_shadow = egui::Shadow::NONE;
    v.window_stroke = Stroke::new(1.0, BEVEL_HI);

    v.widgets.noninteractive.bg_fill = Color32::from_rgb(16, 22, 42);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, STEEL);
    v.widgets.inactive.bg_fill = Color32::from_rgb(24, 34, 62);
    v.widgets.inactive.weak_bg_fill = Color32::from_rgb(24, 34, 62);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, CYAN);
    v.widgets.hovered.bg_fill = Color32::from_rgb(38, 52, 92);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(38, 52, 92);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, AMBER_HOT);
    v.widgets.active.bg_fill = Color32::from_rgb(26, 76, 86);
    v.widgets.active.weak_bg_fill = Color32::from_rgb(26, 76, 86);
    v.widgets.active.fg_stroke = Stroke::new(1.0, PHOSPHOR);
    v.widgets.open.bg_fill = Color32::from_rgb(24, 34, 62);

    let edge = Stroke::new(1.0, Color32::from_rgb(64, 84, 134));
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
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, CYAN);
    v.widgets.active.bg_stroke = Stroke::new(1.0, AMBER);
    v.text_options.font_hinting = false;
    v.text_options.subpixel_binning = false;
    ctx.set_visuals(v);

    ctx.style_mut_of(egui::Theme::Dark, |s| {
        s.animation_time = 0.0;
        s.spacing.item_spacing = vec2(6.0, 4.0);
        s.spacing.button_padding = vec2(6.0, 3.0);
        s.spacing.slider_width = 72.0;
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

/// Draws a classic early-90s chiseled 3D beveled rectangle (`raised = true` for panels/buttons,
/// `raised = false` for recessed LCD wells & scopes).
pub fn draw_bevel(p: &egui::Painter, rect: Rect, fill: Color32, raised: bool) {
    p.rect_filled(rect, 0.0, fill);
    let (tl, br) = if raised {
        (BEVEL_HI, BEVEL_LO)
    } else {
        (BEVEL_LO, BEVEL_HI)
    };
    let r = rect.shrink(0.5);
    // Top + Left edge
    p.line_segment([r.left_top(), r.right_top()], Stroke::new(1.0, tl));
    p.line_segment([r.left_top(), r.left_bottom()], Stroke::new(1.0, tl));
    // Bottom + Right edge
    p.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, br));
    p.line_segment([r.right_top(), r.right_bottom()], Stroke::new(1.0, br));
}

/// Draws a chiseled panel chrome around an entire panel rect.
pub fn paint_panel_chrome(p: &egui::Painter, rect: Rect, fill: Color32) {
    draw_bevel(p, rect, fill, true);
    // Subtle inner groove along the bottom/top metallic lip.
    let inner = rect.shrink(2.0);
    p.rect_stroke(
        inner,
        0.0,
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(120, 152, 224, 34)),
        egui::StrokeKind::Inside,
    );
}

/// Measures the exact rendered pixel size of `text` in our monospace pixel font.
pub fn text_size(ui: &Ui, text: &str, font_size: f32) -> egui::Vec2 {
    ui.painter()
        .layout_no_wrap(text.to_owned(), FontId::monospace(font_size), Color32::WHITE)
        .size()
}

/// Truncates `text` cleanly at a whole-character boundary with `..` so it strictly fits within
/// `max_w` without ever slicing a pixel-font glyph in half.
pub fn fit_text(ui: &Ui, text: &str, font_size: f32, max_w: f32) -> String {
    if max_w <= 4.0 {
        return String::new();
    }
    if text_size(ui, text, font_size).x <= max_w {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut hi = chars.len();
    while hi > 0 {
        hi -= 1;
        let mut cand: String = chars[..hi].iter().collect();
        cand.push_str("..");
        if text_size(ui, &cand, font_size).x <= max_w {
            return cand;
        }
    }
    String::new()
}

/// Exact pixel width needed for a chiseled button holding `label` at `font_size` with room for
/// bevel borders, press shift, and optional active LED bar.
pub fn button_width(ui: &Ui, label: &str, font_size: f32, led_room: bool) -> f32 {
    let ts = text_size(ui, label, font_size);
    let pad_l = if led_room { 11.0 } else { 7.0 };
    let pad_r = 9.0;
    (ts.x + pad_l + pad_r).ceil()
}

/// Classic chiseled 90s tracker button (`FONT = 16px`) auto-sized from actual glyph metrics.
pub fn tracker_button(ui: &mut Ui, label: &str, active: bool, accent: Color32) -> Response {
    let w = button_width(ui, label, FONT, true).max(46.0);
    let h = (text_size(ui, label, FONT).y + 8.0).ceil().max(24.0);
    paint_button(ui, label, active, accent, FONT, vec2(w, h))
}

/// Compact chiseled 90s tracker button (`FONT_SM = 12px`) for dense toolbars & strips.
pub fn tracker_button_sm(ui: &mut Ui, label: &str, active: bool, accent: Color32) -> Response {
    let w = button_width(ui, label, FONT_SM, true).max(26.0);
    let h = (text_size(ui, label, FONT_SM).y + 7.0).ceil().max(20.0);
    paint_button(ui, label, active, accent, FONT_SM, vec2(w, h))
}

/// Sized chiseled button: honors `min_size` as a floor, automatically expanding if the real
/// rendered label needs more width or height so text can never clip.
pub fn tracker_button_sized(
    ui: &mut Ui,
    label: &str,
    active: bool,
    accent: Color32,
    min_size: egui::Vec2,
) -> Response {
    let font_size = if min_size.y <= 22.0 { FONT_SM } else { FONT };
    let min_w = button_width(ui, label, font_size, active);
    let min_h = (text_size(ui, label, font_size).y + 6.0).ceil();
    let size = vec2(min_size.x.max(min_w), min_size.y.max(min_h));
    paint_button(ui, label, active, accent, font_size, size)
}

fn paint_button(
    ui: &mut Ui,
    label: &str,
    active: bool,
    accent: Color32,
    font_size: f32,
    size: egui::Vec2,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let p = ui.painter();
    let pressed = resp.is_pointer_button_down_on() || active;
    let fill = if active {
        Color32::from_rgba_unmultiplied(
            (accent.r() as u16 / 4) as u8 + 12,
            (accent.g() as u16 / 4) as u8 + 16,
            (accent.b() as u16 / 4) as u8 + 26,
            245,
        )
    } else if resp.hovered() {
        Color32::from_rgb(36, 48, 86)
    } else {
        Color32::from_rgb(22, 30, 56)
    };
    draw_bevel(p, rect, fill, !pressed);
    if active {
        // Glowing phosphor LED bar at the left edge.
        p.rect_filled(
            Rect::from_min_size(
                pos2(rect.left() + 3.0, rect.top() + 4.0),
                vec2(3.0, (rect.height() - 8.0).max(4.0)),
            ),
            0.0,
            accent,
        );
    }
    let text_col = if active {
        accent
    } else if resp.hovered() {
        AMBER_HOT
    } else {
        INK
    };
    let shift = if pressed { 1.0 } else { 0.0 };
    let left_inset = if active { 7.0 } else { 2.0 };
    let text_area = Rect::from_min_max(
        pos2(rect.left() + left_inset, rect.top() + 1.0),
        pos2(rect.right() - 2.0, rect.bottom() - 1.0),
    );
    p.with_clip_rect(rect).text(
        pos2(text_area.center().x + shift, text_area.center().y + shift),
        Align2::CENTER_CENTER,
        label,
        FontId::monospace(font_size),
        text_col,
    );
    resp
}

/// Compact recessed LCD readout box (e.g. `BPM` / `128`, `POS` / `02/06`).
/// Automatically widens past `min_width` if `label` + `value` require more space, guaranteeing
/// crisp separation and zero overlap.
pub fn lcd_readout(ui: &mut Ui, label: &str, value: &str, value_color: Color32, min_width: f32) {
    let lw = text_size(ui, label, FONT_SM).x;
    let vw = text_size(ui, value, FONT).x;
    let needed = (6.0 + lw + 8.0 + vw + 6.0).ceil();
    let width = min_width.max(needed);
    let (rect, _) = ui.allocate_exact_size(vec2(width, 28.0), Sense::hover());
    let p = ui.painter();
    draw_bevel(p, rect, WELL, false);
    p.with_clip_rect(rect).text(
        pos2(rect.left() + 6.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::monospace(FONT_SM),
        DIM,
    );
    p.with_clip_rect(rect).text(
        pos2(rect.right() - 6.0, rect.center().y),
        Align2::RIGHT_CENTER,
        value,
        FontId::monospace(FONT),
        value_color,
    );
}

/// Section title strip inside panels (metallic bar with phosphor indicator).
pub fn section_bar(ui: &mut Ui, title: &str, right_hint: Option<&str>) {
    let w = ui.available_width().max(40.0);
    let (rect, _) = ui.allocate_exact_size(vec2(w, 22.0), Sense::hover());
    let p = ui.painter();
    draw_bevel(p, rect, PANEL_HI, true);
    p.rect_filled(
        Rect::from_min_size(pos2(rect.left() + 3.0, rect.top() + 4.0), vec2(4.0, rect.height() - 8.0)),
        0.0,
        CYAN,
    );
    let hint_w = right_hint
        .map(|h| text_size(ui, h, FONT_SM).x + 12.0)
        .unwrap_or(4.0);
    let title_avail = (rect.width() - 12.0 - hint_w).max(20.0);
    let title_font = if text_size(ui, title, FONT).x <= title_avail {
        FONT
    } else {
        FONT_SM
    };
    let title_clip = Rect::from_min_size(
        pos2(rect.left() + 10.0, rect.top()),
        vec2(title_avail, rect.height()),
    );
    p.with_clip_rect(title_clip).text(
        pos2(rect.left() + 11.0, rect.center().y),
        Align2::LEFT_CENTER,
        title,
        FontId::monospace(title_font),
        AMBER,
    );
    if let Some(hint) = right_hint {
        p.with_clip_rect(rect).text(
            pos2(rect.right() - 6.0, rect.center().y),
            Align2::RIGHT_CENTER,
            hint,
            FontId::monospace(FONT_SM),
            STEEL,
        );
    }
}

/// Draws a classic segmented stereo VU meter with peak-hold bars.
pub fn paint_stereo_vu(
    p: &egui::Painter,
    rect: Rect,
    vu_l: f32,
    vu_r: f32,
    peak_l: f32,
    peak_r: f32,
) {
    draw_bevel(p, rect, WELL, false);
    let inner = rect.shrink(3.0);
    let gap = 3.0;
    let bw = ((inner.width() - gap) * 0.5).max(4.0);
    let seg_h = 3.0;
    let seg_gap = 1.0;
    let n = ((inner.height() + seg_gap) / (seg_h + seg_gap))
        .floor()
        .max(1.0) as i32;

    for (ch, (lvl, pk)) in [(vu_l, peak_l), (vu_r, peak_r)].into_iter().enumerate() {
        let x = inner.left() + ch as f32 * (bw + gap);
        let lit = (lvl.sqrt().clamp(0.0, 1.0) * n as f32).round() as i32;
        let pk_seg = (pk.sqrt().clamp(0.0, 1.0) * n as f32).round() as i32 - 1;
        for s in 0..n {
            let y = inner.bottom() - (s as f32 + 1.0) * (seg_h + seg_gap) + seg_gap;
            let frac = s as f32 / n.max(1) as f32;
            let on_col = if frac >= 0.86 {
                RED_LED
            } else if frac >= 0.66 {
                AMBER
            } else {
                PHOSPHOR
            };
            let off_col = if frac >= 0.86 {
                Color32::from_rgb(36, 12, 22)
            } else if frac >= 0.66 {
                Color32::from_rgb(34, 28, 12)
            } else {
                Color32::from_rgb(12, 28, 24)
            };
            let is_peak = pk > 0.02 && s == pk_seg.clamp(0, n - 1);
            let col = if is_peak {
                AMBER_HOT
            } else if s < lit {
                on_col
            } else {
                off_col
            };
            p.rect_filled(Rect::from_min_size(pos2(x, y), vec2(bw, seg_h)), 0.0, col);
        }
    }
}

/// Compact horizontal per-channel activity meter inside a pattern column header.
pub fn paint_channel_vu(p: &egui::Painter, rect: Rect, level: f32, muted: bool) {
    p.rect_filled(rect, 0.0, Color32::from_rgb(6, 9, 18));
    let segs = 12i32;
    let gap = 1.0;
    let sw = ((rect.width() - gap * (segs - 1) as f32) / segs as f32).max(2.0);
    let lit = if muted {
        0
    } else {
        (level.sqrt().clamp(0.0, 1.0) * segs as f32).round() as i32
    };
    for s in 0..segs {
        let x = rect.left() + s as f32 * (sw + gap);
        let col = if s >= lit {
            Color32::from_rgb(16, 22, 38)
        } else if s >= segs - 2 {
            MAGENTA
        } else if s >= segs - 5 {
            AMBER
        } else {
            CYAN
        };
        p.rect_filled(
            Rect::from_min_size(pos2(x, rect.top()), vec2(sw, rect.height())),
            0.0,
            col,
        );
    }
}
