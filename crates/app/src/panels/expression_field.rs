//! The debug panel's field for an expression, new or a watch being edited, with
//! what may come next offered as it is typed. What that is comes from the debug adapter (`DebugState::complete`),
//! which knows the paused frame; the names of the frame's own variables are
//! added, as java-debug misses those of a method written in one line (it looks
//! from the line after the paused one).

use eframe::egui;
use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::{Key, Modifiers};

use super::debug_panel::cut;
use crate::debug_state::{CompletionTarget, DebugState};
use crate::widgets::editor::show_completion_list;

/// How many are offered at once: a capital letter alone starts the names of
/// over a thousand classes.
const OFFERED: usize = 100;
/// How much of a method's parameters or a class's package a row shows.
const DETAIL_CHARS: usize = 80;

#[derive(Default)]
pub struct ExpressionField {
    text: String,
    /// Whether it is to take the focus when next shown.
    opens: bool,
    /// The text up to the caret as it was when completions were asked for,
    /// while they are offered or on their way.
    asked: Option<String>,
    /// Whether the answer to `asked` is there.
    answered: bool,
    offered: Vec<CompletionTarget>,
    selected: usize,
}

impl ExpressionField {
    /// A field holding `text`, which takes the focus with the caret at its end
    /// once it is shown.
    pub fn opening(text: String) -> Self {
        Self { text, opens: true, ..Self::default() }
    }

    /// The expression, without the spaces around it.
    pub fn expression(&self) -> &str {
        self.text.trim()
    }

    /// Whether Enter was pressed for the expression, and not to take the
    /// completion selected. The field has no focus after that.
    pub fn show(&mut self, ui: &mut egui::Ui, id: egui::Id, hint: &str, state: &mut DebugState) -> bool {
        if std::mem::take(&mut self.opens) {
            // Fresh, so that undo does not go back into what the field last held.
            let mut state = egui::text_edit::TextEditState::default();
            state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(self.text.chars().count()))));
            state.store(ui.ctx(), id);
            ui.memory_mut(|memory| memory.request_focus(id));
        }
        // A click on the popup takes the focus from the field.
        let had_focus = ui.memory(|memory| memory.has_focus(id));
        let asks = had_focus && ui.input_mut(|input| input.consume_key(Modifiers::CTRL, Key::Space));
        if had_focus {
            self.handle_keys(ui, id);
        }

        let output = egui::TextEdit::singleline(&mut self.text)
            .id(id)
            .font(egui::TextStyle::Monospace)
            .hint_text(hint)
            .desired_width(f32::INFINITY)
            .show(ui);
        let response = output.response.response;
        if response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)) {
            self.close();
            return true;
        }
        // (Its state still has the caret in the frame the focus leaves.)
        let Some(cursor) = output.state.cursor.char_range().filter(|_| had_focus) else {
            self.close();
            return false;
        };

        let caret = cursor.primary.index.0;
        self.update(caret, response.changed(), asks, state);
        if self.offered.is_empty() {
            return false;
        }
        // Tab and Escape would otherwise take the focus away before the popup
        // gets to see them.
        let keys = egui::EventFilter { tab: true, escape: true, horizontal_arrows: true, vertical_arrows: true };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(id, keys));
        let word = split_word(split_at_char(&self.text, caret).0).0.chars().count();
        let word = output.galley.pos_from_cursor(CCursor::new(word)).translate(output.galley_pos.to_vec2());
        let rows = self.offered.iter().enumerate().map(|(row, target)| row_text(target, row == self.selected, ui));
        let clicked = show_completion_list(ui, id.with("completions"), word, ui.ctx().content_rect(), rows, self.selected);
        if let Some(row) = clicked {
            self.accept(row, caret, ui.ctx(), id);
            response.request_focus();
        }
        false
    }

    fn close(&mut self) {
        self.asked = None;
        self.answered = false;
        self.offered.clear();
        self.selected = 0;
    }

    /// The keys that are the popup's while it is open.
    fn handle_keys(&mut self, ui: &egui::Ui, id: egui::Id) {
        if self.offered.is_empty() {
            return;
        }
        let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        if pressed(Key::ArrowDown) {
            self.selected = (self.selected + 1).min(self.offered.len() - 1);
        }
        if pressed(Key::ArrowUp) {
            self.selected = self.selected.saturating_sub(1);
        }
        if pressed(Key::Escape) {
            self.close();
            return;
        }
        let caret = egui::text_edit::TextEditState::load(ui.ctx(), id).and_then(|state| state.cursor.char_range());
        let Some(caret) = caret.map(|range| range.primary.index.0) else { return };
        let (typed, rest) = split_at_char(&self.text, caret);
        // With all of it typed already, Enter is for the expression.
        let adds = accepted(typed, rest, &self.offered[self.selected]).0 != self.text;
        if pressed(Key::Tab) || (adds && pressed(Key::Enter)) {
            self.accept(self.selected, caret, ui.ctx(), id);
        }
    }

    fn accept(&mut self, row: usize, caret: usize, ctx: &egui::Context, id: egui::Id) {
        let (typed, rest) = split_at_char(&self.text, caret);
        let (text, caret) = accepted(typed, rest, &self.offered[row]);
        self.text = text;
        let mut state = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
        state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(caret))));
        state.store(ctx, id);
        self.close();
    }

    /// Asks for completions, takes them in and closes the popup, as what was
    /// typed (`changed`) or Ctrl+Space (`asks`) calls for.
    fn update(&mut self, caret: usize, changed: bool, asks: bool, state: &mut DebugState) {
        let (typed, rest) = split_at_char(&self.text, caret);
        let goes_on = |asked: &str| typed.strip_prefix(asked).is_some_and(|more| more.chars().all(is_word_char));
        let (before, word) = split_word(typed);
        let starts_word = word.starts_with(|c: char| !c.is_numeric()) || (word.is_empty() && before.ends_with('.'));
        let on_offer = self.asked.as_deref().is_some_and(goes_on);
        if asks || (changed && starts_word && !on_offer) {
            state.complete(typed, rest);
            let typed = typed.to_string();
            self.close();
            self.asked = Some(typed);
        } else if !on_offer || (changed && !starts_word) {
            self.close();
            return;
        }

        let answer = state.completions().filter(|answer| self.asked.as_ref() == Some(&answer.typed));
        let Some(answer) = answer.filter(|_| changed || !self.answered) else { return };
        let (typed, _) = split_at_char(&self.text, caret);
        let mut targets = answer.targets.clone();
        // With no targets at all the caret is where nothing fits, e.g. in a
        // string.
        if !targets.is_empty() && !split_word(typed).0.ends_with('.') {
            for variable in state.variables().iter().flat_map(|group| &group.variables) {
                if variable.name.chars().all(is_word_char) && targets.iter().all(|target| target.text != variable.name) {
                    targets.push(CompletionTarget {
                        label: format!("{} : {}", variable.name, variable.kind),
                        text: variable.name.clone(),
                        kind: "variable".to_string(),
                        sort_text: String::new(),
                    });
                }
            }
        }
        self.offered = offered(targets, typed);
        self.selected = 0;
        self.answered = true;
    }
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// The word `typed` ends in (it may be empty), and what comes before it.
fn split_word(typed: &str) -> (&str, &str) {
    typed.split_at(typed.trim_end_matches(is_word_char).len())
}

fn split_at_char(text: &str, chars: usize) -> (&str, &str) {
    text.split_at(text.char_indices().nth(chars).map_or(text.len(), |(byte, _)| byte))
}

/// A label's name (`size`, `java.util`), and what the adapter says of it
/// (`(int index) : String`, ` - java.util`).
fn split_label(label: &str) -> (&str, &str) {
    label.split_at(label.find(|c| !is_word_char(c) && c != '.').unwrap_or(label.len()))
}

/// What goes in after `before` for `target`, in place of the word being typed:
/// its text without the part that is there already (`java.util.` of
/// `java.util.List`).
fn inserted<'a>(before: &str, target: &'a CompletionTarget) -> &'a str {
    let dots = target.text.rmatch_indices('.').map(|(dot, _)| dot + 1);
    let there = dots.into_iter().find(|&end| {
        // The whole of a name, not the end of a longer one.
        before.strip_suffix(&target.text[..end]).is_some_and(|rest| !rest.ends_with(|c| is_word_char(c) || c == '.'))
    });
    &target.text[there.unwrap_or(0)..]
}

/// Those of `targets` that go on with what is `typed`, the likeliest first.
fn offered(targets: Vec<CompletionTarget>, typed: &str) -> Vec<CompletionTarget> {
    let (before, word) = split_word(typed);
    let lowercase = word.to_lowercase();
    let name = |target: &CompletionTarget| split_label(&target.label).0.rsplit('.').next().unwrap_or_default().to_string();
    let mut offered: Vec<(bool, bool, CompletionTarget)> = targets
        .into_iter()
        .filter_map(|target| {
            let name = name(&target);
            let text = inserted(before, &target);
            let goes_on = [name.as_str(), text].iter().any(|text| text.to_lowercase().starts_with(&lowercase));
            let ranks = (name != word, !name.starts_with(word) && !text.starts_with(word));
            (goes_on && !text.is_empty()).then_some((ranks.0, ranks.1, target))
        })
        .collect();
    offered.sort_by(|(other_a, case_a, a), (other_b, case_b, b)| {
        let key = |target: &CompletionTarget| target.text.len();
        (other_a, case_a, &a.sort_text, key(a), &a.label).cmp(&(other_b, case_b, &b.sort_text, key(b), &b.label))
    });
    offered.into_iter().map(|(_, _, target)| target).take(OFFERED).collect()
}

/// The expression with `target` in place of the word `typed` ends in, and where
/// the caret goes, in characters: between the parentheses of a method that
/// takes something.
fn accepted(typed: &str, rest: &str, target: &CompletionTarget) -> (String, usize) {
    let (before, _) = split_word(typed);
    let text = inserted(before, target);
    let name = text.strip_suffix("()");
    let (text, inside) = match name {
        Some(name) if rest.starts_with('(') => (name, 0),
        Some(_) if !split_label(&target.label).1.starts_with("()") => (text, 1),
        _ => (text, 0),
    };
    let caret = before.chars().count() + text.chars().count() - inside;
    (format!("{before}{text}{rest}"), caret)
}

fn row_text(target: &CompletionTarget, selected: bool, ui: &egui::Ui) -> egui::text::LayoutJob {
    let (name, detail) = split_label(&target.label);
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    // Weak text is unreadable on the selection's color.
    let weak = if selected { ui.visuals().text_color() } else { ui.visuals().weak_text_color() };
    let mut row = egui::text::LayoutJob::default();
    row.append(name, 0.0, egui::TextFormat::simple(font.clone(), ui.visuals().text_color()));
    row.append(&cut(detail, DETAIL_CHARS), 0.0, egui::TextFormat::simple(font, weak));
    row
}

#[cfg(test)]
#[path = "expression_field_test.rs"]
mod expression_field_test;
