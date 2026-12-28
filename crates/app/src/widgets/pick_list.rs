//! A list picked from by typing: the command palette, Go to File and the recent
//! files. The caller filters; the field, the keys and the rows are here.

use crate::widgets::modal::TitleBar;

/// One thing to pick.
pub struct Row {
    pub label: String,
    /// Tells it from others of the same name.
    pub detail: String,
    /// The keys that do the same, at the right.
    pub keys: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    Row(usize),
    /// Escape, its button, or a click beside it.
    Closed,
}

const WIDTH: f32 = 560.0;
const HEIGHT: f32 = 380.0;

/// Shows the list called `title`. `rows` are those `query` leaves; another
/// query starts at the first of them again.
pub fn show(ui: &egui::Ui, id: &str, title: &str, query: &mut String, selected: &mut usize, rows: &[Row]) -> Option<Pick> {
    *selected = (*selected).min(rows.len().saturating_sub(1));
    let mut pick = None;
    let modal = egui::Modal::new(egui::Id::new(id)).show(ui.ctx(), |ui| {
        ui.set_width(WIDTH.min(ui.ctx().content_rect().width() - 48.0));
        let bar = TitleBar::show(ui, title);
        let field = ui.add(egui::TextEdit::singleline(query).desired_width(f32::INFINITY));
        field.request_focus();

        let (down, up, enter, escape) = ui.input(|i| {
            let pressed = |key| i.key_pressed(key);
            (pressed(egui::Key::ArrowDown), pressed(egui::Key::ArrowUp), pressed(egui::Key::Enter), pressed(egui::Key::Escape))
        });
        if escape {
            pick = Some(Pick::Closed);
        }
        let before = *selected;
        if down && *selected + 1 < rows.len() {
            *selected += 1;
        }
        if up {
            *selected = selected.saturating_sub(1);
        }
        if enter && !rows.is_empty() {
            pick = Some(Pick::Row(*selected));
        }
        let has_moved = *selected != before || field.changed();

        ui.separator();
        if rows.is_empty() {
            ui.weak(fg_i18n::t().common.no_matches);
        }
        egui::ScrollArea::vertical().max_height(HEIGHT).auto_shrink([false, true]).show(ui, |ui| {
            // The scroll bar floats over what is under it: the keys.
            ui.set_width(ui.available_width() - ui.spacing().scroll.bar_width - ui.spacing().item_spacing.x);
            for (index, row) in rows.iter().enumerate() {
                let shown = show_row(ui, row, index == *selected);
                if shown.clicked() {
                    pick = Some(Pick::Row(index));
                }
                if has_moved && index == *selected {
                    shown.scroll_to_me(None);
                }
            }
        });
        if field.changed() {
            *selected = 0;
        }
        if bar.finish(ui) {
            pick = Some(Pick::Closed);
        }
    });
    if pick.is_none() && modal.backdrop_response.clicked() {
        pick = Some(Pick::Closed);
    }
    pick
}

/// As wide as the list, so that the selection is seen as a row.
fn show_row(ui: &mut egui::Ui, row: &Row, is_selected: bool) -> egui::Response {
    let mut parts = egui::Atoms::new(row.label.as_str());
    if !row.detail.is_empty() {
        parts.push_right(egui::RichText::new(&row.detail).weak());
    }
    parts.push_right(egui::Atom::grow());
    if !row.keys.is_empty() {
        parts.push_right(egui::RichText::new(&row.keys).weak());
    }
    ui.add(egui::Button::selectable(is_selected, parts).min_size(egui::vec2(ui.available_width(), 0.0)).truncate())
}

#[cfg(test)]
#[path = "pick_list_test.rs"]
mod pick_list_test;
