//! Paints the project's tree.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use fg_core::{FileKind, FileNode};
use fg_i18n::{msg, t};

use super::ClipboardOp;
use super::actions::TreeActions;
use super::error_marks::ErrorMarks;
use super::rows::{row_label, show_rename_field};
use crate::lsp_state::{ServerRoot, ServerRootChange, ServerRoots};
use crate::style::icons;

/// The `CollapsingState` id for a directory row. A pure function of the
/// path, so anything holding a path can address that row's expansion state.
pub(super) fn tree_node_id(path: &Path) -> egui::Id {
    egui::Id::new(("project_tree_node", path))
}

/// One or more consecutive single-child directories collapsed into a
/// single visual tree row — most real Java/Kotlin package hierarchies are
/// otherwise a long, mostly-empty scroll of one folder per row before
/// reaching anything with real siblings. `terminal` (the chain's last
/// node) is what the row's actions — select/rename/delete/new-file/paste/
/// expand — actually operate on/reveal; a rename, in particular,
/// deliberately only ever renames `terminal` itself, not the whole
/// collapsed chain (editing "com.example.app.backend" as one string and
/// restructuring several real directories from it is real IntelliJ
/// behavior this doesn't attempt to replicate). `label` is purely the
/// display text — just `start.name` if nothing collapsed.
pub(super) struct CollapsedDir<'a> {
    pub(super) label: String,
    pub(super) terminal: &'a FileNode,
}

/// A source root is a directory an extension names as one
/// (`syntax::is_source_root_dir`): `src/main/java`, `src/test/kotlin`, a
/// multi-module project's own nested equivalents, ….
/// Everything single-child *beneath* one of these is package structure, so
/// `render_node`/`collapse_chain` join it with `.` instead of the generic
/// `/` every other single-child directory chain uses — matching IntelliJ's
/// own "Compact Middle Packages" convention. The source-root directory
/// itself is never folded into a chain (see `collapse_chain`) — it's
/// always its own row, exactly like the real screenshot this feature was
/// built from: a "java" row, then "com.example.app.backend" as its own
/// single child row below it.
///
/// Walks forward from `start` through single-child directory descendants,
/// joining each segment's name with `sep`, stopping at the first node with
/// zero or 2+ children, whose only child is a file, or whose only child is
/// itself a source root (`syntax::is_source_root_dir`) — a source root always
/// starts its own row, never gets folded into a generic parent chain.
/// `start` itself is also never folded into a chain if it's a source root:
/// it's a boundary all on its own, so `render_node` can restart compaction
/// with `.` for everything beneath it (see that function's `child_sep`).
pub(super) fn collapse_chain<'a>(start: &'a FileNode, sep: &str) -> CollapsedDir<'a> {
    if syntax::is_source_root_dir(&start.name) {
        return CollapsedDir {
            label: start.name.clone(),
            terminal: start,
        };
    }
    let mut label = start.name.clone();
    let mut terminal = start;
    while let [only] = terminal.children.as_slice()
        && only.kind == FileKind::Dir
        && !syntax::is_source_root_dir(&only.name)
    {
        label.push_str(sep);
        label.push_str(&only.name);
        terminal = only;
    }
    CollapsedDir { label, terminal }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_node(
    ui: &mut egui::Ui,
    node: &FileNode,
    sep: &'static str,
    rename_draft: &mut Option<(PathBuf, String)>,
    should_focus_rename: bool,
    clipboard: &Option<(Vec<PathBuf>, ClipboardOp)>,
    selected: &HashSet<PathBuf>,
    server_roots: &ServerRoots,
    errors: &ErrorMarks,
    visible_order: &mut Vec<PathBuf>,
    actions: &mut TreeActions,
) {
    // A chain of single-child directories collapses into one visual row
    // (see `collapse_chain`) — `effective_path` is whichever real node this
    // row's own actions apply to: the chain's last node for a directory, or
    // `node` itself for a file (files never collapse).
    let collapsed = (node.kind == FileKind::Dir).then(|| collapse_chain(node, sep));
    let effective_path = collapsed.as_ref().map_or(&node.path, |c| &c.terminal.path);
    visible_order.push(effective_path.clone());

    let is_being_renamed = rename_draft.as_ref().is_some_and(|(p, _)| p == effective_path);
    if is_being_renamed {
        let (_, name) = rename_draft.as_mut().expect("checked above");
        show_rename_field(ui, name, should_focus_rename, actions);
        return;
    }

    let is_selected = selected.contains(effective_path);
    // For a collapsed chain of directories, its first (outermost) node
    // holds whatever any of the rest does.
    let has_error = errors.contains(&node.path);

    match collapsed {
        Some(collapsed) => {
            let terminal = collapsed.terminal;
            // Once a chain has passed through a Java/Kotlin source root,
            // everything beneath it is package structure for the rest of
            // that subtree — `.` from here on, never reverting to `/`
            // (package structure never "un-nests" back into arbitrary
            // folders beneath a source root).
            let child_sep = if syntax::is_source_root_dir(&terminal.name) {
                "."
            } else {
                sep
            };

            // Split into the disclosure-triangle icon (toggles expand/
            // collapse, entirely on its own) and a custom label rendered as
            // a `selectable_label` (this node's own Cmd/Ctrl/Shift-click
            // handling, below) — `CollapsingHeader`'s own higher-level
            // `.show()` bundles both into one whole-row click, which would
            // mean Ctrl/Shift-clicking a folder to multi-select it also
            // toggled it open/closed every time. A plain click on the
            // label *also* toggles expand (preserving today's "click
            // anywhere on the row" ergonomics for the common case) — only
            // a Cmd/Ctrl/Shift-click is select-only.
            // Keyed on the path alone (not `make_persistent_id`, which
            // mixes in the enclosing `Ui`'s own id) so `reveal` can open a
            // directory's state from outside the tree's own layout.
            let collapsing_id = tree_node_id(&terminal.path);
            let collapsing =
                egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), collapsing_id, false);
            let folder_icon = if collapsing.is_open() {
                icons::FOLDER_OPEN
            } else {
                icons::FOLDER
            };
            let is_server_root = server_roots.is_root(&terminal.path);
            let header = collapsing.show_header(ui, |ui| {
                if is_server_root {
                    let label = format!("{} \u{2022}", collapsed.label);
                    let hint = if server_roots.all_at(&terminal.path) {
                        t().side_panel.server_root_hint.to_owned()
                    } else {
                        let names: Vec<&str> = server_roots.servers_at(&terminal.path).collect();
                        msg::server_root_of(&names.join(", "))
                    };
                    row_label(ui, is_selected, folder_icon, &label, None, has_error).on_hover_text(hint)
                } else {
                    row_label(ui, is_selected, folder_icon, &collapsed.label, None, has_error)
                }
            });
            let (_, header_response, _) = header.body(|ui| {
                for child in &terminal.children {
                    render_node(
                        ui,
                        child,
                        child_sep,
                        rename_draft,
                        should_focus_rename,
                        clipboard,
                        selected,
                        server_roots,
                        errors,
                        visible_order,
                        actions,
                    );
                }
            });
            let label_response = header_response.inner;

            if label_response.clicked() {
                let modifiers = ui.input(|i| i.modifiers);
                actions.select_click = Some((terminal.path.clone(), modifiers));
                if !modifiers.command && !modifiers.shift {
                    let mut collapsing = egui::collapsing_header::CollapsingState::load_with_default_open(
                        ui.ctx(),
                        collapsing_id,
                        false,
                    );
                    collapsing.toggle(ui);
                    collapsing.store(ui.ctx());
                }
            }

            // New File/Rename are inherently single-target operations
            // — disabled, not hidden, whenever a multi-
            // selection is active, so they read as "not applicable right
            // now" rather than silently disappearing.
            let single_target = selected.len() <= 1;
            label_response.context_menu(|ui| {
                if ui
                    .add_enabled(single_target, egui::Button::new(t().common.new_file))
                    .clicked()
                {
                    actions.start_new_file = Some(terminal.path.clone());
                    ui.close();
                }
                show_new_folder(ui, &terminal.path, single_target, actions);
                if ui
                    .add_enabled(single_target, egui::Button::new(t().common.rename))
                    .clicked()
                {
                    actions.start_rename = Some(terminal.path.clone());
                    ui.close();
                }
                if ui.button(t().common.delete).clicked() {
                    actions.delete_request = Some(terminal.path.clone());
                    ui.close();
                }
                ui.separator();
                if ui.button(t().common.copy).clicked() {
                    actions.copy_request = Some(terminal.path.clone());
                    ui.close();
                }
                if ui.button(t().common.cut).clicked() {
                    actions.cut_request = Some(terminal.path.clone());
                    ui.close();
                }
                // Only a directory is a meaningful paste *target* — pasting
                // "onto" a file doesn't have an obvious destination the way
                // pasting into a folder does, so `FileKind::File` below
                // gets no Paste entry at all.
                if ui
                    .add_enabled(clipboard.is_some(), egui::Button::new(t().common.paste))
                    .clicked()
                {
                    actions.paste_request = Some(terminal.path.clone());
                    ui.close();
                }
                ui.separator();
                show_place_items(ui, &terminal.path, &terminal.path, single_target, actions);
                ui.separator();
                if is_server_root && ui.button(t().side_panel.reset_server_root).clicked() {
                    actions.server_root = Some(ServerRootChange::Reset(terminal.path.clone()));
                    ui.close();
                }
                if server_roots.shared.as_deref() != Some(terminal.path.as_path())
                    && ui
                        .add_enabled(single_target, egui::Button::new(t().side_panel.use_as_server_root))
                        .clicked()
                {
                    actions.server_root = Some(ServerRootChange::All(terminal.path.clone()));
                    ui.close();
                }
                // One server's own root: a backend's and a frontend's server
                // each scoped to their own module.
                ui.add_enabled_ui(single_target && !server_roots.servers.is_empty(), |ui| {
                    ui.menu_button(t().side_panel.use_as_root_of_one, |ui| {
                        for server in &server_roots.servers {
                            let is_only = server.roots.as_slice() == [terminal.path.as_path()];
                            if ui.add_enabled(!is_only, egui::Button::new(&server.name)).clicked() {
                                actions.server_root = Some(ServerRootChange::One {
                                    server: server.id.clone(),
                                    folder: terminal.path.clone(),
                                });
                                ui.close();
                            }
                        }
                    });
                });
                // One more, for a server that has some: a process for each, on
                // the modules being worked on of a project too large for one.
                let has_roots = |server: &&ServerRoot| !server.roots.is_empty() && !server.is_at(&terminal.path);
                if single_target && server_roots.servers.iter().any(|server| has_roots(&server)) {
                    ui.menu_button(t().side_panel.add_as_root_of_one, |ui| {
                        for server in server_roots.servers.iter().filter(has_roots) {
                            if ui.button(&server.name).clicked() {
                                actions.server_root = Some(ServerRootChange::Also {
                                    server: server.id.clone(),
                                    folder: terminal.path.clone(),
                                });
                                ui.close();
                            }
                        }
                    });
                }
            });
        }
        None => {
            // Any file can be opened — `Document::open` only fails on files
            // that aren't valid UTF-8 text (binaries, etc), and that failure
            // is reported when the open is actually attempted, not guessed
            // at here from the extension alone.
            let response = row_label(
                ui,
                is_selected,
                icons::for_file(&node.path),
                &node.name,
                Some(&node.path),
                has_error,
            );
            if actions.scroll_to.as_ref() == Some(&node.path) {
                if ui.clip_rect().contains_rect(response.rect) {
                    actions.scrolled_into_view = true;
                } else {
                    response.scroll_to_me(Some(egui::Align::Center));
                }
            }
            if response.clicked() {
                let modifiers = ui.input(|i| i.modifiers);
                actions.select_click = Some((node.path.clone(), modifiers));
                // A plain click still opens the file, unchanged from before
                // this feature existed — Cmd/Ctrl/Shift-click are the new,
                // explicit multi-select gestures layered on top ("multi-select is an
                // explicit gesture, never the
                // default"), so they select without also opening.
                if !modifiers.command && !modifiers.shift {
                    actions.open = Some(node.path.clone());
                }
            }

            let single_target = selected.len() <= 1;
            response.context_menu(|ui| {
                if ui
                    .add_enabled(single_target, egui::Button::new(t().common.new_file))
                    .clicked()
                {
                    let dir = node.path.parent().map_or_else(|| node.path.clone(), PathBuf::from);
                    actions.start_new_file = Some(dir);
                    ui.close();
                }
                if let Some(dir) = node.path.parent() {
                    show_new_folder(ui, dir, single_target, actions);
                }
                if ui
                    .add_enabled(single_target, egui::Button::new(t().common.rename))
                    .clicked()
                {
                    actions.start_rename = Some(node.path.clone());
                    ui.close();
                }
                if ui.button(t().common.delete).clicked() {
                    actions.delete_request = Some(node.path.clone());
                    ui.close();
                }
                ui.separator();
                if ui.button(t().common.copy).clicked() {
                    actions.copy_request = Some(node.path.clone());
                    ui.close();
                }
                if ui.button(t().common.cut).clicked() {
                    actions.cut_request = Some(node.path.clone());
                    ui.close();
                }
                if let Some(dir) = node.path.parent() {
                    ui.separator();
                    show_place_items(ui, &node.path, dir, single_target, actions);
                }
            });
        }
    }
}

fn show_new_folder(ui: &mut egui::Ui, dir: &Path, single_target: bool, actions: &mut TreeActions) {
    if ui.add_enabled(single_target, egui::Button::new(t().side_panel.new_folder)).clicked() {
        actions.start_new_folder = Some(dir.to_path_buf());
        ui.close();
    }
}

/// What has to do with where `path` is; `dir` is the folder it is in, or itself.
fn show_place_items(ui: &mut egui::Ui, path: &Path, dir: &Path, single_target: bool, actions: &mut TreeActions) {
    if ui.add_enabled(single_target, egui::Button::new(t().tabs.copy_path)).clicked() {
        ui.ctx().copy_text(path.display().to_string());
        ui.close();
    }
    if ui.add_enabled(single_target, egui::Button::new(t().side_panel.open_in_terminal)).clicked() {
        actions.open_terminal = Some(dir.to_path_buf());
        ui.close();
    }
    if ui.add_enabled(single_target, egui::Button::new(t().side_panel.show_in_file_manager)).clicked() {
        actions.show_folder = Some(dir.to_path_buf());
        ui.close();
    }
}
