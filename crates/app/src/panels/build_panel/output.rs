//! The log: only the rows in sight are laid out and painted, whatever a server
//! that runs for hours has printed.

use egui::text::{ByteIndex, LayoutJob, LayoutSection, TextFormat};
use egui::text_selection::LabelSelectionState;

use super::{BuildPanelAction, BuildRow, ProblemSeverity};

/// Where each row ends, from the top of the log. A long row wraps, so each is
/// measured, once for a width and a font.
#[derive(Default)]
pub(super) struct RowLayout {
    measured_for: Option<(f32, egui::FontId, f32)>,
    bottoms: Vec<f32>,
}

impl RowLayout {
    fn measure(&mut self, ui: &egui::Ui, rows: &[BuildRow]) {
        let width = ui.available_width();
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let key = Some((width, font.clone(), ui.ctx().pixels_per_point()));
        if self.measured_for != key || self.bottoms.len() > rows.len() {
            self.measured_for = key;
            self.bottoms.clear();
        }
        let spacing = ui.spacing().item_spacing.y;
        for row in &rows[self.bottoms.len()..] {
            let job = LayoutJob::simple(row.text.clone(), font.clone(), egui::Color32::PLACEHOLDER, width);
            let height = ui.fonts_mut(|fonts| fonts.layout_job(job)).size().y;
            self.bottoms.push(self.height() + height + spacing);
        }
    }

    fn height(&self) -> f32 {
        self.bottoms.last().copied().unwrap_or_default()
    }

    /// Forgets the first `count` rows, which the log no longer has.
    pub(super) fn drop_first(&mut self, count: usize) {
        let count = count.min(self.bottoms.len());
        let gone = count.checked_sub(1).map_or(0.0, |last| self.bottoms[last]);
        self.bottoms.drain(..count);
        self.bottoms.iter_mut().for_each(|bottom| *bottom -= gone);
    }
}

/// Draws `rows`, of which `dropped` came before the first and are gone. Returns
/// what was clicked.
pub(super) fn show(ui: &mut egui::Ui, rows: &[BuildRow], dropped: usize, layout: &mut RowLayout) -> Option<BuildPanelAction> {
    let mut clicked = None;
    egui::ScrollArea::vertical().id_salt("build_output").auto_shrink([false, true]).stick_to_bottom(true).show_viewport(ui, |ui, viewport| {
        layout.measure(ui, rows);
        ui.set_height(layout.height());
        let first = layout.bottoms.partition_point(|bottom| *bottom <= viewport.top());
        let top = first.checked_sub(1).map_or(0.0, |above| layout.bottoms[above]);
        let area = ui.max_rect();
        let in_sight = egui::Rect::from_min_max(egui::pos2(area.left(), area.top() + top), area.max);
        ui.scope_builder(egui::UiBuilder::new().max_rect(in_sight), |ui| {
            for (index, row) in rows.iter().enumerate().skip(first) {
                if index > first && layout.bottoms[index - 1] > viewport.bottom() {
                    break;
                }
                // By its place in the whole log, so text selected stays so while it scrolls.
                ui.push_id(dropped + index, |ui| {
                    if let Some(action) = show_row(ui, row) {
                        clicked = Some(action);
                    }
                });
            }
        });
    });
    clicked
}

fn show_row(ui: &mut egui::Ui, row: &BuildRow) -> Option<BuildPanelAction> {
    let Some(problem) = &row.problem else {
        if row.links.is_empty() {
            ui.monospace(&row.text);
        } else {
            show_links(ui, row);
        }
        return None;
    };
    let color = match problem.severity {
        ProblemSeverity::Error => ui.visuals().error_fg_color,
        ProblemSeverity::Warning => ui.visuals().warn_fg_color,
    };
    let response =
        ui.add(egui::Label::new(egui::RichText::new(&row.text).monospace().color(color)).sense(egui::Sense::click()));
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.clicked().then(|| BuildPanelAction::Open(problem.path.clone(), problem.line, problem.column))
}

/// A row with addresses in it, each opened in the browser by a click.
fn show_links(ui: &mut egui::Ui, row: &BuildRow) {
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let plain = ui.visuals().text_color();
    let link = ui.visuals().hyperlink_color;
    let mut job = LayoutJob { text: row.text.clone(), ..LayoutJob::default() };
    let mut push = |range: std::ops::Range<usize>, color, underline| {
        if !range.is_empty() {
            let format = TextFormat { font_id: font.clone(), color, underline, ..TextFormat::default() };
            job.sections.push(LayoutSection { leading_space: 0.0, byte_range: ByteIndex(range.start)..ByteIndex(range.end), format });
        }
    };
    let mut at = 0;
    for range in &row.links {
        push(at..range.start, plain, egui::Stroke::NONE);
        push(range.clone(), link, egui::Stroke::new(1.0, link));
        at = range.end;
    }
    push(at..row.text.len(), plain, egui::Stroke::NONE);

    let (pos, galley, response) = egui::Label::new(job).sense(egui::Sense::click()).layout_in_ui(ui);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, ui.is_enabled(), &row.text));
    let pointed = response.hover_pos().and_then(|pointer| {
        let chars = galley.cursor_from_pos(pointer - pos).index;
        let byte = row.text.char_indices().nth(usize::from(chars)).map_or(row.text.len(), |(byte, _)| byte);
        // The nearest character is told for the empty space after the text too.
        let is_on_text = galley.rows.iter().any(|line| line.rect().contains((pointer - pos).to_pos2()));
        row.links.iter().find(|range| is_on_text && range.contains(&byte))
    });
    LabelSelectionState::label_text_selection(ui, &response, pos, galley, plain, egui::Stroke::NONE);
    if let Some(range) = pointed {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        if response.clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(&row.text[range.clone()]));
        }
    }
}

#[cfg(test)]
#[path = "output_test.rs"]
mod output_test;
