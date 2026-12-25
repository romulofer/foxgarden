//! The session: the project, its tabs, breakpoints and watches, kept from one
//! start to the next.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use fg_core::{ClosedBreakpoints, EditorState};
use fg_i18n::msg;
use syntax::IncrementalParser;

use super::storage_keys::{
    ACTIVE_TAB_KEY, BOTTOM_DOCK_OPEN_KEY, BOTTOM_DOCK_TAB_KEY, BREAKPOINTS_KEY, BUILD_PANEL_VISIBLE_KEY,
    CHOSEN_RUN_CONFIGS_KEY, EXCEPTION_CLASSES_KEY, EXCEPTION_FILTERS_KEY, LAST_PROJECT_KEY, OPEN_TABS_KEY,
    RECENT_PROJECTS_KEY, TERMINAL_PANEL_VISIBLE_KEY, WATCHES_KEY,
};
use crate::panels::bottom_dock::{BottomDock, BottomTab};
use crate::panels::tabs;

/// Reopens whatever `persist_session` saved: the last project folder, its
/// open tabs (each given a parser, same as any other tab open), and which
/// one was focused. Free function (rather than inlined into `new`) so it's
/// testable against a fake `Storage` without needing a real
/// `eframe::CreationContext`, which isn't practically constructible in a
/// unit test.
pub(super) fn restore_session(
    storage: &dyn eframe::Storage,
    state: &mut EditorState,
    parsers: &mut Vec<Option<IncrementalParser>>,
    last_error: &mut Option<String>,
) {
    // Before the project, which finds its files' breakpoints again in what they
    // say now, and the tabs, each of which takes its own.
    if let Some(breakpoints) = storage.get_string(BREAKPOINTS_KEY) {
        state.closed_breakpoints = parse_breakpoints(&breakpoints);
    }

    if let Some(last_project) = storage.get_string(LAST_PROJECT_KEY) {
        let path = PathBuf::from(last_project);
        if path.is_dir()
            && let Err(err) = state.open_project(path)
        {
            crate::errors::report(last_error, msg::failed_to_reopen_last_project(&err.to_string()));
        }
    }

    if let Some(watches) = storage.get_string(WATCHES_KEY) {
        state.watches = serde_json::from_str(&watches).unwrap_or_default();
    }
    if let Some(filters) = storage.get_string(EXCEPTION_FILTERS_KEY) {
        state.exception_filters = serde_json::from_str(&filters).unwrap_or_default();
    }
    if let Some(classes) = storage.get_string(EXCEPTION_CLASSES_KEY) {
        state.exception_classes = serde_json::from_str(&classes).unwrap_or_default();
    }
    if let Some(chosen) = storage.get_string(CHOSEN_RUN_CONFIGS_KEY) {
        state.chosen_run_configs = serde_json::from_str(&chosen).unwrap_or_default();
    }

    if let Some(open_tabs) = storage.get_string(OPEN_TABS_KEY) {
        for path_str in open_tabs.lines() {
            let path = PathBuf::from(path_str);
            if !path.is_file() {
                // Deleted, moved, or on since-unmounted storage since last
                // exit — just skip it rather than surfacing an error for a
                // tab the user can't act on.
                continue;
            }
            match state.open_tab(path) {
                Ok(index) => {
                    if index == parsers.len() {
                        let doc = &mut state.open_tabs[index];
                        doc.read_only = crate::goto_definition::is_virtual_document(doc.path());
                        parsers.push(tabs::open_parser_for(doc));
                    }
                }
                Err(err) => crate::errors::report(last_error, msg::failed_to_reopen_tab(&err.to_string())),
            }
        }
    }

    if let Some(active_path) = storage.get_string(ACTIVE_TAB_KEY)
        && let Some(index) = state.find_tab(Path::new(&active_path))
    {
        state.focus_tab(index);
    }
}

/// The breakpoints `persist_session` stored. Those stored before the lines
/// they are on were kept with them are read too.
pub(super) fn parse_breakpoints(stored: &str) -> BTreeMap<PathBuf, ClosedBreakpoints> {
    serde_json::from_str(stored).unwrap_or_else(|_| {
        let by_line_only: BTreeMap<PathBuf, fg_core::Breakpoints> = serde_json::from_str(stored).unwrap_or_default();
        by_line_only.into_iter().map(|(path, at)| (path, ClosedBreakpoints::without_text(at))).collect()
    })
}

/// Inverse of `restore_session`: writes the project folder, open tab paths
/// (in tab order), and the focused tab's path, so the next launch can
/// reconstruct the same session.
pub(super) fn persist_session(storage: &mut dyn eframe::Storage, state: &EditorState, recent_projects: &[PathBuf]) {
    storage.set_string(
        RECENT_PROJECTS_KEY,
        recent_projects
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("\n"),
    );
    if let Some(project) = &state.project {
        storage.set_string(LAST_PROJECT_KEY, project.root.to_string_lossy().into_owned());
    }

    let open_tabs = state
        .open_tabs
        .iter()
        .map(|doc| doc.path().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("\n");
    storage.set_string(OPEN_TABS_KEY, open_tabs);

    let active_tab = state
        .active_tab
        .and_then(|index| state.open_tabs.get(index))
        .map(|doc| doc.path().to_string_lossy().into_owned())
        .unwrap_or_default();
    storage.set_string(ACTIVE_TAB_KEY, active_tab);

    let open = state.open_tabs.iter().filter(|doc| !doc.breakpoints.is_empty()).map(|doc| {
        let breakpoints = ClosedBreakpoints::new(doc.breakpoints.clone(), &doc.buffer.to_string());
        (doc.path.to_string_lossy(), Cow::Owned(breakpoints))
    });
    let closed = state.closed_breakpoints.iter();
    let breakpoints: BTreeMap<_, _> =
        open.chain(closed.map(|(path, closed)| (path.to_string_lossy(), Cow::Borrowed(closed)))).collect();
    storage.set_string(BREAKPOINTS_KEY, serde_json::to_string(&breakpoints).unwrap_or_default());

    let by_project = |lists: &BTreeMap<PathBuf, Vec<String>>| {
        let lists = lists.iter().filter(|(_, list)| !list.is_empty());
        lists.map(|(root, list)| (root.to_string_lossy().into_owned(), list.clone())).collect::<BTreeMap<_, _>>()
    };
    storage.set_string(WATCHES_KEY, serde_json::to_string(&by_project(&state.watches)).unwrap_or_default());

    storage.set_string(EXCEPTION_FILTERS_KEY, serde_json::to_string(&state.exception_filters).unwrap_or_default());
    let classes: BTreeMap<_, _> = state.exception_classes.iter().map(|(adapter, classes)| (adapter, by_project(classes))).collect();
    storage.set_string(EXCEPTION_CLASSES_KEY, serde_json::to_string(&classes).unwrap_or_default());

    let chosen: BTreeMap<_, _> =
        state.chosen_run_configs.iter().map(|(root, name)| (root.to_string_lossy(), name)).collect();
    storage.set_string(CHOSEN_RUN_CONFIGS_KEY, serde_json::to_string(&chosen).unwrap_or_default());
}

/// Restores the bottom dock (`panels::bottom_dock`), including the
/// one-way migration off the three separate `*_panel_visible` flags that
/// preceded it.
///
/// An install upgrading into the dock has no `BOTTOM_DOCK_*` keys but may
/// well have a terminal or build panel saved as open, and silently
/// swallowing that would read as "the upgrade closed my terminal". So the
/// legacy keys decide both halves when the new ones are absent: open if
/// *either* old panel was, on the Terminal tab if that one was open (it
/// owned the shortcut, so it's the likelier of the two to have been the one
/// in use) and the Build tab otherwise. The profiler had no persisted flag
/// of its own to migrate — it only ever opened itself when a capture
/// landed.
pub(super) fn restore_bottom_dock(storage: &dyn eframe::Storage) -> BottomDock {
    if let Some(open) = storage.get_string(BOTTOM_DOCK_OPEN_KEY) {
        let active = storage
            .get_string(BOTTOM_DOCK_TAB_KEY)
            .and_then(|tab| BottomTab::from_key(&tab))
            .unwrap_or_default();
        return BottomDock::restored(open == "true", active);
    }
    let terminal_was_open = storage
        .get_string(TERMINAL_PANEL_VISIBLE_KEY)
        .is_some_and(|v| v == "true");
    let build_was_open = storage.get_string(BUILD_PANEL_VISIBLE_KEY).is_some_and(|v| v == "true");
    let active = if terminal_was_open {
        BottomTab::Terminal
    } else {
        BottomTab::Build
    };
    BottomDock::restored(terminal_was_open || build_was_open, active)
}
