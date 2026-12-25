//! Breakpoint gutter (`PLAN.md` Track 23 Phase 2): a click-to-toggle dot
//! column, leftmost in the gutter — the universal IDE convention (VS Code,
//! IntelliJ both put it left of the line numbers).
//!
//! Deliberately **not** built the way `folding::show_fold_gutter` is:
//! that function only makes a row interactive when it already has
//! something to show (a fold marker) — every other row is skipped
//! entirely. A breakpoint column has the opposite requirement: the user
//! must be able to click *any* line to create its first breakpoint, so
//! every currently-shaped row gets an interactive rect here, not just
//! rows already in `breakpoints`.

use egui::Sense;
use fg_core::{Breakpoint, Document, EditedLines};
use fg_i18n::{msg, t};
use syntax::InputEdit;

use super::breakpoint_dialog::{self, Kind};
use super::text_area::TextAreaOutput;
use crate::style::theme;

/// Always reserved for a debuggable document (`widget.rs` gates this on
/// `syntax::is_debuggable`), regardless of whether any
/// breakpoint is set yet — unlike every other gutter column here, whose
/// width is reserved only once there's already something to show, this one
/// exists specifically so the user has somewhere to click to create the
/// first mark.
pub(super) const BREAKPOINT_GUTTER_WIDTH: f32 = 12.0;

/// Paints a dot on every currently-shaped line that has a breakpoint, each kind
/// marked apart, and adds or removes one when any line in the column is
/// clicked. A right click offers the other kinds too. `gutter_left` is
/// this column's own left edge — flush against the pane's left edge, the
/// outermost sliver of the gutter.
pub(super) fn show_breakpoint_gutter(
    ui: &egui::Ui,
    out: &TextAreaOutput,
    doc: &mut Document,
    editor_id: egui::Id,
    gutter_left: f32,
    dark_mode: bool,
) {
    let radius = (BREAKPOINT_GUTTER_WIDTH * 0.35).min(out.row_height * 0.35);

    let has_expressions = doc.language.is_some_and(syntax::is_read_by_debugger);
    let mut first = 0;
    // A wrapped line is several rows sharing one breakpoint, its dot on the
    // first of them.
    for rows in out.row_galleys.chunk_by(|a, b| a.0 == b.0) {
        let line = rows[0].0;
        let y = out.content_origin.y + out.row_offsets[first] as f32 * out.row_height;
        first += rows.len();
        let row = egui::Rect::from_min_size(
            egui::pos2(gutter_left, y),
            egui::vec2(BREAKPOINT_GUTTER_WIDTH, out.row_height),
        );
        let rect = row.with_max_y(y + rows.len() as f32 * out.row_height);
        let mut response = ui.interact(rect, editor_id.with(("breakpoint", line)), Sense::click());
        let current = doc.breakpoints.get(&line);
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::Checkbox,
                true,
                current.is_some(),
                msg::breakpoint_on_line(line + 1),
            )
        });
        match current {
            None | Some(Breakpoint::Always) => {}
            Some(Breakpoint::When(condition)) => response = response.on_hover_text(msg::pauses_when(condition)),
            Some(Breakpoint::OnHit(count)) => response = response.on_hover_text(msg::pauses_on_hit(*count)),
            Some(Breakpoint::Log(message)) => response = response.on_hover_text(msg::logs_message(message)),
        }
        paint_dot(ui.painter(), row.center(), radius, current, response.hovered(), dark_mode);

        let mut toggled = response.clicked();
        response.context_menu(|ui| {
            let (toggle, dialogs): (_, &[_]) = match current {
                None if !has_expressions => {
                    (t().debug.add_breakpoint, &[(t().debug.add_conditional_breakpoint, Kind::HitCount)])
                }
                None => (
                    t().debug.add_breakpoint,
                    &[
                        (t().debug.add_conditional_breakpoint, Kind::Condition),
                        (t().debug.add_log_point, Kind::LogMessage),
                    ],
                ),
                Some(_) if !has_expressions => (t().debug.remove_breakpoint, &[(t().debug.edit_breakpoint, Kind::HitCount)]),
                Some(_) => (t().debug.remove_breakpoint, &[(t().debug.edit_breakpoint, Kind::Condition)]),
            };
            if ui.button(toggle).clicked() {
                toggled = true;
                ui.close();
            }
            for (label, kind) in dialogs {
                if ui.button(*label).clicked() {
                    breakpoint_dialog::open(ui.ctx(), editor_id, line, current, *kind);
                    ui.close();
                }
            }
        });
        if toggled {
            toggle(doc, line);
        }
    }
}

/// Takes the breakpoint on `line` away, of whatever kind, or sets one there.
pub(super) fn toggle(doc: &mut Document, line: usize) {
    if doc.breakpoints.remove(&line).is_none() {
        doc.breakpoints.insert(line, Breakpoint::default());
    }
}

/// One line's dot: filled for a breakpoint, with an "=" cut out of it for one
/// that pauses only sometimes, a diamond for a log point, and an outline where a
/// click would add one.
fn paint_dot(
    painter: &egui::Painter,
    center: egui::Pos2,
    radius: f32,
    breakpoint: Option<&Breakpoint>,
    hovered: bool,
    dark_mode: bool,
) {
    let color = theme::breakpoint(dark_mode);
    let Some(breakpoint) = breakpoint else {
        if hovered {
            painter.circle_stroke(center, radius, egui::Stroke::new(1.0, color));
        }
        return;
    };
    if let Breakpoint::Log(_) = breakpoint {
        let corners = [egui::Vec2::UP, egui::Vec2::RIGHT, egui::Vec2::DOWN, egui::Vec2::LEFT];
        let corners = corners.map(|corner| center + corner * radius * 1.2).to_vec();
        painter.add(egui::Shape::convex_polygon(corners, color, egui::Stroke::NONE));
        return;
    }
    painter.circle_filled(center, radius, color);
    if *breakpoint != Breakpoint::Always {
        for dy in [-0.3, 0.3] {
            let y = center.y + radius * dy;
            let half = radius * 0.55;
            painter.hline(center.x - half..=center.x + half, y, egui::Stroke::new(1.0, egui::Color32::WHITE));
        }
    }
}

/// Keeps `doc`'s breakpoints, and the marks of the linter and of names without
/// an import, on their code through `edit`, which made `old_text` into `new_text`.
pub(crate) fn move_breakpoints(doc: &mut Document, old_text: &str, new_text: &str, edit: &InputEdit) {
    super::missing_imports::move_marks(doc, edit);
    crate::linting::move_marks(doc, edit);
    if doc.breakpoints.is_empty() {
        return;
    }
    // Lines both taken out and put in: maybe several changes, far apart, which
    // `edit` covers as if they were one.
    let start = edit.start_position.row;
    if edit.old_end_position.row > start && edit.new_end_position.row > start {
        doc.breakpoints = fg_core::follow_breakpoints(&doc.breakpoints, old_text, new_text);
        return;
    }
    let line_start = edit.start_byte - edit.start_position.column;
    fg_core::move_breakpoints(
        &mut doc.breakpoints,
        EditedLines {
            start,
            old_end: edit.old_end_position.row,
            new_end: edit.new_end_position.row,
            at_line_start: old_text[line_start..edit.start_byte].trim().is_empty(),
        },
    );
}

#[cfg(test)]
#[path = "breakpoint_gutter_test.rs"]
mod breakpoint_gutter_test;
