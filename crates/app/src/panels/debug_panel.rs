//! Variables/call-stack panel (`PLAN.md` Track 23 Phase 3). Shown exactly
//! while `DebugState::is_running()` is true, the same "tied 1:1 to a live
//! session, not a `View`-menu-toggled dock" choice `debug_toolbar` already
//! made — there's nothing useful to show a panel like this once no session
//! exists, so a persisted visibility flag would only ever show it empty.

use eframe::egui;
use eframe::egui::collapsing_header::{CollapsingState, paint_default_icon};
use fg_i18n::t;

use super::expression_field::ExpressionField;
use crate::debug_state::{DebugState, Evaluated, SlowWatch, SourceLocation, VariableEntry};

/// How much of a value its row shows: a string or a `toString()` can be of any
/// length. Its tooltip has more of it.
const SHOWN_CHARS: usize = 200;
const TOOLTIP_CHARS: usize = 4_000;

/// What is being typed in the panel.
#[derive(Default)]
pub struct ExpressionInputs {
    field: ExpressionField,
    edit: Option<WatchEdit>,
}

/// A watch being edited: a field in the place of its row.
struct WatchEdit {
    watch: String,
    field: ExpressionField,
}

/// Draws the call stack and the selected frame's variables for whatever
/// `state` is currently paused at (both sections read "not paused" while
/// running but not stopped, and are empty while genuinely idle/starting). A
/// click on a frame selects it and returns where it is, for the editor to go
/// there — same deferred-conversion contract `build_panel::show`'s own click
/// return already established, since a 0-indexed `line` here still needs the
/// caller's own open-tab byte-offset conversion. `watches` are the expressions
/// evaluated at every pause (`DebugState::sync_watches`).
pub fn show(
    ui: &mut egui::Ui,
    state: &mut DebugState,
    inputs: &mut ExpressionInputs,
    watches: &mut Vec<String>,
) -> Option<SourceLocation> {
    // Its rows are cut to the width there is, so without this the side panel
    // would shrink around them.
    ui.take_available_width();
    if !state.is_paused() {
        ui.label(t().debug.not_paused);
        return None;
    }

    if let Some(exception) = state.exception() {
        ui.strong(t().debug.exception);
        let text = cut(if exception.is_empty() { t().debug.loading } else { exception }, SHOWN_CHARS);
        ui.colored_label(ui.visuals().error_fg_color, text.as_ref()).on_hover_text(cut(exception, TOOLTIP_CHARS).as_ref());
        ui.separator();
    }

    ui.horizontal(|ui| {
        ui.strong(t().debug.call_stack);
        if let Some(program) = state.child_program() {
            ui.weak(program);
        }
        if state.others_paused() > 0 {
            ui.weak(fg_i18n::msg::debug_others_paused(state.others_paused()));
        }
    });
    let mut clicked = None;
    egui::ScrollArea::vertical()
        .id_salt("debug_call_stack")
        .max_height(200.0)
        .show(ui, |ui| {
            for (index, frame) in state.call_stack().iter().enumerate() {
                let label = match &frame.location {
                    Some(location) => format!("{}  ({}:{})", frame.name, frame.source_name, location.line + 1),
                    None => frame.name.clone(),
                };
                let row = egui::Button::selectable(index == state.selected_frame(), label).truncate();
                if ui.push_id(frame.id, |ui| ui.add(row)).inner.clicked() {
                    clicked = Some((index, frame.location.clone()));
                }
            }
        });

    // The variables to `DebugState::load_children` of.
    let mut wanted = Vec::new();
    // An expression is evaluated in a frame.
    if !state.call_stack().is_empty() {
        ui.separator();
        ui.strong(t().debug.expressions);
        let id = egui::Id::new("debug_expression");
        if inputs.field.show(ui, id, t().debug.evaluate_hint, state) {
            // The next one is likely typed over this one.
            ui.memory_mut(|memory| memory.request_focus(id));
            if !inputs.field.expression().is_empty() {
                state.evaluate(inputs.field.expression().to_string());
            }
        }
    }
    egui::ScrollArea::vertical().id_salt("debug_variables").show(ui, |ui| {
        if !state.call_stack().is_empty() {
            show_expressions(ui, state, &mut inputs.edit, watches, &mut wanted);
        }
        ui.separator();
        ui.strong(t().debug.variables);
        let groups = state.variables();
        if groups.is_empty() {
            ui.weak(if state.variables_loading() { t().debug.loading } else { t().debug.none });
        }
        for group in groups {
            egui::CollapsingHeader::new(&group.name)
                .default_open(true)
                .show(ui, |ui| {
                    // By name, so what is expanded stays so from one pause to
                    // the next.
                    let id = egui::Id::new("debug_variable").with(&group.name);
                    show_variables(ui, state, &group.variables, id, &mut wanted);
                });
        }
    });
    for variable in wanted {
        state.load_children(variable);
    }

    let (index, location) = clicked?;
    state.select_frame(index);
    location
}

/// The expression last evaluated, with a button that adds it to `watches`, and
/// those, each with one that takes it away and one that edits it, and one that
/// evaluates it if it is too slow for that to happen by itself.
fn show_expressions(
    ui: &mut egui::Ui,
    state: &mut DebugState,
    edit: &mut Option<WatchEdit>,
    watches: &mut Vec<String>,
    wanted: &mut Vec<VariableEntry>,
) {
    if let Some((expression, value)) = state.asked() {
        let watched = watches.iter().any(|watch| watch == expression);
        let buttons: &[_] = if watched { &[] } else { &[("+", t().debug.add_watch)] };
        if show_expression(ui, state, expression, value.ok_or(t().debug.loading), buttons, "asked", wanted).is_some() {
            watches.push(expression.to_string());
        }
    }

    let mut edited = None;
    let mut clicked = None;
    for (index, watch) in watches.iter().enumerate() {
        if let Some(edit) = edit.as_mut().filter(|edit| edit.watch == *watch) {
            if let Some(expression) = show_watch_edit(ui, state, edit) {
                edited = Some((index, expression));
            }
            continue;
        }
        let buttons = [("×", t().debug.remove_watch), ("✏", t().debug.edit_watch), ("▶", t().debug.evaluate_watch)];
        let (value, buttons) = match (state.watched(watch), state.slow_watch(watch)) {
            (Some(value), _) => (Ok(value), &buttons[..2]),
            (None, None) => (Err(t().debug.loading), &buttons[..2]),
            (None, Some(SlowWatch::Running)) => (Err(t().debug.slow_watch_running), &buttons[..2]),
            (None, Some(SlowWatch::Skipped)) => (Err(t().debug.slow_watch_skipped), &buttons[..]),
        };
        if let Some(button) = show_expression(ui, state, watch, value, buttons, "watch", wanted) {
            clicked = Some((watch.clone(), button));
        }
    }
    // Only now: the click that starts one edit is also what ends another.
    if let Some((index, expression)) = edited {
        *edit = None;
        if watches.iter().enumerate().any(|(other, watch)| other != index && *watch == expression) {
            watches.remove(index);
        } else {
            watches[index] = expression;
        }
    }
    match clicked {
        Some((watch, 0)) => watches.retain(|other| *other != watch),
        Some((watch, 2)) => state.evaluate_watch(&watch),
        Some((watch, _)) => {
            let field = ExpressionField::opening(watch.clone());
            *edit = Some(WatchEdit { watch, field });
        }
        None => {}
    }
}

fn watch_field_id() -> egui::Id {
    egui::Id::new("debug_watch_edit")
}

/// The field of a watch being edited, and what the watch is to be once that is
/// over: Enter or a click elsewhere keeps what was typed, Escape does not.
fn show_watch_edit(ui: &mut egui::Ui, state: &mut DebugState, edit: &mut WatchEdit) -> Option<String> {
    let id = watch_field_id();
    let entered = edit.field.show(ui, id, &edit.watch, state);
    // It has none either when the program went on and paused again meanwhile.
    if !entered && ui.memory(|memory| memory.has_focus(id)) {
        return None;
    }
    let canceled = !entered && ui.input(|input| input.key_pressed(egui::Key::Escape));
    let expression = Some(edit.field.expression()).filter(|expression| !canceled && !expression.is_empty());
    Some(expression.unwrap_or(&edit.watch).to_string())
}

/// One expression after `buttons` (what each reads and its tooltip), and which
/// of those was clicked. Without a value, `value` is what to say instead. `kind`
/// tells the asked one from a watch of the same text.
fn show_expression(
    ui: &mut egui::Ui,
    state: &DebugState,
    expression: &str,
    value: Result<&Evaluated, &str>,
    buttons: &[(&str, &str)],
    kind: &str,
    wanted: &mut Vec<VariableEntry>,
) -> Option<usize> {
    let id = egui::Id::new("debug_expression").with((kind, expression));
    ui.push_id(id, |ui| {
        ui.horizontal_top(|ui| {
            let mut clicked = None;
            for (index, (text, tooltip)) in buttons.iter().enumerate() {
                if ui.small_button(*text).on_hover_text(*tooltip).clicked() {
                    clicked = Some(index);
                }
            }
            ui.vertical(|ui| match value {
                Ok(Ok(value)) => show_variables(ui, state, std::slice::from_ref(value), id, wanted),
                Ok(Err(error)) => {
                    ui.monospace(expression);
                    ui.weak(error);
                }
                Err(instead) => {
                    ui.monospace(expression);
                    ui.weak(instead);
                }
            });
            clicked
        })
        .inner
    })
    .inner
}

/// `name: value (type)` of each of `variables`, those that hold something to be
/// expanded. What has to be loaded for that is added to `wanted`.
pub fn show_variables(
    ui: &mut egui::Ui,
    state: &DebugState,
    variables: &[VariableEntry],
    id: egui::Id,
    wanted: &mut Vec<VariableEntry>,
) {
    if variables.is_empty() {
        ui.weak(t().debug.none);
    }
    for variable in variables {
        if variable.reference == 0 {
            show_variable(ui, variable);
            continue;
        }
        let id = id.with(&variable.name);
        let mut expanded = CollapsingState::load_with_default_open(ui.ctx(), id, false);
        let mut variable = variable;
        if variable.lazy {
            let value = state.children(variable);
            let Some(resolved) = value.and_then(|value| value.entries.first()) else {
                // Drawn closed even when it was open at the last pause: what
                // opens it runs the program's code, so that takes a click.
                let mut closed = CollapsingState::load_with_default_open(ui.ctx(), id.with("lazy"), false);
                let label = ui.horizontal(|ui| {
                    closed.show_toggle_button(ui, paint_default_icon);
                    show_variable(ui, variable)
                });
                if closed.is_open() || label.inner.clicked() {
                    expanded.set_open(true);
                    expanded.store(ui.ctx());
                    wanted.push(variable.clone());
                }
                if let Some(error) = value.and_then(|value| value.error.as_ref()) {
                    ui.weak(error);
                }
                continue;
            };
            variable = resolved;
        }
        let header = ui.horizontal(|ui| {
            expanded.show_toggle_button(ui, paint_default_icon);
            if show_variable(ui, variable).clicked() {
                expanded.toggle(ui);
            }
        });
        let children = state.children(variable);
        if expanded.is_open() && children.is_none() {
            wanted.push(variable.clone());
        }
        expanded.show_body_indented(&header.response, ui, |ui| {
            let Some(children) = children else {
                ui.weak(t().debug.loading);
                return;
            };
            if !children.entries.is_empty() || !(children.is_loading() || children.error.is_some()) {
                show_variables(ui, state, &children.entries, id, wanted);
            }
            if let Some(error) = &children.error {
                ui.weak(error);
            }
            if children.is_loading() {
                ui.weak(t().debug.loading);
            } else if children.entries.len() < variable.indexed && ui.button(t().debug.show_more).clicked() {
                wanted.push(variable.clone());
            }
        });
    }
}

/// `name: value (type)` on one line, cut to the panel's width.
fn show_variable(ui: &mut egui::Ui, variable: &VariableEntry) -> egui::Response {
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let strong = egui::TextFormat::simple(font.clone(), ui.visuals().text_color());
    let weak = egui::TextFormat::simple(font, ui.visuals().weak_text_color());
    let mut text = egui::text::LayoutJob::default();
    text.append(&variable.name, 0.0, strong.clone());
    text.append(": ", 0.0, weak.clone());
    text.append(&cut(&variable.value, SHOWN_CHARS), 0.0, strong);
    if !variable.kind.is_empty() {
        text.append(&format!(" ({})", variable.kind), 0.0, weak);
    }
    let response = ui.add(egui::Label::new(text).truncate().show_tooltip_when_elided(false).sense(egui::Sense::click()));
    response.on_hover_text(cut(&variable.value, TOOLTIP_CHARS))
}

/// The first `chars` characters of `text`, with `…` in place of the rest.
pub(super) fn cut(text: &str, chars: usize) -> std::borrow::Cow<'_, str> {
    match text.char_indices().nth(chars) {
        Some((end, _)) => format!("{}…", &text[..end]).into(),
        None => text.into(),
    }
}

#[cfg(test)]
#[path = "debug_panel_test.rs"]
mod debug_panel_test;
