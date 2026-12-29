//! Ctrl+G: a line of the file in use, by its number.

use fg_core::{Document, EditorState};
use fg_i18n::t;

use crate::widgets::modal::show_modal;

const WIDTH: f32 = 280.0;

#[derive(Default)]
pub struct GoToLineDialog {
    /// What is written in it, while it is open.
    query: Option<String>,
}

/// A line and a column as the status bar counts them, from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    line: usize,
    column: usize,
}

impl Place {
    /// Reads `12`, `12:5` or `:12`.
    fn read(written: &str) -> Option<Self> {
        let written = written.trim().trim_start_matches(':');
        let (line, column) = written.split_once([':', ',']).unwrap_or((written, ""));
        let line = line.trim().parse().ok().filter(|line| *line > 0)?;
        Some(Self { line, column: column.trim().parse().unwrap_or(1).max(1) })
    }

    /// The char offset of it in `doc`, or of what is nearest to it.
    pub fn offset_in(self, doc: &Document) -> usize {
        let line = (self.line - 1).min(doc.buffer.len_lines().saturating_sub(1));
        let text = doc.buffer.line(line);
        let length = text.len_chars() - usize::from(text.chars().last() == Some('\n'));
        doc.buffer.line_to_char(line) + (self.column - 1).min(length)
    }
}

/// How the dialog was left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Left {
    For(Place),
    Closed,
}

impl GoToLineDialog {
    /// Does nothing where there is no file to go through.
    pub fn open(&mut self, state: &EditorState) {
        self.query = state.active_tab.map(|_| String::new());
    }

    /// Tells how it was left, in the frame it was.
    pub fn show(&mut self, ui: &egui::Ui) -> Option<Left> {
        let query = self.query.as_mut();
        let is_open = query.is_some().then_some(());
        let (is_entered, dismissed) = show_modal(ui, "go_to_line", t().palettes.go_to_line, is_open, |ui, ()| {
            let field = egui::TextEdit::singleline(query.expect("the dialog is open"))
                .hint_text(t().palettes.go_to_line_hint)
                .desired_width(WIDTH);
            ui.add(field).request_focus();
            ui.input(|input| input.key_pressed(egui::Key::Enter))
        })?;
        let place = self.query.as_deref().and_then(Place::read).filter(|_| is_entered);
        let left = place.map(Left::For).or(dismissed.then_some(Left::Closed));
        if left.is_some() {
            self.query = None;
        }
        left
    }
}

#[cfg(test)]
#[path = "go_to_line_test.rs"]
mod go_to_line_test;
