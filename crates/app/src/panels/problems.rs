//! The bottom dock's Problems tab (Ctrl+Shift+M): every error and warning
//! known in the project, grouped by file, files with errors first. An open
//! file's come from its document (its own syntax errors, the analyzers, the
//! language server), the others from what the servers said about files no tab
//! has open (`ProjectProblems`). A click opens the file there.

use std::path::{Path, PathBuf};

use fg_core::{Diagnostic, Document, EditorState, Severity};
use fg_i18n::t;

use crate::lsp_state::{FileProblem, ProjectProblems, utf16_range_to_bytes};
use crate::panels::bottom_dock;
use crate::panels::search_panel::relative;
use crate::style::icons;

/// Where a clicked problem is in its file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProblemPosition {
    /// In the open document's text.
    Byte(usize),
    /// 0-based, the column in UTF-16 units: a file that was not open.
    Utf16 { line: u32, column: u32 },
}

impl ProblemPosition {
    /// The byte it is at in `doc`, its file. The end of the text when that
    /// has since become shorter.
    pub fn byte_in(self, doc: &Document) -> usize {
        match self {
            Self::Byte(byte) => byte,
            Self::Utf16 { line, column } => {
                let at = lsp_types::Position::new(line, column);
                utf16_range_to_bytes(&doc.buffer.to_string(), lsp_types::Range::new(at, at))
                    .map_or(doc.buffer.len_bytes(), |range| range.start)
            }
        }
    }
}

pub type ProblemClick = (PathBuf, ProblemPosition);

pub struct ProblemsPanelState {
    errors: bool,
    warnings: bool,
}

impl Default for ProblemsPanelState {
    fn default() -> Self {
        Self {
            errors: true,
            warnings: true,
        }
    }
}

impl ProblemsPanelState {
    fn shows(&self, severity: Severity) -> bool {
        match severity {
            Severity::Error => self.errors,
            Severity::Warning => self.warnings,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Counts {
    errors: usize,
    warnings: usize,
}

impl Counts {
    fn of(severities: impl Iterator<Item = Severity>) -> Self {
        severities.fold(Self::default(), |mut counts, severity| {
            match severity {
                Severity::Error => counts.errors += 1,
                Severity::Warning => counts.warnings += 1,
            }
            counts
        })
    }
}

/// A line of the list. Only borrows: the list is built on every frame the tab
/// shows, and only the rows on screen are turned into text.
enum Row<'a> {
    File(&'a Path, Counts),
    Open(&'a Document, &'a Diagnostic),
    Closed(&'a Path, &'a FileProblem),
}

/// The rows `panel` shows and how many problems there are in all, the hidden
/// ones too.
fn rows<'a>(panel: &ProblemsPanelState, open: &'a [Document], problems: &'a ProjectProblems) -> (Vec<Row<'a>>, Counts) {
    let mut total = Counts::default();
    let mut with_errors = Vec::new();
    let mut without = Vec::new();
    let mut add_file = |path: &'a Path, counts: Counts, items: &mut dyn Iterator<Item = Row<'a>>| {
        total.errors += counts.errors;
        total.warnings += counts.warnings;
        if !(panel.errors && counts.errors > 0 || panel.warnings && counts.warnings > 0) {
            return;
        }
        let rows = if counts.errors > 0 { &mut with_errors } else { &mut without };
        rows.push(Row::File(path, counts));
        rows.extend(items);
    };
    for doc in open {
        let mut found: Vec<&Diagnostic> = doc.all_diagnostics().collect();
        found.sort_by_key(|diagnostic| diagnostic.range.start);
        let counts = Counts::of(found.iter().map(|diagnostic| diagnostic.severity));
        let shown = found.into_iter().filter(|diagnostic| panel.shows(diagnostic.severity));
        add_file(&doc.path, counts, &mut shown.map(|diagnostic| Row::Open(doc, diagnostic)));
    }
    for (path, found) in problems.files() {
        if open.iter().any(|doc| doc.path == path) {
            continue;
        }
        let counts = Counts::of(found.clone().map(|problem| problem.severity));
        let shown = found.filter(|problem| panel.shows(problem.severity));
        add_file(path, counts, &mut shown.map(|problem| Row::Closed(path, problem)));
    }
    with_errors.append(&mut without);
    (with_errors, total)
}

pub fn show(
    ui: &mut egui::Ui,
    panel: &mut ProblemsPanelState,
    state: &EditorState,
    problems: &ProjectProblems,
) -> Option<ProblemClick> {
    let (rows, total) = rows(panel, &state.open_tabs, problems);
    let mut toggled = (panel.errors, panel.warnings);
    ui.horizontal(|ui| {
        ui.checkbox(&mut toggled.0, format!("{} {} ({})", icons::ERROR, t().dock.problems_errors, total.errors));
        ui.checkbox(&mut toggled.1, format!("{} {} ({})", icons::WARNING, t().dock.problems_warnings, total.warnings));
        if total == Counts::default() {
            ui.weak(t().dock.problems_none);
        }
    });
    ui.separator();

    let root = state.project.as_ref().map(|project| project.root.as_path());
    let row_height = bottom_dock::row_height(ui);
    let mut clicked = None;
    egui::ScrollArea::vertical().id_salt("problems")
        .auto_shrink([false, false])
        .show_rows(ui, row_height, rows.len(), |ui, range| {
            ui.spacing_mut().interact_size.y = row_height;
            for row in &rows[range] {
                let (severity, line, column, message, click) = match row {
                    Row::File(path, counts) => {
                        let name = match root {
                            // The project itself: a server's complaint about
                            // its build, not about one file.
                            Some(root) if root == *path => root.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                            Some(root) => relative(root, path),
                            None => path.display().to_string(),
                        };
                        let label = format!("{} {name}  ({})", icons::for_file(path), counts.errors + counts.warnings);
                        let text = egui::RichText::new(label).monospace().strong();
                        ui.horizontal(|ui| ui.add(egui::Label::new(text).truncate()));
                        continue;
                    }
                    Row::Open(doc, diagnostic) => {
                        let byte = diagnostic.range.start.min(doc.buffer.len_bytes());
                        let line = doc.buffer.byte_to_line(byte);
                        let column = doc.buffer.byte_to_char(byte) - doc.buffer.line_to_char(line);
                        let click = (doc.path.as_path(), ProblemPosition::Byte(byte));
                        (diagnostic.severity, line, column, &diagnostic.message, click)
                    }
                    Row::Closed(path, problem) => {
                        let position = ProblemPosition::Utf16 {
                            line: problem.line,
                            column: problem.column,
                        };
                        (problem.severity, problem.line as usize, problem.column as usize, &problem.message, (*path, position))
                    }
                };
                let (icon, color) = match severity {
                    Severity::Error => (icons::ERROR, ui.visuals().error_fg_color),
                    Severity::Warning => (icons::WARNING, ui.visuals().warn_fg_color),
                };
                let response = ui
                    .horizontal(|ui| {
                        ui.add_space(ui.spacing().indent);
                        ui.label(egui::RichText::new(icon).monospace().color(color));
                        ui.label(egui::RichText::new(format!("{}:{}", line + 1, column + 1)).monospace().weak());
                        // A row is one line high; the rest is in the tooltip.
                        let first_line = message.lines().next().unwrap_or_default();
                        ui.add(egui::Label::new(egui::RichText::new(first_line).monospace()).sense(egui::Sense::click()).truncate())
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                    })
                    .inner;
                if message.lines().nth(1).is_some() {
                    response.clone().on_hover_text(message);
                }
                if response.clicked() {
                    clicked = Some((click.0.to_path_buf(), click.1));
                }
            }
        });
    (panel.errors, panel.warnings) = toggled;
    // A problem of the project itself has no file to open.
    clicked.filter(|(path, _)| !path.is_dir())
}

#[cfg(test)]
#[path = "problems_test.rs"]
mod problems_test;
