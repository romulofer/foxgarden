//! What was asked of the tree in a frame, done after it was painted.

use std::path::{Path, PathBuf};

use fg_i18n::{msg, t};

use super::file_operations::{delete_path, has_unsafe_path_component, is_invalid_paste_target, move_to_trash, paste_into};
use super::{ClipboardOp, SidePanelOutcome, SidePanelState};
use crate::lsp_state::ServerRootChange;
use crate::widgets::modal::show_modal;

#[derive(Default)]
pub(super) struct TreeActions {
    pub(super) open: Option<PathBuf>,
    pub(super) start_new_file: Option<PathBuf>,
    pub(super) start_new_folder: Option<PathBuf>,
    /// A folder to open the system's terminal in, or its file manager.
    pub(super) open_terminal: Option<PathBuf>,
    pub(super) show_folder: Option<PathBuf>,
    pub(super) start_rename: Option<PathBuf>,
    pub(super) cancel_rename: bool,
    pub(super) confirm_rename: Option<String>,
    pub(super) delete_request: Option<PathBuf>,
    pub(super) copy_request: Option<PathBuf>,
    pub(super) cut_request: Option<PathBuf>,
    /// The directory a "Paste" click targets.
    pub(super) paste_request: Option<PathBuf>,
    /// A node's label was clicked (file or directory) — the path plus
    /// whatever modifiers were held, for `apply_selection_click` to resolve
    /// against this frame's own `visible_order` once the whole tree has been
    /// walked (a Shift+Click's range can extend either direction, so it
    /// can't be resolved mid-walk before every node's position is known).
    pub(super) select_click: Option<(PathBuf, egui::Modifiers)>,
    /// "Use as Language Server Root", one server's, or the reset.
    pub(super) server_root: Option<ServerRootChange>,
    /// Not an action but its input: the file row to scroll into view
    /// (`SidePanelState::scroll_target`), and whether it was drawn fully in
    /// view this frame.
    pub(super) scroll_to: Option<PathBuf>,
    pub(super) scrolled_into_view: bool,
}

/// Applies one tree-node click's selection effect — the "anchor + shift-
/// extends" model most tree/list widgets use (`PLAN.md` Track 1). `visible_order` is this frame's own flattened, currently-
/// visible node order, needed to resolve what falls "between" `panel.
/// last_selected` and `clicked` for a Shift+Click. `Modifiers::command`
/// (this codebase's existing cross-platform "primary modifier" — Ctrl on
/// Windows/Linux, Cmd on Mac, the same flag `app.rs`'s own shortcuts key
/// off) toggles `clicked` in/out of the set; Shift selects the contiguous
/// range from `last_selected` (left untouched here, so repeated Shift+
/// Clicks keep recomputing from the same anchor); anything else (a plain
/// click) collapses the selection down to just `clicked`.
pub(super) fn apply_selection_click(
    panel: &mut SidePanelState,
    clicked: &Path,
    modifiers: egui::Modifiers,
    visible_order: &[PathBuf],
) {
    if modifiers.shift
        && let Some(anchor) = panel.last_selected.clone()
        && let Some(start) = visible_order.iter().position(|p| p == &anchor)
        && let Some(end) = visible_order.iter().position(|p| p == clicked)
    {
        let (lo, hi) = (start.min(end), start.max(end));
        panel.selected = visible_order[lo..=hi].iter().cloned().collect();
    } else if modifiers.command {
        if !panel.selected.remove(clicked) {
            panel.selected.insert(clicked.to_path_buf());
        }
        panel.last_selected = Some(clicked.to_path_buf());
    } else {
        panel.selected.clear();
        panel.selected.insert(clicked.to_path_buf());
        panel.last_selected = Some(clicked.to_path_buf());
    }
}

/// The real target set for a Delete/Copy/Cut invoked from `path`'s own
/// context menu (`PLAN.md` Track 1 Phase 2): the *whole* current
/// multi-selection whenever one is active (more than one node selected),
/// regardless of which specific node's menu was actually opened — "Delete...
/// over a set" taken plainly, not a narrower
/// "only if `path` itself is one of the selected nodes" rule. Falls back to
/// just `path` alone the rest of the time (nothing selected, or only `path`
/// itself), so every single-node context-menu action keeps working exactly
/// as it did before multi-select existed.
pub(super) fn action_targets(panel: &SidePanelState, path: &Path) -> Vec<PathBuf> {
    if panel.selected.len() > 1 {
        panel.selected.iter().cloned().collect()
    } else {
        vec![path.to_path_buf()]
    }
}

/// Returns `true` if a paste actually changed the filesystem tree — needed
/// alongside `outcome.renamed`/`outcome.deleted` (which a `Cut` paste also
/// sets, and which `show`'s refresh condition already watches) because a
/// `Copy` paste sets neither of those: the pasted-from file is untouched,
/// only a new one appeared, the same "something new exists that a tab
/// click didn't put there" case `show_new_file_row`'s `created` return
/// covers for New File.
pub(super) fn apply_tree_actions(panel: &mut SidePanelState, actions: TreeActions, outcome: &mut SidePanelOutcome) -> bool {
    if actions.server_root.is_some() {
        outcome.server_root = actions.server_root;
    }
    if let Some(path) = actions.open {
        outcome.open = Some(path);
    }

    if let Some(dir) = actions.start_new_file {
        panel.begin_new_file(dir);
    }
    if let Some(dir) = actions.start_new_folder {
        panel.begin_new_folder(dir);
    }
    if let Some(dir) = actions.open_terminal
        && let Err(err) = crate::terminal::open(&dir)
    {
        outcome.error = Some(msg::failed_to_open_terminal(&err.to_string()));
    }
    if let Some(dir) = actions.show_folder
        && let Err(err) = crate::open_folder::open(&dir)
    {
        outcome.error = Some(msg::failed_to_show_folder(&err.to_string()));
    }

    if let Some(path) = actions.start_rename {
        let default_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        panel.rename_draft = Some((path, default_name));
        panel.focus_rename = true;
    }
    if actions.cancel_rename {
        panel.rename_draft = None;
    }
    if let Some(new_name) = actions.confirm_rename
        && let Some((old_path, _)) = panel.rename_draft.take()
    {
        let new_name = new_name.trim();
        let new_path = old_path.parent().map(|p| p.join(new_name));
        match new_path {
            _ if new_name.is_empty() => outcome.error = Some(t().errors.rename_empty_name.to_string()),
            // A rename box is a single filename, not a path — unlike New
            // File's own nested-subdirectory allowance, *any* separator
            // here (not just `..`/absolute) means "move", which rename
            // doesn't support and shouldn't silently attempt.
            _ if Path::new(new_name).components().count() != 1 || has_unsafe_path_component(new_name) => {
                outcome.error = Some(msg::invalid_path_name(new_name));
            }
            Some(new_path) if new_path.exists() => {
                outcome.error = Some(msg::rename_target_exists(&new_path.display().to_string()));
            }
            Some(new_path) => match std::fs::rename(&old_path, &new_path) {
                Ok(()) => outcome.renamed.push((old_path, new_path)),
                Err(err) => outcome.error = Some(msg::failed_to_rename(&err.to_string())),
            },
            None => outcome.error = Some(t().errors.rename_no_parent.to_string()),
        }
    }

    if let Some(path) = actions.delete_request {
        panel.pending_delete = Some(action_targets(panel, &path));
    }

    if let Some(path) = actions.copy_request {
        panel.clipboard = Some((action_targets(panel, &path), ClipboardOp::Copy));
    }
    if let Some(path) = actions.cut_request {
        panel.clipboard = Some((action_targets(panel, &path), ClipboardOp::Cut));
    }

    let mut tree_changed = false;
    if let Some(target_dir) = actions.paste_request
        && let Some((sources, op)) = panel.clipboard.clone()
    {
        // One bad source (a paste-into-itself, a name collision) doesn't
        // abort the rest of the batch — same "don't fail the whole
        // operation over one bad entry" reasoning `TECHNICAL_DEBT.md` #11
        // already established — but every failure is collected so the user
        // still hears about it, not just whichever succeeded silently.
        let mut failures = Vec::new();
        for source in &sources {
            if is_invalid_paste_target(source, &target_dir) {
                failures.push(format!(
                    "{}: can't paste into itself or one of its own subdirectories",
                    source.display()
                ));
                continue;
            }
            match paste_into(source, &target_dir, op) {
                Ok(dest) => {
                    tree_changed = true;
                    if op == ClipboardOp::Cut {
                        outcome.renamed.push((source.clone(), dest));
                    } else {
                        outcome.created.push(dest);
                    }
                }
                Err(err) => failures.push(format!("{}: {err}", source.display())),
            }
        }
        if op == ClipboardOp::Cut {
            // One-shot: every cut-and-pasted file is gone from where it
            // was, so pasting the same clipboard entries again would just
            // fail with "source not found" for each — clearing it here is
            // what makes a second Paste with nothing newly copied/cut a
            // silent no-op instead of that confusing error. A source that
            // itself failed to paste (still in `failures`) is dropped from
            // the clipboard too, same as a successful one — retrying a
            // paste that failed once (e.g. onto itself) isn't a "one-shot"
            // exception worth special-casing here.
            panel.clipboard = None;
        }
        if !failures.is_empty() {
            outcome.error = Some(msg::failed_to_paste(&failures.join("\n")));
        }
    }

    tree_changed
}

pub(super) fn show_delete_confirm(ui: &mut egui::Ui, panel: &mut SidePanelState, outcome: &mut SidePanelOutcome) {
    let Some(paths) = panel.pending_delete.clone() else {
        return;
    };
    // Confirms once for the whole batch (`PLAN.md` Track 1 Phase 2:
    // "Delete confirms once for the whole set"), not once per file — a
    // single-item delete (the common, pre-multi-select case) is just the
    // `paths.len() == 1` case of the same message.
    let message = match paths.as_slice() {
        [path] => {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if path.is_dir() {
                msg::confirm_delete_directory(&name)
            } else {
                msg::confirm_delete_file(&name)
            }
        }
        _ => msg::confirm_delete_many(paths.len()),
    };

    let modal_outcome = show_modal(ui, "delete_confirm", &message, Some(paths), |ui, paths| {
        ui.horizontal(|ui| {
            if ui.button(t().common.delete).clicked() {
                for path in paths {
                    match move_to_trash(path) {
                        Ok(()) => outcome.deleted.push(path.clone()),
                        Err(err) => panel.not_trashed.push((path.clone(), err.to_string())),
                    }
                }
                panel.pending_delete = None;
            }
            if ui.button(t().common.cancel).clicked() {
                panel.pending_delete = None;
            }
        });
    });
    // Escape cancels, same as the "Cancel" button — nothing gets deleted.
    if let Some((_, true)) = modal_outcome {
        panel.pending_delete = None;
    }
}

/// Asks whether to delete for good what the trash did not take.
pub(super) fn show_delete_for_good(ui: &mut egui::Ui, panel: &mut SidePanelState, outcome: &mut SidePanelOutcome) {
    if panel.not_trashed.is_empty() {
        return;
    }
    let lines = |failures: &[(PathBuf, String)]| {
        let lines: Vec<String> = failures.iter().map(|(path, err)| format!("{}: {err}", path.display())).collect();
        lines.join("\n")
    };
    let answer = show_modal(ui, "delete_for_good", t().dialogs.delete_for_good, Some(()), |ui, ()| {
        ui.label(msg::confirm_delete_for_good(&lines(&panel.not_trashed)));
        ui.horizontal(|ui| (ui.button(t().common.delete).clicked(), ui.button(t().common.cancel).clicked())).inner
    });
    let Some(((is_confirmed, is_cancelled), dismissed)) = answer else { return };
    if !(is_confirmed || is_cancelled || dismissed) {
        return;
    }
    let not_trashed = std::mem::take(&mut panel.not_trashed);
    if !is_confirmed {
        return;
    }
    let mut failures = Vec::new();
    for (path, _) in not_trashed {
        match delete_path(&path) {
            Ok(()) => outcome.deleted.push(path),
            Err(err) => failures.push((path, err.to_string())),
        }
    }
    if !failures.is_empty() {
        outcome.error = Some(msg::failed_to_delete(&lines(&failures)));
    }
}
