mod actions;
mod error_marks;
mod file_operations;
mod rows;
mod tree;

use fg_i18n::{msg, t};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use fg_core::{EditorState, FileKind, FileNode};

use crate::keymap;
use crate::lsp_state::{ProjectProblems, ServerRootChange, ServerRoots};
use crate::panels::command_palette::Command;
use crate::style::icons;
use crate::terminal;

use actions::{TreeActions, apply_selection_click, apply_tree_actions, show_delete_confirm, show_delete_for_good};
pub(crate) use error_marks::error_paths;
use error_marks::{ClosedErrors, ErrorMarks};
use rows::show_new_file_row;
use tree::{render_node, tree_node_id};

/// Which action a previous Copy/Cut left waiting for Paste — `SidePanelState
/// ::clipboard`'s tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardOp {
    Copy,
    Cut,
}

/// Transient UI state for the side panel, owned by the caller across frames.
#[derive(Default)]
pub struct SidePanelState {
    /// A path to scroll to, expand every ancestor of, and select — set by
    /// `request_reveal` (a tab's "Reveal in Tree"), consumed on the next
    /// frame this panel draws.
    reveal_request: Option<PathBuf>,
    /// The row `reveal` selected, still to be scrolled into view, and how
    /// many more frames to try: the ancestors it opened animate open, so the
    /// row may need a few frames to be drawn where it ends up, and a path
    /// with no row (outside the tree) must not be chased forever.
    scroll_target: Option<(PathBuf, u8)>,
    /// The project root this panel has already auto-expanded, so opening a
    /// project expands its first few rows exactly once and never fights the
    /// user's own collapsing afterwards.
    auto_expanded_root: Option<PathBuf>,
    /// The "Open Folder" dialog, when one is up — on its own thread, so a
    /// slow (or never-appearing) native/portal dialog can't freeze the
    /// editor behind it. See `crate::folder_picker`.
    folder_picker: crate::folder_picker::FolderPicker,
    /// (target directory, typed name so far).
    new_file_draft: Option<(PathBuf, String)>,
    rename_draft: Option<(PathBuf, String)>,
    /// The path(s) awaiting delete confirmation — more than one whenever the
    /// triggering Delete was invoked over an active multi-selection
    /// (`PLAN.md` Track 1 Phase 2), so the confirm dialog can ask once
    /// ("Delete 4 items?") instead of once per file.
    pending_delete: Option<Vec<PathBuf>>,
    /// What the trash did not take and why, until it is deleted for good or
    /// left.
    not_trashed: Vec<(PathBuf, String)>,
    /// Whether `new_file_draft` names a folder.
    drafts_folder: bool,
    /// Set whenever `new_file_draft`/`rename_draft` is freshly opened,
    /// consumed (cleared) by the very next frame that draws the
    /// corresponding text field — so a freshly opened "New File"/rename
    /// input grabs keyboard focus immediately instead of requiring an
    /// extra click before the user can type.
    focus_new_file: bool,
    focus_rename: bool,
    /// The file(s)/directory(-ies) a Copy or Cut is waiting to be pasted
    /// somewhere — set by a tree node's "Copy"/"Cut" context-menu entry
    /// (more than one path whenever that node was part of an active multi-
    /// selection, `PLAN.md` Track 1 Phase 2), read (and, for `Cut`, cleared)
    /// by a directory's "Paste" entry. `Copy` stays here across a paste (so
    /// it can be pasted again elsewhere, same as an OS file manager); `Cut`
    /// is one-shot.
    clipboard: Option<(Vec<PathBuf>, ClipboardOp)>,
    /// Multi-selected tree nodes (`PLAN.md` Track 1) — Cmd/Ctrl+Click
    /// toggles a node in/out, Shift+Click selects the contiguous visible
    /// range from `last_selected`, a plain click collapses the set back to
    /// just that one node. Deliberately independent of any "currently open
    /// tab" concept: a file's tab being open and its tree node being
    /// selected are unrelated states.
    selected: HashSet<PathBuf>,
    closed_errors: ClosedErrors,
    /// The anchor a Shift+Click extends a range from — set by the last
    /// plain or Cmd/Ctrl+Click, left untouched by a Shift+Click itself so
    /// repeated Shift+Clicks from the same starting point keep recomputing
    /// a fresh range rather than drifting from wherever the previous one
    /// ended.
    last_selected: Option<PathBuf>,
}

impl SidePanelState {
    /// Opens the "New File" input targeting `dir`. Used by both the side
    /// panel's own "New File…" button/context-menu entries and the menu
    /// bar's File > New File item.
    pub fn begin_new_file(&mut self, dir: PathBuf) {
        self.new_file_draft = Some((dir, String::new()));
        self.drafts_folder = false;
        self.focus_new_file = true;
    }

    fn begin_new_folder(&mut self, dir: PathBuf) {
        self.begin_new_file(dir);
        self.drafts_folder = true;
    }
}

/// What the side panel wants the caller to do this frame.
#[derive(Default)]
pub struct SidePanelOutcome {
    /// A file (newly created or clicked in the tree) that should be opened.
    pub open: Option<PathBuf>,
    /// One entry per file/directory renamed or moved on disk this frame
    /// (more than one after a multi-selected Cut+Paste, `PLAN.md` Track 1
    /// Phase 2); any tab pointing at an `old` should be repointed to its
    /// matching `new`.
    pub renamed: Vec<(PathBuf, PathBuf)>,
    /// One entry per file/directory deleted from disk this frame (more than
    /// one after a multi-selected batch delete); any tab pointing at one
    /// should close.
    pub deleted: Vec<PathBuf>,
    /// A user-facing message for a failure this frame (open project,
    /// create/rename/delete file, refresh tree, ...), for the caller to
    /// surface through the app's shared error modal. `Some` overwrites
    /// whatever the caller was already holding — last error wins, same as
    /// every other single-slot outcome field here.
    pub error: Option<String>,
    /// Paths that appeared on disk this frame (a new file, a pasted copy)
    /// — used to patch them straight into the in-memory tree, so they show
    /// up in the same frame the user created them.
    pub created: Vec<PathBuf>,
    /// Something this frame changed the shape of the tree on disk (a file
    /// created, renamed, deleted, or pasted), so the caller should schedule
    /// a rebuild. Deliberately *not* rebuilt here: walking a real project
    /// takes long enough to be visible, and the caller already owns a
    /// debounced, background-threaded refresh for exactly this (see
    /// `FoxGardenApp`'s own `tree_refresh_due`) — doing it inline as well
    /// would mean paying for the same walk twice, on the UI thread.
    pub tree_changed: bool,
    /// The user moved language servers' roots, for the caller to save and
    /// apply (`LspState::set_server_root`, `TECHNICAL_DEBT.md` #30).
    pub server_root: Option<ServerRootChange>,
}

/// What `path` is right now on disk — the tree distinguishes the two, and
/// a just-created path is always readable here (it was created moments ago
/// by the same frame). Anything unreadable is treated as a file, which is
/// the harmless guess: the very next background refresh corrects it.
fn kind_on_disk(path: &std::path::Path) -> fg_core::FileKind {
    if path.is_dir() {
        fg_core::FileKind::Dir
    } else {
        fg_core::FileKind::File
    }
}

/// `server_roots` says where language servers are rooted: a folder some are
/// rooted at is marked and its menu offers the reset.
pub fn show(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    panel: &mut SidePanelState,
    server_roots: &ServerRoots,
    problems: &ProjectProblems,
) -> SidePanelOutcome {
    let mut outcome = SidePanelOutcome::default();
    if let Some(path) = panel.reveal_request.take() {
        reveal(ui.ctx(), panel, &path);
    }
    if let Some(project) = &state.project
        && panel.auto_expanded_root.as_ref() != Some(&project.root)
    {
        panel.auto_expanded_root = Some(project.root.clone());
        expand_until_branching(ui.ctx(), &project.tree);
    }

    ui.horizontal(|ui| {
        if ui
            .add_enabled(
                !panel.folder_picker.is_open(),
                egui::Button::new(icons::OPEN_FOLDER.to_string()),
            )
            .on_hover_text(keymap::hint(t().side_panel.open_folder_hint, Command::OpenFolder))
            .clicked()
        {
            // Default to the already-open project's folder, if there is
            // one, so re-opening (a sibling folder, or the same project
            // after it was closed) doesn't mean re-navigating away from
            // wherever the OS's own default (home, Desktop, ...) happens
            // to be every single time.
            panel.folder_picker.open(state.project.as_ref().map(|p| p.root.clone()));
        }
        if let Some(root) = state.project.as_ref().map(|p| p.root.clone()) {
            if ui
                .button(icons::NEW_FILE.to_string())
                .on_hover_text(t().side_panel.new_file_hint)
                .clicked()
            {
                panel.begin_new_file(root.clone());
            }
            if ui
                .button(icons::TERMINAL.to_string())
                .on_hover_text(t().side_panel.open_terminal_hint)
                .clicked()
                && let Err(err) = terminal::open(&root)
            {
                outcome.error = Some(msg::failed_to_open_terminal(&err.to_string()));
            }
            let open_file = state
                .active_tab
                .and_then(|index| state.open_tabs.get(index))
                .map(|doc| doc.path.clone())
                .filter(|path| path.starts_with(&root));
            if ui
                .add_enabled(open_file.is_some(), egui::Button::new(icons::LOCATE_FILE.to_string()))
                .on_hover_text(t().side_panel.select_opened_file_hint)
                .clicked()
                && let Some(path) = open_file
            {
                reveal(ui.ctx(), panel, &path);
            }
        }
    });

    let created = show_new_file_row(ui, state, panel, &mut outcome);

    ui.separator();

    let mut actions = TreeActions {
        scroll_to: panel.scroll_target.as_ref().map(|(path, _)| path.clone()),
        ..Default::default()
    };
    // This frame's flattened, currently-visible node order (depth-first,
    // skipping a collapsed directory's children) — built alongside the walk
    // itself so a Shift+Click's range can be resolved against it afterward,
    // regardless of whether the anchor is above or below the clicked node.
    let mut visible_order = Vec::new();
    if let Some(project) = &state.project {
        // Taken before the tree walk (which only ever visits *one* node
        // matching `rename_draft`, so a plain `bool` threaded through the
        // recursion is enough — no need for `render_node` to reach back
        // into `panel` itself for it).
        let should_focus_rename = std::mem::take(&mut panel.focus_rename);
        panel.closed_errors.refresh(problems, &state.open_tabs, &project.root);
        let errors = ErrorMarks {
            open: error_paths(&state.open_tabs, &project.root),
            closed: &panel.closed_errors.paths,
        };
        egui::ScrollArea::vertical().show(ui, |ui| {
            render_node(
                ui,
                &project.tree,
                "/",
                &mut panel.rename_draft,
                should_focus_rename,
                &panel.clipboard,
                &panel.selected,
                server_roots,
                &errors,
                &mut visible_order,
                &mut actions,
            );
        });
    } else {
        ui.weak(t().side_panel.no_folder_open);
    }

    if let Some((path, modifiers)) = actions.select_click.take() {
        apply_selection_click(panel, &path, modifiers, &visible_order);
    }
    if let Some((_, frames_left)) = &mut panel.scroll_target {
        if actions.scrolled_into_view || *frames_left == 0 {
            panel.scroll_target = None;
        } else {
            *frames_left -= 1;
            ui.ctx().request_repaint();
        }
    }

    let pasted = apply_tree_actions(panel, actions, &mut outcome);
    show_delete_confirm(ui, panel, &mut outcome);
    show_delete_for_good(ui, panel, &mut outcome);

    // Only genuinely tree-changing actions need a refresh — opening an
    // *existing* file (also carried on `outcome.open`, via a tree click)
    // doesn't touch the filesystem, so re-walking the whole project for it
    // would be a pointless full directory read on every single file click.
    outcome.tree_changed = created || pasted || !outcome.renamed.is_empty() || !outcome.deleted.is_empty();
    // Patch the in-memory tree with exactly what changed, rather than
    // re-walking the project for it: the user sees the result in this same
    // frame, and the caller's own background refresh (which lands later)
    // only has to confirm what's already shown.
    if outcome.tree_changed
        && let Some(project) = state.project.as_mut()
    {
        for path in &outcome.deleted {
            project.remove_path(path);
        }
        for (old, new) in &outcome.renamed {
            project.remove_path(old);
            project.insert_path(new, kind_on_disk(new));
        }
        for path in &outcome.created {
            project.insert_path(path, kind_on_disk(path));
        }
    }
    forget_moved_selection(panel, &outcome.deleted, &outcome.renamed);

    outcome
}

/// Keeps the multi-selection pointing at paths that still exist: a deleted
/// node (or anything under a deleted folder) leaves it, and a renamed or
/// moved one follows its new path. Left alone, the next Delete/Copy/Cut
/// acted on paths that were already gone ("Delete 2 items?" for files
/// deleted a moment ago).
fn forget_moved_selection(panel: &mut SidePanelState, deleted: &[PathBuf], renamed: &[(PathBuf, PathBuf)]) {
    if deleted.is_empty() && renamed.is_empty() {
        return;
    }
    let selected = std::mem::take(&mut panel.selected);
    panel.selected = selected
        .into_iter()
        .filter(|path| !deleted.iter().any(|gone| path.starts_with(gone)))
        .map(|path| {
            renamed
                .iter()
                .find_map(|(old, new)| path.strip_prefix(old).ok().map(|rest| new.join(rest)))
                .unwrap_or(path)
        })
        .collect();
    if panel.last_selected.as_ref().is_some_and(|last| !panel.selected.contains(last)) {
        panel.last_selected = None;
    }
}

/// Opens the rows between the project root and the first directory that
/// actually branches, once, when a project is opened.
///
/// A freshly opened Maven project otherwise shows a single collapsed row,
/// and reaching the first source file takes four clicks through directories
/// that had exactly one child each — every one of which the user would have
/// expanded anyway. Stops at the first directory with more than one entry
/// (that's a real choice, and the user's to make) and never runs again for
/// the same project, so collapsing something back stays collapsed.
fn expand_until_branching(ctx: &egui::Context, root: &FileNode) {
    let mut node = root;
    // Bounded so a pathological chain (a deeply nested single-child tree)
    // can't expand the panel into an unreadable ladder.
    for _ in 0..8 {
        let mut collapsing =
            egui::collapsing_header::CollapsingState::load_with_default_open(ctx, tree_node_id(&node.path), false);
        collapsing.set_open(true);
        collapsing.store(ctx);

        let directories: Vec<&FileNode> = node.children.iter().filter(|c| c.kind == FileKind::Dir).collect();
        let [only] = directories.as_slice() else {
            return;
        };
        if node.children.len() > 1 {
            return;
        }
        node = only;
    }
}

impl SidePanelState {
    /// Opens the "choose a folder" dialog, as the toolbar's own button
    /// does — for the welcome screen, which offers the same action.
    pub fn open_folder_picker(&mut self, start_dir: Option<PathBuf>) {
        self.folder_picker.open(start_dir);
    }

    /// The folder picked in that dialog, once. Asked for by the app and not by
    /// `show`: the dialog also opens by its key, with the panel hidden.
    pub fn picked_folder(&mut self) -> Option<PathBuf> {
        self.folder_picker.poll()
    }

    #[cfg(test)]
    pub fn answer_folder_picker(&mut self, folder: PathBuf) {
        self.folder_picker = crate::folder_picker::FolderPicker::answered(folder);
    }

    /// Asks the tree to reveal `path` on its next frame — see `reveal`.
    pub fn request_reveal(&mut self, path: PathBuf) {
        self.reveal_request = Some(path);
    }
}

/// Expands every directory between the project root and `path`, and selects
/// `path` itself.
///
/// Expansion state belongs to egui (each row is a `CollapsingState` keyed by
/// its own path), so revealing means opening each ancestor's state directly
/// rather than tracking a parallel set of open directories here. A path
/// outside the open project simply expands nothing — its ancestors have no
/// rows to open.
fn reveal(ctx: &egui::Context, panel: &mut SidePanelState, path: &Path) {
    for ancestor in path.ancestors().skip(1) {
        let id = tree_node_id(ancestor);
        let mut collapsing = egui::collapsing_header::CollapsingState::load_with_default_open(ctx, id, false);
        collapsing.set_open(true);
        collapsing.store(ctx);
    }
    panel.selected.clear();
    panel.selected.insert(path.to_path_buf());
    panel.last_selected = Some(path.to_path_buf());
    panel.scroll_target = Some((path.to_path_buf(), 30));
}

#[cfg(test)]
mod side_panel_test;
