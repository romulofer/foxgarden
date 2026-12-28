//! A row of the tree: its label and the fields to name a file in.

use std::path::Path;

use fg_core::EditorState;
use fg_i18n::{msg, t};

use super::actions::TreeActions;
use super::file_operations::{create_file_with_parents, has_unsafe_path_component};
use super::{SidePanelOutcome, SidePanelState};
use crate::style::icons;

/// One row of the project tree: an icon, then the name, laid out so a name
/// too long for the panel is truncated with an ellipsis instead of wrapping
/// onto a second line (which broke the row's alignment and pushed every
/// following row down — plainly visible with a name as ordinary as
/// `Application.java` in a default-width panel).
///
/// `full_path`, when given, becomes the row's tooltip: two modules in the
/// same project routinely hold files with identical names, and the tree
/// shows only the name.
///
/// `has_error` paints the row in the error color: a file with an error, or
/// a folder holding one (`error_paths`).
pub(super) fn row_label(
    ui: &mut egui::Ui,
    selected: bool,
    icon: char,
    name: &str,
    full_path: Option<&Path>,
    has_error: bool,
) -> egui::Response {
    let mut text = egui::RichText::new(format!("{icon} {name}"));
    if has_error {
        text = text.color(crate::style::theme::error_squiggle(ui.visuals().dark_mode));
    }
    let response = ui.add(egui::Button::selectable(selected, text).truncate());
    match full_path {
        Some(path) => response.on_hover_text(path.display().to_string()),
        None => response,
    }
}

/// Draws a single-line text field, focusing it (once, per `should_focus`)
/// and reading back whether the user just confirmed or cancelled it.
/// Shared by the "New File" row and the tree's inline rename field, which
/// otherwise each hand-rolled the identical three steps.
///
/// Both Enter and Escape make egui's focused-widget tracking drop the
/// field's focus on the same frame they're pressed (Escape unconditionally
/// clears it; Enter does for any single-line `TextEdit` since it's treated
/// as a submit) — so `lost_focus()` paired with the specific key pressed
/// distinguishes "confirmed" from "cancelled" from an unrelated, ordinary
/// focus change (e.g. clicking elsewhere), which should count as neither.
///
/// The field takes the width left in `ui`, never egui's default 280 px: a
/// row wider than the panel makes `egui::Panel::left` grow to fit it, and
/// that width is persisted (`TECHNICAL_DEBT.md` #33).
fn text_field_outcome(ui: &mut egui::Ui, text: &mut String, should_focus: bool) -> (bool, bool) {
    let response = ui.add(egui::TextEdit::singleline(text).desired_width(ui.available_width()));
    if should_focus {
        response.request_focus();
    }
    let confirmed = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    let escaped = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape));
    (confirmed, escaped)
}

/// The row a new file is named in, or a new folder.
///
/// Returns `true` if one was actually created this frame — distinct from
/// `outcome.open` (which this also sets), because the caller needs to know
/// specifically whether the on-disk tree changed and needs refreshing.
/// Opening an *existing* file (the tree-click path) also goes through
/// `outcome.open` but doesn't change the tree, so it must not trigger that
/// refresh.
pub(super) fn show_new_file_row(
    ui: &mut egui::Ui,
    state: &EditorState,
    panel: &mut SidePanelState,
    outcome: &mut SidePanelOutcome,
) -> bool {
    // Taken (not just read) before borrowing `new_file_draft` below, both to
    // sidestep any borrow-checker friction between the two fields and so it
    // naturally only fires once: the very first frame this draft is drawn.
    let should_focus = std::mem::take(&mut panel.focus_new_file);
    let Some((dir, name)) = panel.new_file_draft.as_mut() else {
        return false;
    };
    let dir = dir.clone();
    let project_root = state.project.as_ref().map(|p| p.root.clone());
    let is_folder = panel.drafts_folder;

    let mut close_draft = false;
    let mut created = false;
    let dir_label = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| dir.display().to_string());
    // The label on its own line, truncated, and the field filling the row
    // the buttons leave, so the panel keeps its width (`text_field_outcome`).
    ui.add(egui::Label::new(if is_folder { msg::new_folder_in(&dir_label) } else { msg::new_file_in(&dir_label) }).truncate());
    fitted_row(ui, |ui| {
        let cancel = ui.button(t().common.cancel).clicked();
        let create = ui.button(t().side_panel.create).clicked();
        let (confirmed, escaped) = text_field_outcome(ui, name, should_focus);

        if create || confirmed {
            let trimmed = name.trim();
            if has_unsafe_path_component(trimmed) {
                outcome.error = Some(msg::invalid_path_name(trimmed));
            } else if !trimmed.is_empty() {
                // `trimmed` may itself contain `/` (e.g. "controllers/
                // UserController.java") to create the file inside a new,
                // not-yet-existing subdirectory in one step — `dir.join`
                // already resolves that into the right nested path, it
                // just needs its parent directories to actually exist
                // before `fs::write` can create the file in them.
                // `has_unsafe_path_component` above already rejected `..`,
                // an absolute path, and a Windows drive prefix, so the
                // joined result can't land outside `dir`.
                let new_path = dir.join(trimmed);
                if new_path.exists() {
                    outcome.error = Some(msg::file_already_exists(&new_path.display().to_string()));
                } else if is_folder {
                    match std::fs::create_dir_all(&new_path) {
                        Ok(()) => {
                            outcome.created.push(new_path);
                            close_draft = true;
                            created = true;
                        }
                        Err(err) => outcome.error = Some(msg::failed_to_create_folder(&err.to_string())),
                    }
                } else {
                    let content = state
                        .languages
                        .language_for_path(&new_path)
                        .zip(project_root.as_ref())
                        .map(|(registered, root)| state.languages.new_file_template(registered.static_id, root, &new_path))
                        .unwrap_or_default();

                    match create_file_with_parents(&new_path, &content) {
                        Ok(()) => {
                            outcome.created.push(new_path.clone());
                            outcome.open = Some(new_path);
                            close_draft = true;
                            created = true;
                        }
                        Err(err) => outcome.error = Some(msg::failed_to_create_file(&err.to_string())),
                    }
                }
            }
        }
        if cancel || escaped {
            close_draft = true;
        }
    });

    if close_draft {
        panel.new_file_draft = None;
    }
    created
}

/// Draws the inline rename text field + confirm/cancel buttons shown in
/// place of a node's normal label while it's the one `rename_draft` points
/// at — shared by both file and directory nodes, which otherwise differ
/// (directories render a `CollapsingHeader` with children, files a plain
/// selectable label) but hand off to identical rename UI once renaming.
pub(super) fn show_rename_field(ui: &mut egui::Ui, name: &mut String, should_focus: bool, actions: &mut TreeActions) {
    fitted_row(ui, |ui| {
        let cancel = ui.small_button(icons::CLOSE.to_string()).clicked();
        let confirm = ui.small_button(icons::CHECK.to_string()).clicked();
        let (confirmed, escaped) = text_field_outcome(ui, name, should_focus);
        if confirmed || confirm {
            actions.confirm_rename = Some(name.clone());
        }
        if escaped || cancel {
            actions.cancel_rename = true;
        }
    });
}

/// One row as wide as `ui`, laid out right to left: the buttons, added
/// first, sit at the right edge, and the text field added last fills the
/// width they leave (`text_field_outcome`).
fn fitted_row<R>(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let size = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
    ui.allocate_ui_with_layout(size, egui::Layout::right_to_left(egui::Align::Center), add_contents)
        .inner
}
