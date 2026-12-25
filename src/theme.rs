//! Shared typography, surfaces and controls. All dimensions are logical points.
use eframe::egui::{self, Align2, Color32, FontId, Rect, Response, Sense, Stroke, Ui, pos2, vec2};

pub const FONT: f32 = 15.;
pub const FONT_SM: f32 = 13.;
pub const FONT_LG: f32 = 24.;
pub const GAP: f32 = 5.;

pub const PAD: i8 = 10;
pub const RADIUS: u8 = 0;
// Sixteen flat VGA-style inks. The same dark blue is used behind light text
// and as the foreground on inverse-video selection bars.
pub const WELL: Color32 = Color32::from_rgb(3, 8, 28);
pub const VOID: Color32 = Color32::from_rgb(7, 17, 52);
pub const PANEL: Color32 = Color32::from_rgb(13, 31, 86);
pub const PANEL_HI: Color32 = Color32::from_rgb(25, 51, 119);
pub const RULE: Color32 = Color32::from_rgb(39, 69, 136);
pub const RULE_BAR: Color32 = Color32::from_rgb(80, 113, 180);
pub const ACTIVE: Color32 = Color32::from_rgb(6, 71, 99);
pub const INK: Color32 = Color32::from_rgb(248, 250, 255);
pub const STEEL: Color32 = Color32::from_rgb(201, 219, 255);
pub const DIM: Color32 = Color32::from_rgb(168, 192, 240);
pub const CYAN: Color32 = Color32::from_rgb(78, 241, 255);
pub const AMBER: Color32 = Color32::from_rgb(255, 222, 92);
pub const PHOSPHOR: Color32 = Color32::from_rgb(97, 248, 150);
pub const RED_LED: Color32 = Color32::from_rgb(255, 151, 151);
pub const MAGENTA: Color32 = Color32::from_rgb(246, 168, 255);
pub const EDIT_ROW: Color32 = Color32::from_rgb(64, 32, 77);
pub const FAINT: Color32 = DIM;
pub const BAR_A: Color32 = VOID;
pub const BAR_B: Color32 = PANEL;
pub const BEAT_TINT: Color32 = PANEL_HI;
pub const PLAY_ROW: Color32 = ACTIVE;
pub const CURSOR_CELL: Color32 = RULE;
pub const AMBER_HOT: Color32 = AMBER;
pub const COPPER: Color32 = AMBER;
pub const SOFT_NOTE: Color32 = STEEL;
pub fn install(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    let mut v = egui::Visuals::dark();
    v.panel_fill = VOID;
    v.window_fill = PANEL;
    v.extreme_bg_color = WELL;
    v.selection.bg_fill = ACTIVE;
    v.selection.stroke = Stroke::new(1., CYAN);
    v.override_text_color = Some(INK);
    v.window_stroke = Stroke::new(1., RULE_BAR);
    v.slider_trailing_fill = true;

    v.window_corner_radius = 0.into();
    v.menu_corner_radius = 0.into();
    v.window_shadow = egui::epaint::Shadow::NONE;
    v.popup_shadow = egui::epaint::Shadow::NONE;
    v.handle_shape = egui::style::HandleShape::Rect { aspect_ratio: 0.5 };
    for (w, bg, edge, fg) in [
        (&mut v.widgets.noninteractive, PANEL, RULE, STEEL),
        (&mut v.widgets.inactive, PANEL_HI, RULE_BAR, INK),
        (&mut v.widgets.hovered, RULE, CYAN, INK),
        (&mut v.widgets.active, ACTIVE, CYAN, CYAN),
        (&mut v.widgets.open, ACTIVE, CYAN, CYAN),
    ] {
        w.corner_radius = RADIUS.into();
        w.bg_fill = bg;
        w.weak_bg_fill = bg;
        w.fg_stroke = Stroke::new(1.5, fg);
        w.bg_stroke = Stroke::new(1., edge);
    }
    ctx.set_visuals(v);
    ctx.style_mut_of(egui::Theme::Dark, |s| {
        s.animation_time = 0.;
        s.spacing.item_spacing = vec2(GAP, 4.);
        s.spacing.button_padding = vec2(7., 4.);
        s.spacing.interact_size.y = 24.;
        s.spacing.slider_width = 84.;
        use egui::TextStyle::*;
        for (style, size) in [
            (Small, FONT_SM),
            (Body, FONT),
            (Button, FONT),
            (Heading, FONT_LG),
        ] {
            s.text_styles.insert(style, FontId::monospace(size));
        }
        s.text_styles.insert(Monospace, FontId::monospace(14.));
    });
}
pub fn surface(p: &egui::Painter, rect: Rect, fill: Color32) {
    p.rect_filled(rect, RADIUS, fill);
}
pub fn text_size(ui: &Ui, text: &str, font_size: f32) -> egui::Vec2 {
    ui.painter()
        .layout_no_wrap(
            text.to_owned(),
            FontId::monospace(font_size),
            Color32::WHITE,
        )
        .size()
}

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

pub fn button_width(ui: &Ui, label: &str, size: f32, _active: bool) -> f32 {
    ui.painter()
        .layout_no_wrap(label.into(), FontId::monospace(size), INK)
        .size()
        .x
        .ceil()
        + 14.
}
pub fn tracker_button(ui: &mut Ui, label: &str, active: bool, accent: Color32) -> Response {
    tracker_button_sized(ui, label, active, accent, vec2(36., 30.))
}
pub fn tracker_button_sm(ui: &mut Ui, label: &str, active: bool, accent: Color32) -> Response {
    tracker_button_sized(ui, label, active, accent, vec2(26., 24.))
}
pub fn focus(ui: &Ui, r: &Response) {
    if r.has_focus() {
        ui.painter().rect_stroke(
            r.rect,
            RADIUS,
            Stroke::new(1.5, CYAN),
            egui::StrokeKind::Inside,
        );
    }
}
pub fn tracker_button_sized(
    ui: &mut Ui,
    label: &str,
    active: bool,
    accent: Color32,
    min: egui::Vec2,
) -> Response {
    let size = if min.y <= 24. { FONT_SM } else { FONT };
    let (rect, r) = ui.allocate_exact_size(
        vec2(button_width(ui, label, size, active).max(min.x), min.y),
        Sense::click(),
    );

    let down = r.is_pointer_button_down_on();
    let (bg, fg) = if !ui.is_enabled() {
        (VOID, DIM)
    } else if down {
        (INK, VOID)
    } else if active {
        (if r.hovered() { INK } else { accent }, VOID)
    } else if r.hovered() {
        (RULE, INK)
    } else {
        (PANEL_HI, INK)
    };
    bevel(ui.painter(), rect, bg, down);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::monospace(size),
        fg,
    );
    focus(ui, &r);
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}
fn bevel(p: &egui::Painter, r: Rect, bg: Color32, down: bool) {
    surface(p, r, bg);
    let (a, b) = if down { (WELL, DIM) } else { (RULE_BAR, WELL) };
    p.hline(r.x_range(), r.top(), Stroke::new(1., a));
    p.vline(r.left(), r.y_range(), Stroke::new(1., a));
    p.hline(r.x_range(), r.bottom() - 1., Stroke::new(2., b));
    p.vline(r.right() - 1., r.y_range(), Stroke::new(2., b));
}
pub fn tab(ui: &mut Ui, label: &str, active: bool) -> Response {
    tracker_button_sized(ui, label, active, CYAN, vec2(0., 30.))
}
#[derive(Clone, Copy)]
pub enum Icon {
    Play,
    Pause,
    Stop,
    Previous,
    Next,
}
pub fn icon(ui: &mut Ui, kind: Icon, hint: &str) -> Response {
    use Icon::*;
    let primary = matches!(kind, Play | Pause);

    let w = if primary { 92. } else { 34. };
    let (r, res) = ui.allocate_exact_size(vec2(w, 36.), Sense::click());
    let p = ui.painter();
    let c = r.center() - vec2(if primary { 28. } else { 0. }, 0.);
    let ink = if primary { VOID } else { INK };
    let down = res.is_pointer_button_down_on();
    let fill = if primary {
        if down {
            CYAN
        } else if res.hovered() {
            INK
        } else {
            AMBER
        }
    } else if down {
        ACTIVE
    } else if res.hovered() {
        RULE
    } else {
        PANEL_HI
    };
    bevel(p, r, fill, down);
    if primary {
        p.text(
            r.center() + vec2(10., 0.),
            Align2::CENTER_CENTER,
            if matches!(kind, Play) {
                "Play"
            } else {
                "Pause"
            },
            FontId::monospace(17.),
            ink,
        );
    }
    let bar = |x| {
        p.rect_filled(
            Rect::from_center_size(c + vec2(x, 0.), vec2(4., 16.)),
            0,
            ink,
        )
    };
    match kind {
        Stop => {
            p.rect_filled(Rect::from_center_size(c, vec2(13., 13.)), 0, ink);
        }
        Pause => {
            bar(-4.);
            bar(4.);
        }
        _ => {
            let dir = if matches!(kind, Previous) { -1. } else { 1. };
            let w = if primary { 9. } else { 7. };
            if !primary {
                bar(dir * 7.);
            }
            p.add(egui::Shape::convex_polygon(
                vec![
                    c + vec2(-dir * 5., -w),
                    c + vec2(dir * w, 0.),
                    c + vec2(-dir * 5., w),
                ],
                ink,
                Stroke::NONE,
            ));
        }
    }
    focus(ui, &res);
    res.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(hint)
}

pub fn section_bar(ui: &mut Ui, title: &str, hint: Option<&str>) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.), Sense::hover());
    if !ui.is_rect_visible(r) {
        return;
    }
    let p = ui.painter();
    let a = p.text(
        r.left_center() + vec2(8., 0.),
        Align2::LEFT_CENTER,
        title,
        FontId::monospace(16.),
        AMBER,
    );
    let end = if let Some(h) = hint {
        p.text(
            r.right_center() - vec2(6., 0.),
            Align2::RIGHT_CENTER,
            h,
            FontId::monospace(FONT_SM),
            STEEL,
        )
        .left()
            - 6.
    } else {
        r.right()
    };
    for dy in [-2., 2.] {
        let y = r.center().y + dy;
        p.hline(r.left()..=r.left() + 4., y, Stroke::new(1., RULE_BAR));
        if end > a.right() + 6. {
            p.hline(a.right() + 6. ..=end, y, Stroke::new(1., RULE_BAR));
        }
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
    surface(p, rect, WELL);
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

            let off_col = PANEL_HI;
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
    p.rect_filled(rect, 0.0, WELL);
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
            PANEL_HI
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
