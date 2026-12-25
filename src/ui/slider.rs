//! Retain egui's numeric editor, keyboard and drag behavior. A double-click
//! on the rail restores the first value shown for this control.
use super::*;
use egui::emath::Numeric;
use std::ops::RangeInclusive;

pub(super) struct Slider<'a, T> {
    value: &'a mut T,
    range: RangeInclusive<T>,
    label: &'static str,
    suffix: &'static str,
    decimals: Option<usize>,
    log: bool,
    reset: Option<T>,
}
impl<'a, T: Numeric> Slider<'a, T> {
    pub(super) fn new(value: &'a mut T, range: RangeInclusive<T>) -> Self {
        Self {
            value,
            range,
            label: "",
            suffix: "",
            decimals: None,
            log: false,
            reset: None,
        }
    }
    pub(super) fn text(mut self, label: &'static str) -> Self {
        self.label = label;
        self
    }
    pub(super) fn suffix(mut self, s: &'static str) -> Self {
        self.suffix = s;
        self
    }
    pub(super) fn logarithmic(mut self, b: bool) -> Self {
        self.log = b;
        self
    }
    pub(super) fn fixed_decimals(mut self, n: usize) -> Self {
        self.decimals = Some(n);
        self
    }
    pub(super) fn reset_to(mut self, n: T) -> Self {
        self.reset = Some(n);
        self
    }
}
impl<T: Numeric> egui::Widget for Slider<'_, T> {
    fn ui(self, ui: &mut Ui) -> egui::Response {
        let id = ui.id().with((ui.next_auto_id(), self.label, "initial"));
        let reset = self.reset.unwrap_or_else(|| {
            T::from_f64(ui.data_mut(|d| *d.get_temp_mut_or_insert_with(id, || self.value.to_f64())))
        });
        let valid = std::cell::Cell::new(None);
        let mut widget = egui::Slider::new(self.value, self.range)
            .custom_parser(|text| {
                let number = text
                    .trim()
                    .replace('−', "-")
                    .replace(',', ".")
                    .parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite());
                valid.set(Some(number.is_some()));
                number
            })
            .logarithmic(self.log)
            .suffix(self.suffix);
        if !self.label.is_empty() {
            widget = widget.text(self.label);
        }
        if let Some(n) = self.decimals {
            widget = widget.fixed_decimals(n);
        }
        let mut r = ui.add(widget);
        if let Some(ok) = valid.get()
            && let Some(focus) = ui.memory(|m| m.focused())
        {
            ui.data_mut(|d| d.insert_temp(focus.with("invalid-number"), !ok));
        }
        let rail = r.hover_pos().is_some_and(|pos| {
            if ui.layout().prefer_right_to_left() {
                pos.x >= r.rect.right() - ui.spacing().slider_width
            } else {
                pos.x <= r.rect.left() + ui.spacing().slider_width
            }
        });
        if rail
            && ui.input(|i| {
                i.pointer
                    .button_double_clicked(egui::PointerButton::Primary)
            })
        {
            *self.value = reset;
            r.mark_changed();
        }
        r.on_hover_text(
            "Drag to adjust. Click the number to type a value. Double-click the slider to reset.",
        )
    }
}
