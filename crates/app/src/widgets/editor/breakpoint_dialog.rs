//! The dialog that makes a breakpoint conditional, counted or a log point
//! (`PLAN.md` Track 23), opened from the breakpoint gutter's right-click menu.
//!
//! Drawn by `panels::tabs` before `editor::show`, and its state kept in the
//! context's temp data under the editor's own id, both for the reasons given
//! in `find`: a text field drawn inside `show` never gets the keyboard.

use fg_core::{Breakpoint, Document};
use fg_i18n::{msg, t};

use crate::widgets::modal::show_modal;

/// Which of a breakpoint's kinds the dialog's one field is for.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Kind {
    #[default]
    Condition,
    HitCount,
    LogMessage,
}

/// The dialog while it is open.
#[derive(Clone, Default)]
struct Editing {
    line: usize,
    kind: Kind,
    text: String,
}

impl Editing {
    /// The breakpoint as typed; one that always pauses when that is nothing.
    fn breakpoint(&self) -> Breakpoint {
        let text = self.text.trim();
        match self.kind {
            _ if text.is_empty() => Breakpoint::Always,
            Kind::Condition => Breakpoint::When(text.to_string()),
            Kind::HitCount => text.parse().ok().filter(|count| *count > 0).map_or(Breakpoint::Always, Breakpoint::OnHit),
            Kind::LogMessage => Breakpoint::Log(text.to_string()),
        }
    }
}

fn state_id(editor_id: egui::Id) -> egui::Id {
    editor_id.with("breakpoint_dialog")
}

/// Opens the dialog on `line` from the next frame on: on its `current`
/// breakpoint, or on one of `kind` when that has nothing to edit.
pub(super) fn open(ctx: &egui::Context, editor_id: egui::Id, line: usize, current: Option<&Breakpoint>, kind: Kind) {
    let (kind, text) = match current {
        None | Some(Breakpoint::Always) => (kind, String::new()),
        Some(Breakpoint::When(condition)) => (Kind::Condition, condition.clone()),
        Some(Breakpoint::OnHit(count)) => (Kind::HitCount, count.to_string()),
        Some(Breakpoint::Log(message)) => (Kind::LogMessage, message.clone()),
    };
    ctx.data_mut(|d| d.insert_temp(state_id(editor_id), Editing { line, kind, text }));
}

/// Draws the dialog if it is open for `doc` in `pane`. Confirming sets the
/// line's breakpoint.
pub fn show(ui: &egui::Ui, doc: &mut Document, pane: usize) {
    let id = state_id(super::widget::editor_id(&doc.path, pane));
    let Some(mut editing) = ui.ctx().data(|d| d.get_temp::<Editing>(id)) else {
        return;
    };
    // The others are expressions, which the debugger has to understand.
    let has_expressions = doc.language.is_some_and(syntax::is_read_by_debugger);
    let outcome = show_modal(ui, "breakpoint_dialog", Some(()), |ui, ()| {
        ui.heading(msg::breakpoint_on_line(editing.line + 1));
        ui.horizontal(|ui| {
            if has_expressions {
                ui.radio_value(&mut editing.kind, Kind::Condition, t().debug.condition);
            }
            ui.radio_value(&mut editing.kind, Kind::HitCount, t().debug.hit_count);
            if has_expressions {
                ui.radio_value(&mut editing.kind, Kind::LogMessage, t().debug.log_message);
            }
        });
        let hint = match editing.kind {
            Kind::Condition => t().debug.condition_hint,
            Kind::HitCount => t().debug.hit_count_hint,
            Kind::LogMessage => t().debug.log_message_hint,
        };
        let field = ui.add(
            egui::TextEdit::singleline(&mut editing.text)
                .font(egui::TextStyle::Monospace)
                .desired_width(420.0)
                .hint_text(hint),
        );
        if editing.kind == Kind::HitCount {
            editing.text.retain(|c| c.is_ascii_digit());
            // As many digits as always fit the adapter's 32-bit integer.
            editing.text.truncate(9);
        }
        let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if !field.has_focus() && !field.lost_focus() {
            field.request_focus();
        }
        ui.add_space(ui.spacing().item_spacing.y);
        ui.horizontal(|ui| {
            let confirmed = ui.button(t().common.ok).clicked() || entered;
            (confirmed, ui.button(t().common.cancel).clicked())
        })
        .inner
    });
    let Some(((confirmed, cancelled), escape_pressed)) = outcome else {
        return;
    };
    if confirmed {
        doc.breakpoints.insert(editing.line, editing.breakpoint());
    }
    ui.ctx().data_mut(|d| {
        if confirmed || cancelled || escape_pressed {
            d.remove_temp::<Editing>(id);
        } else {
            d.insert_temp(id, editing);
        }
    });
}
