//! Files opened, renamed, deleted and changed on the disk, and what becomes of
//! their tabs.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use fg_core::{EditorState, Language};
use fg_i18n::{msg, t};
use notify::Watcher;
use ropey::Rope;
use syntax::IncrementalParser;

use crate::file_watch;
use crate::file_watch::ReconcileOutcome;
use crate::panels::git_diff::DiffState;
use crate::panels::tabs;

/// How long the project tree waits for filesystem events to stop arriving
/// before rebuilding itself. One external action (`git checkout`, an
/// unzip, a build that writes into a watched source folder) produces many
/// individual events; rebuilding per event would walk the whole project
/// repeatedly for what the user experiences as a single change.
pub(super) const TREE_REFRESH_DEBOUNCE_SECONDS: f64 = 0.3;

pub(super) fn open_path(
    state: &mut EditorState,
    parsers: &mut Vec<Option<IncrementalParser>>,
    last_error: &mut Option<String>,
    diff: &mut DiffState,
    diff_root: Option<PathBuf>,
    path: PathBuf,
) {
    match state.open_tab(path) {
        Ok(index) => {
            if index == parsers.len() {
                let parser = tabs::open_parser_for(&mut state.open_tabs[index]);
                parsers.push(parser);
            }
            if let Some(root) = diff_root {
                diff.run(state.open_tabs[index].path.clone(), root);
            }
        }
        Err(err) => {
            // Both variants carry their own `PathBuf`, so the display string
            // is built here in the failure arm only, instead of
            // unconditionally before the match on every open attempt.
            let message = match &err {
                fg_core::OpenDocumentError::Binary(path) => msg::couldnt_open_not_text(&path.display().to_string()),
                fg_core::OpenDocumentError::Io(path, e) => {
                    msg::couldnt_open(&path.display().to_string(), &e.to_string())
                }
            };
            crate::errors::report(last_error, message);
        }
    }
}

/// Resolves `pending_navigation` (the HTTP route map's jump-to-handler) once its target document is open: converts the byte
/// offset to a char offset via that document's buffer, clears the field, and
/// returns `(path, char_offset)` for the caller to act on. `None` if there's
/// nothing pending, or the target document isn't open yet — left pending for
/// a later frame to retry, though in practice `open_path` always opens it
/// synchronously before this ever runs, so that path doesn't currently
/// happen.
pub(super) fn resolve_pending_navigation(
    state: &EditorState,
    pending_navigation: &mut Option<(PathBuf, usize)>,
) -> Option<(PathBuf, usize)> {
    let (path, byte) = pending_navigation.clone()?;
    let doc = state.open_tabs.iter().find(|d| d.path == path)?;
    // `byte` was resolved against the target buffer's text at the moment
    // the navigation was queued; an edit (this document's own, or an
    // external reload) landing before this frame gets to resolve it can
    // shrink the buffer out from under that offset. `Rope::byte_to_char`
    // panics on an out-of-bounds offset, so clamp to the buffer's current
    // length first — same defensive clamp `build_click`'s own line/column
    // resolution already applies for the identical "stale target" shape.
    let byte = byte.min(doc.buffer.len_bytes());
    let char_offset = doc.buffer.byte_to_char(byte);
    *pending_navigation = None;
    Some((path, char_offset))
}

/// Closes every open tab whose path is `path` itself or starts inside it,
/// keeping `parsers` in lockstep — used when `path` was deleted out from
/// under the tree. A directory delete removes every file beneath it (via
/// `remove_dir_all`), so every tab pointing anywhere under it needs to
/// close, not just one pointing at `path` exactly; a plain file delete is
/// just the case where the only tab that can match is `path` itself.
/// Iterates back-to-front so removing an index never shifts the position
/// of one still to be checked.
pub(super) fn close_tabs_under(state: &mut EditorState, parsers: &mut Vec<Option<IncrementalParser>>, path: &Path) {
    for index in (0..state.open_tabs.len()).rev() {
        if state.open_tabs[index].path().starts_with(path) {
            state.close_tab(index);
            parsers.remove(index);
        }
    }
    state.move_closed_breakpoints(path, None);
}

/// Repoints every open tab under `old` to the equivalent path under `new`,
/// recreating each one's parser if the rename changed its language —
/// including to or from no language at all (e.g. `.java` -> `.kt`, or
/// `.java` -> `.txt`). A directory rename moves every file beneath it, so
/// every tab pointing anywhere under `old` needs repointing; `strip_prefix`
/// against a tab whose path *is* `old` (the plain file-rename case) yields
/// an empty suffix. `new.join(suffix)` on an empty suffix is *not* simply
/// `new`: it appends a trailing separator (e.g. `new/`), which `PathBuf`'s
/// `==` treats as equal to `new` but which the OS does not — a later
/// `std::fs::write` to that path fails with "Is a directory", since a
/// trailing separator tells the OS the path must resolve to one. So the
/// empty-suffix case is handled separately, without going through `join` at
/// all.
pub(super) fn handle_rename(state: &mut EditorState, parsers: &mut [Option<IncrementalParser>], old: &Path, new: &Path) {
    state.move_closed_breakpoints(old, Some(new));
    // Split-borrowed so the loop below can read the language registry
    // while holding `open_tabs` mutably — they are separate fields, but
    // only an explicit destructure tells the borrow checker that.
    let EditorState {
        languages, open_tabs, ..
    } = state;
    for (index, doc) in open_tabs.iter_mut().enumerate() {
        let Ok(suffix) = doc.path().strip_prefix(old) else {
            continue;
        };
        let new_path = if suffix.as_os_str().is_empty() {
            new.to_path_buf()
        } else {
            new.join(suffix)
        };
        doc.path = new_path.clone();

        let new_language = languages
            .language_for_path(&new_path)
            .map(|registered| Language::new(registered.static_id));
        if new_language != doc.language {
            doc.language = new_language;
            parsers[index] = tabs::open_parser_for(doc);
        }
    }
}

/// Replaces tab `index`'s buffer with `new_content` (an external change
/// `file_watch::ReconcileOutcome::ReloadTransparently` cleared to reload, or
/// the external-change banner's manual "Reload" button) and gives it a
/// fresh parser — the same "content changed out from under the existing
/// tree, start over" move `handle_rename` already makes for a rename that
/// changes a file's language, and every brand-new tab open already makes
/// for its very first parse. Also kicks off a fresh `git diff`
/// unconditionally (`PLAN.md` Track 9 Phase 1's "on reload" trigger, a
/// no-op when `diff_root` is `None`) — `panels::git_diff::DiffState::
/// check_for_saves`'s own dirty-transition heuristic already happens to
/// catch the manual-Reload case (discarding local edits is itself a dirty
/// -> clean transition) but *not* this transparent-auto-reload case (never
/// dirty before or after, since it only fires when there were no local
/// edits to begin with), so this explicit call is what actually covers it;
/// re-running for the manual-Reload case too is harmless, just redundant.
fn reload_tab_from_disk(
    state: &mut EditorState,
    parsers: &mut [Option<IncrementalParser>],
    index: usize,
    new_content: &str,
    diff: &mut DiffState,
    diff_root: Option<PathBuf>,
) {
    let doc = &mut state.open_tabs[index];
    let old_text = doc.buffer.to_string();
    let edit = syntax::diff_edit(&old_text, new_content);
    crate::widgets::editor::move_breakpoints(doc, &old_text, new_content, &edit);
    doc.buffer.replace(Rope::from_str(new_content));
    doc.saved_buffer = doc.buffer.rope().clone();
    doc.detected_indent = fg_core::detect_indent(new_content);
    doc.lsp_version += 1;
    doc.lsp_sync_pending = true;
    doc.lsp_save_pending = true;
    parsers[index] = tabs::open_parser_for(doc);
    if let Some(root) = diff_root {
        diff.run(doc.path.clone(), root);
    }
}

/// Adds/removes `watcher`'s directory watches to match whatever `state`'s
/// open tabs currently need (`file_watch::watched_dirs_for`), called once
/// a frame — cheap even every frame (a HashSet diff over, realistically, a
/// handful of paths), and simpler than trying to hook this into every
/// individual place a tab can open or close instead. A `watch`/`unwatch`
/// failure (a directory that vanished, permissions) is silently dropped
/// rather than surfaced through `last_error`: this runs unconditionally
/// every frame regardless of whether anything actually changed, so a
/// persistently-failing directory would otherwise spam the same error
/// every frame forever.
pub(super) fn sync_watched_dirs(
    watcher: &mut Option<notify::RecommendedWatcher>,
    watched_dirs: &mut HashSet<PathBuf>,
    state: &EditorState,
) {
    let Some(watcher) = watcher else { return };
    let mut needed = file_watch::watched_dirs_for(state.open_tabs.iter().map(|doc| doc.path()));
    // Every directory the project tree shows, so a file created or deleted
    // outside FoxGarden (a `git checkout`, a `mvn archetype:generate`, an
    // editor in another window) updates the side panel instead of leaving
    // it quietly wrong until the user happens to do something that
    // refreshes it. `Project::directories` already excludes `target/`,
    // `.git/` and friends, so this doesn't register watches for build
    // churn.
    if let Some(project) = &state.project {
        needed.extend(project.directories());
    }
    for dir in needed.difference(watched_dirs) {
        let _ = watcher.watch(dir, notify::RecursiveMode::NonRecursive);
    }
    for dir in watched_dirs.difference(&needed) {
        let _ = watcher.unwatch(dir);
    }
    *watched_dirs = needed;
}

/// What `process_file_events` found beyond the open tabs it reconciled.
#[derive(Default)]
pub(super) struct FileEvents {
    /// A file or folder appeared or went away.
    pub(super) tree_changed: bool,
    /// Every file reported, open in a tab or not.
    pub(super) changed: file_watch::ChangedFiles,
}

/// Drains every filesystem event `file_watcher` has queued since the last
/// frame, reconciling each one that touches an open tab
/// (`file_watch::reconcile`) — `try_recv` never blocks, so a frame with no
/// pending events costs one empty channel check. Paths outside any open
/// tab (most events, for a directory holding more than one file) are only
/// listed in the result; `find_tab` is the same "does this path have an open
/// tab" lookup every other path-driven outcome in this app already uses.
pub(super) fn process_file_events(
    rx: &std::sync::mpsc::Receiver<notify::Result<notify::Event>>,
    state: &mut EditorState,
    parsers: &mut [Option<IncrementalParser>],
    external_conflicts: &mut HashSet<PathBuf>,
    externally_deleted: &mut HashSet<PathBuf>,
    diff: &mut DiffState,
    diff_root: Option<&Path>,
) -> FileEvents {
    let mut events = FileEvents::default();
    while let Ok(event_result) = rx.try_recv() {
        let Ok(event) = event_result else { continue };
        if !matches!(
            event.kind,
            notify::EventKind::Modify(_) | notify::EventKind::Create(_) | notify::EventKind::Remove(_)
        ) {
            continue;
        }
        // A create or delete changes the *shape* of the tree, so the side
        // panel needs rebuilding — including for paths with no open tab,
        // which is the common case (a file appearing in a folder nobody
        // has opened yet). A plain content modification never does.
        if matches!(event.kind, notify::EventKind::Create(_) | notify::EventKind::Remove(_)) {
            events.tree_changed = true;
        }
        let created = matches!(event.kind, notify::EventKind::Create(_));
        for path in &event.paths {
            *events.changed.entry(path.clone()).or_default() |= created;
            let Some(index) = state.find_tab(path) else {
                continue;
            };
            let disk_content = std::fs::read_to_string(path).ok();
            let doc = &state.open_tabs[index];
            let outcome = file_watch::reconcile(doc.is_dirty(), &doc.buffer.to_string(), disk_content.as_deref());

            match outcome {
                ReconcileOutcome::Unchanged => {
                    external_conflicts.remove(path);
                    externally_deleted.remove(path);
                }
                ReconcileOutcome::ReloadTransparently => {
                    reload_tab_from_disk(
                        state,
                        parsers,
                        index,
                        &disk_content.expect("Some per ReloadTransparently"),
                        diff,
                        diff_root.map(Path::to_path_buf),
                    );
                    external_conflicts.remove(path);
                    externally_deleted.remove(path);
                }
                ReconcileOutcome::Conflict => {
                    external_conflicts.insert(path.clone());
                }
                ReconcileOutcome::Deleted => {
                    externally_deleted.insert(path.clone());
                    external_conflicts.remove(path);
                }
            }
        }
    }
    // Once per file, however many events told of it.
    for path in events.changed.keys() {
        state.follow_closed_file(path);
    }
    events
}

/// Draws the "changed on disk" / "deleted on disk" banner for the active
/// tab, if it's flagged in either set — directly above the tab bar/editor,
/// inside the same `CentralPanel` (see `FoxGardenApp::ui`), rather than as
/// its own dialog: this is meant to read as "a heads-up about the file
/// you're already looking at," not an interruption that has to be
/// dismissed before continuing to work.
pub(super) fn show_external_change_banner(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    parsers: &mut [Option<IncrementalParser>],
    external_conflicts: &mut HashSet<PathBuf>,
    externally_deleted: &mut HashSet<PathBuf>,
    diff: &mut DiffState,
) {
    let Some(active) = state.active_tab else {
        return;
    };
    let path = state.open_tabs[active].path().to_path_buf();
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();

    if externally_deleted.contains(&path) {
        ui.horizontal(|ui| {
            ui.label(msg::file_deleted_on_disk(&name));
            if ui.button(t().common.dismiss).clicked() {
                externally_deleted.remove(&path);
            }
        });
        ui.separator();
    } else if external_conflicts.contains(&path) {
        ui.horizontal(|ui| {
            ui.label(msg::file_changed_on_disk(&name));
            if ui.button(t().common.reload).clicked() {
                if let Ok(content) = std::fs::read_to_string(&path) {
                    // No explicit `git diff` trigger here — discarding
                    // local edits to match disk is itself a dirty -> clean
                    // transition, which `DiffState::check_for_saves`
                    // (called once per frame from `FoxGardenApp::ui`)
                    // already catches generically. See `reload_tab_from_
                    // disk`'s own doc comment.
                    reload_tab_from_disk(state, parsers, active, &content, diff, None);
                }
                external_conflicts.remove(&path);
            }
            if ui.button(t().common.keep_mine).clicked() {
                external_conflicts.remove(&path);
            }
        });
        ui.separator();
    }
}
