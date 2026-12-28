//! One of several things alike in a settings dialog, such as a language server:
//! a card with its name, whether it is there, and what can be done with it.

use crate::style::{icons, theme};

/// Whether what a card is about is there, told at its right.
pub enum Status {
    Ready(String),
    Missing(String),
    /// Being installed or deleted.
    Busy(String),
}

const PADDING: i8 = 12;
const NAME_SIZE: f32 = 15.0;
/// How far below its name what a card holds begins, and between two cards.
const GAP: f32 = 4.0;

/// Shows a card as wide as the dialog. `detail` tells more of `name`.
pub fn show(ui: &mut egui::Ui, name: &str, detail: &str, status: Option<Status>, body: impl FnOnce(&mut egui::Ui)) {
    // Without a fill: the light theme has fields and buttons in that color.
    egui::Frame::group(ui.style()).inner_margin(PADDING).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(name).strong().size(NAME_SIZE));
            if !detail.is_empty() {
                ui.weak(detail);
            }
            if let Some(status) = status {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| show_status(ui, status));
            }
        });
        ui.add_space(GAP);
        body(ui);
    });
    ui.add_space(GAP);
}

/// From the right to the left.
fn show_status(ui: &mut egui::Ui, status: Status) {
    match status {
        Status::Ready(text) => {
            ui.label(text);
            ui.colored_label(theme::ready_color(ui.visuals().dark_mode), icons::CHECK.to_string());
        }
        Status::Missing(text) => {
            ui.weak(text);
        }
        Status::Busy(text) => {
            ui.label(text);
            ui.spinner();
        }
    }
}

/// The fields of a card, their names in a column of their own. Each row is ended
/// by `rows`.
pub fn fields(ui: &mut egui::Ui, id: impl egui::AsIdSalt, rows: impl FnOnce(&mut egui::Ui)) {
    egui::Grid::new(id).num_columns(2).spacing([12.0, 8.0]).show(ui, rows);
}

/// A row of [`fields`] with a path to type.
pub fn path_field(ui: &mut egui::Ui, id: impl egui::AsIdSalt, label: &str, hint: &str, value: &mut String) {
    let label = ui.label(label);
    ui.add(egui::TextEdit::singleline(value).id_salt(id).hint_text(hint).desired_width(f32::INFINITY)).labelled_by(label.id);
    ui.end_row();
}

#[cfg(test)]
#[path = "settings_card_test.rs"]
mod settings_card_test;
