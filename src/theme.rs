//! Shared typography, surfaces and controls. All dimensions are logical points.
use eframe::egui::{
    self, Align2, Color32, FontId, Rect, Response, RichText, Sense, Stroke, Ui, pos2, vec2,
};

pub const FONT: f32 = 15.;
pub const FONT_SM: f32 = 13.;
pub const FONT_LG: f32 = 24.;
pub const GAP: f32 = 6.;
pub const PAD: i8 = 14;
pub const RADIUS: u8 = 6;
const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    let pr = ((r as u16 * a as u16 + 127) / 255) as u8;
    let pg = ((g as u16 * a as u16 + 127) / 255) as u8;
    let pb = ((b as u16 * a as u16 + 127) / 255) as u8;
    Color32::from_rgba_premultiplied(pr, pg, pb, a)
}

pub const VOID: Color32 = Color32::from_rgb(14, 17, 26);
pub const PANEL: Color32 = Color32::from_rgb(22, 26, 38);
pub const PANEL_HI: Color32 = Color32::from_rgb(35, 41, 57);
pub const WELL: Color32 = Color32::from_rgb(12, 15, 24);
pub const RULE: Color32 = Color32::from_rgb(47, 55, 73);
pub const RULE_BAR: Color32 = Color32::from_rgb(67, 79, 100);
pub const ACTIVE: Color32 = Color32::from_rgb(25, 62, 66);
pub const BAR_A: Color32 = VOID;
pub const BAR_B: Color32 = PANEL;
pub const BEAT_TINT: Color32 = PANEL_HI;
pub const PLAY_ROW: Color32 = ACTIVE;
pub const EDIT_ROW: Color32 = Color32::from_rgb(57, 37, 49);
pub const CURSOR_CELL: Color32 = rgba(255, 175, 110, 32);
pub const INK: Color32 = Color32::from_rgb(242, 245, 252);
pub const STEEL: Color32 = Color32::from_rgb(190, 199, 219);
pub const DIM: Color32 = Color32::from_rgb(165, 176, 200);
pub const FAINT: Color32 = Color32::from_rgb(100, 112, 133);
pub const CYAN: Color32 = Color32::from_rgb(92, 231, 205);
pub const AMBER: Color32 = Color32::from_rgb(255, 175, 121);
pub const AMBER_HOT: Color32 = Color32::from_rgb(255, 220, 179);
pub const PHOSPHOR: Color32 = Color32::from_rgb(165, 239, 222);
pub const MAGENTA: Color32 = Color32::from_rgb(219, 183, 255);
pub const COPPER: Color32 = AMBER;
pub const RED_LED: Color32 = Color32::from_rgb(255, 142, 151);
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
        s.spacing.item_spacing = vec2(GAP, 5.);
        s.spacing.button_padding = vec2(8., 4.);
        s.spacing.interact_size.y = 24.;
        s.spacing.slider_width = 84.;
        use egui::TextStyle::*;
        for (style, size) in [
            (Small, FONT_SM),
            (Body, FONT),
            (Button, FONT),
            (Heading, FONT_LG),
        ] {
            s.text_styles.insert(style, FontId::proportional(size));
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
        .layout_no_wrap(label.into(), FontId::proportional(size), INK)
        .size()
        .x
        .ceil()
        + 18.
}
pub fn tracker_button(ui: &mut Ui, label: &str, active: bool, accent: Color32) -> Response {
    tracker_button_sized(ui, label, active, accent, vec2(36., 30.))
}
pub fn tracker_button_sm(ui: &mut Ui, label: &str, active: bool, accent: Color32) -> Response {
    tracker_button_sized(ui, label, active, accent, vec2(24., 22.))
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
    let bg = if r.is_pointer_button_down_on() {
        RULE_BAR
    } else if r.hovered() {
        RULE
    } else if active {
        ACTIVE
    } else {
        PANEL_HI
    };
    surface(ui.painter(), rect, bg);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(size),
        if active { accent } else { INK },
    );
    focus(ui, &r);
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}
pub fn tab(ui: &mut Ui, label: &str, active: bool) -> Response {
    let r = ui.add(
        egui::Button::new(
            RichText::new(label)
                .size(16.)
                .color(if active { CYAN } else { STEEL }),
        )
        .frame(false)
        .min_size(vec2(70., 34.)),
    );
    if active || r.hovered() || r.has_focus() {
        ui.painter().hline(
            r.rect.x_range(),
            r.rect.bottom(),
            Stroke::new(2., if active { CYAN } else { STEEL }),
        );
    }
    r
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
    let d = if primary { 46. } else { 34. };
    let (r, res) = ui.allocate_exact_size(vec2(d, d), Sense::click());
    let p = ui.painter();
    let c = r.center();
    let ink = if primary { VOID } else { INK };
    let fill = match (primary, res.is_pointer_button_down_on(), res.hovered()) {
        (true, true, _) => STEEL,
        (true, _, true) => PHOSPHOR,
        (true, _, _) => CYAN,
        (_, true, _) => RULE_BAR,
        (_, _, true) => RULE,
        _ => Color32::TRANSPARENT,
    };
    p.circle_filled(c, d / 2., fill);
    let bar = |x| {
        p.rect_filled(
            Rect::from_center_size(c + vec2(x, 0.), vec2(4., 16.)),
            1,
            ink,
        )
    };
    match kind {
        Stop => {
            p.rect_filled(Rect::from_center_size(c, vec2(13., 13.)), 2, ink);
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
pub fn lcd_readout(ui: &mut Ui, label: &str, value: &str, value_color: Color32, min_width: f32) {
    let lw = text_size(ui, label, FONT_SM).x;
    let vw = text_size(ui, value, FONT).x;
    let needed = (6.0 + lw + 8.0 + vw + 6.0).ceil();
    let width = min_width.max(needed);
    let (rect, _) = ui.allocate_exact_size(vec2(width, 28.0), Sense::hover());
    let p = ui.painter();
    surface(p, rect, WELL);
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

pub fn section_bar(ui: &mut Ui, title: &str, hint: Option<&str>) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.), Sense::hover());
    let p = ui.painter();
    p.text(
        r.left_center(),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(16.),
        INK,
    );
    if let Some(h) = hint {
        p.text(
            r.right_center(),
            Align2::RIGHT_CENTER,
            h,
            FontId::proportional(FONT_SM),
            DIM,
        );
    }
    p.hline(r.x_range(), r.bottom(), Stroke::new(1., RULE));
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
