use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use fg_extension::Registry;

use crate::breakpoints::{Breakpoints, ClosedBreakpoints};
use crate::document::{Document, OpenDocumentError};
use crate::project::Project;

/// Cap on `closed_tabs`: it exists only so `Ctrl+Shift+T` can walk
/// backwards through recently closed tabs, not as a full undo history, so
/// unbounded growth buys nothing — each entry holds a full `Document`
/// (its entire `Rope` buffer) that would otherwise sit in memory for the
/// life of the process every time a tab is closed.
const MAX_CLOSED_TABS: usize = 20;

/// One terminal session in the terminal panel. Deliberately **not** part of `open_tabs`/`active_tab` at all:
/// The terminal lives in its own dockable bottom panel (the
/// VSCode shape), not the file tab strip, so a session never shares a
/// namespace or an index with a file tab.
///
/// Just a title plus a blink-timing anchor — the real child process,
/// writer, and `vt100::Parser` all live on the app-side `PtySession`
/// (`crates/app/src/pty_session.rs`, index-aligned with `terminal_tabs`, the
/// same "index-aligned side vec, not on `EditorState`" shape `parsers`
/// already uses for `open_tabs`), since a live process and its background
/// reader thread can't be headless-testable the way `fg-core` needs to stay.
#[derive(Debug, Clone, PartialEq)]
pub struct TerminalTab {
    pub title: String,
    /// Mirrors `text_area::shell::ShellState::last_interaction` — the
    /// timestamp `terminal_widget::show`'s own cursor-blink cycle is
    /// anchored to, reset whenever the session receives keyboard input, so
    /// the terminal's cursor blinks on the same cadence the editor's own
    /// caret does rather than a second, independently-phased timer.
    pub last_interaction: f64,
}

/// A two-pane editor split (`PLAN.md` Track 11: split-in-two before any
/// multi-window work). Both panes draw
/// from the shared `EditorState::open_tabs` pool, so the app-side `parsers`
/// stay index-aligned for whichever pane renders a given tab.
#[derive(Debug, Clone, PartialEq)]
pub struct Split {
    /// Each pane's own active tab, as an index into `open_tabs`: `[left,
    /// right]`. Either can be `None` (that pane showing no tab). Private so
    /// the "`active_tab` mirrors `active[focused]`" invariant can only be
    /// changed through `EditorState`'s own methods.
    active: [Option<usize>; 2],
    /// Which pane (`0` left, `1` right) is focused. `EditorState::active_tab`
    /// is always kept identical to `active[focused]`, so every existing
    /// `active_tab` reader keeps acting on whatever pane the user is in.
    focused: usize,
}

/// The tabs that have a window of their own: no pane of the main window shows
/// one, and `active_tab` is one of them while its window is used. Private, as
/// only `EditorState`'s methods keep that so.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OwnWindows {
    /// As indices into `open_tabs`.
    tabs: Vec<usize>,
    /// What the unsplit main window shows while another one is used.
    main_tab: Option<usize>,
}

#[derive(Default)]
pub struct EditorState {
    /// Every language this build can recognize, as contributed by the
    /// registered extensions (`PLAN.md` Track 24 Phase 2).
    ///
    /// Held here rather than passed to each `open_tab` call because the
    /// set of languages is a property of the running editor, not of one
    /// file being opened — and because `open_tab` has 17 call sites that
    /// have no business knowing about the registry.
    ///
    /// **`Default` leaves this empty, which means no file is recognized.**
    /// That is deliberate: `fg-core` must not depend on the crate that
    /// knows what Java is, so it cannot default to the shipped languages
    /// even though they exist. Whoever builds the real editor installs
    /// them (`EditorState::with_languages`); a test that does not care
    /// gets documents with `language: None`, which is a state the editor
    /// already handles everywhere, since any unrecognized file has always
    /// produced it.
    pub languages: Registry,
    pub project: Option<Project>,
    pub open_tabs: Vec<Document>,
    /// The focused pane's active tab, as an index into `open_tabs`. Kept as
    /// a plain field (not a per-pane vec) so every existing reader is
    /// unchanged: when the editor is split, this always mirrors the focused
    /// pane's own active tab (`Split::active[focused]`); when it isn't, it's
    /// simply the single pane's active tab, exactly as before.
    pub active_tab: Option<usize>,
    /// The editor split (`Track 11`). `None` is single-pane — every
    /// `active_tab` read then behaves exactly as it always has. `Some`
    /// splits the editor area into two side-by-side panes over the same
    /// `open_tabs` pool; the side panel and terminal stay shared chrome
    /// (a non-goal), so only the editor's own focus is per-pane.
    /// Public only so the pub `EditorState` stays constructible by struct
    /// literal across crates (its tests do `EditorState { .., ..default() }`);
    /// `Split`'s own fields are private, so the mirror invariant can still
    /// only be touched through this type's methods — prefer `is_split`/
    /// `split_editor`/`focus_pane`/`unsplit` over reading it directly.
    pub split: Option<Split>,
    /// The tabs in a window of their own (`windows`, `move_to_window`).
    pub own_windows: OwnWindows,
    /// Recently closed tabs, most-recently-closed last. `close_tab` pushes
    /// onto this (capped at `MAX_CLOSED_TABS`, dropping the oldest);
    /// `reopen_last_closed_tab` pops off it.
    pub closed_tabs: Vec<Document>,
    /// The breakpoints of files that have no tab, of any project; an open
    /// one's are its `Document::breakpoints`. No file is in both.
    pub closed_breakpoints: BTreeMap<PathBuf, ClosedBreakpoints>,
    /// The expressions the debugger shows the value of at every pause, by
    /// project root.
    pub watches: BTreeMap<PathBuf, Vec<String>>,
    /// The exceptions the debugger pauses on, by the id of its adapter; one that
    /// is not here pauses on those it does by default.
    pub exception_filters: BTreeMap<String, Vec<String>>,
    /// The classes of exceptions it is to pause on alone, by the id of its
    /// adapter, then by project root. All those of the kinds chosen where there
    /// are none.
    pub exception_classes: BTreeMap<String, BTreeMap<PathBuf, Vec<String>>>,
    /// The name of the run configuration a plain Run or Debug takes, by project
    /// root (`chosen_run_config`).
    pub chosen_run_configs: BTreeMap<PathBuf, String>,
    /// The terminal panel's own sessions — entirely independent of
    /// `open_tabs`/`active_tab` (see `TerminalTab`'s own doc comment).
    pub terminal_tabs: Vec<TerminalTab>,
    /// Which `terminal_tabs` entry the panel's own small tab strip has
    /// focused, if any.
    pub active_terminal: Option<usize>,
}

impl EditorState {
    pub fn new() -> Self {
        Self::default()
    }

    /// An editor that recognizes the languages in `languages`.
    ///
    /// The real entry point for anything that opens actual files —
    /// `new`/`default` recognize nothing at all, for the reason the
    /// `languages` field documents.
    pub fn with_languages(languages: Registry) -> Self {
        Self {
            languages,
            ..Self::default()
        }
    }

    pub fn open_project(&mut self, root: PathBuf) -> std::io::Result<()> {
        self.project = Some(Project::open(root)?);
        // Reopening a tab closed in a project you've since navigated away
        // from would be a confusing "resurrection", not a useful undo.
        self.closed_tabs.clear();
        // Nobody was watching these files until now.
        let root = self.project.as_ref().map(|project| project.root.clone()).unwrap_or_default();
        let closed: Vec<PathBuf> = self.closed_breakpoints.keys().filter(|path| path.starts_with(&root)).cloned().collect();
        for path in closed {
            if let Ok(text) = crate::read_text(&path) {
                self.follow_closed_file(&path, &text);
            }
        }
        Ok(())
    }

    /// Swaps in a freshly-walked tree for the project that's already open,
    /// without the rest of `open_project`'s semantics (clearing reopenable
    /// closed tabs, in particular — a file appearing on disk is not the
    /// user navigating to a different project). A no-op if `refreshed`
    /// isn't the currently-open project's own root, which is what makes a
    /// slow background walk safe: the user may have opened a different
    /// project while it was running, and its result must not clobber that.
    pub fn refresh_project_tree(&mut self, refreshed: Project) {
        if self.project.as_ref().is_some_and(|open| open.root == refreshed.root) {
            self.project = Some(refreshed);
        }
    }

    pub fn find_tab(&self, path: &Path) -> Option<usize> {
        self.open_tabs.iter().position(|doc| doc.path() == path)
    }

    /// Sets the *focused* pane's active tab, keeping `active_tab` and (when
    /// split) `Split::active[focused]` in lockstep — the one place either is
    /// written, so the "`active_tab` mirrors the focused pane" invariant
    /// can't drift.
    fn set_focused_active(&mut self, tab: Option<usize>) {
        if tab.is_some_and(|tab| self.has_own_window(tab)) {
            self.own_windows.main_tab = self.pane_active(self.focused_pane());
            self.active_tab = tab;
            return;
        }
        self.active_tab = tab;
        if let Some(split) = &mut self.split {
            split.active[split.focused] = tab;
        }
    }

    /// Whether the editor is currently split into two panes.
    pub fn is_split(&self) -> bool {
        self.split.is_some()
    }

    /// The focused pane's index (`0` left, `1` right); always `0` when not split.
    pub fn focused_pane(&self) -> usize {
        self.split.as_ref().map_or(0, |split| split.focused)
    }

    /// The active-tab index (into `open_tabs`) for pane `pane`. Pane `0` is
    /// the only pane when unsplit and returns `active_tab`; pane `1` exists
    /// only while split.
    pub fn pane_active(&self, pane: usize) -> Option<usize> {
        match &self.split {
            Some(split) => split.active.get(pane).copied().flatten(),
            None if pane != 0 => None,
            None if self.is_window_used() => self.own_windows.main_tab,
            None => self.active_tab,
        }
    }

    /// The tabs that have a window of their own.
    pub fn windows(&self) -> &[usize] {
        &self.own_windows.tabs
    }

    pub fn has_own_window(&self, tab: usize) -> bool {
        self.own_windows.tabs.contains(&tab)
    }

    /// Whether the user is in one of those windows, not in the main one.
    pub fn is_window_used(&self) -> bool {
        self.active_tab.is_some_and(|tab| self.has_own_window(tab))
    }

    /// Every tab on screen, in the main window or in one of its own.
    pub fn shown_tabs(&self) -> impl Iterator<Item = usize> + use<> {
        let panes = [self.pane_active(0), self.pane_active(1)];
        panes.into_iter().flatten().chain(self.own_windows.tabs.clone())
    }

    /// The user is in the main window again.
    pub fn focus_main_window(&mut self) {
        if self.is_window_used() {
            self.active_tab = self.pane_active(self.focused_pane());
        }
    }

    /// Gives the tab at `index` a window of its own, which is then the one used.
    /// The panes that showed it go to a neighbor.
    pub fn move_to_window(&mut self, index: usize) {
        if index >= self.open_tabs.len() || self.has_own_window(index) {
            return;
        }
        let mut main = self.pane_active(self.focused_pane());
        self.own_windows.tabs.push(index);
        let neighbor = self.main_neighbor(index);
        let go_on = |active: &mut Option<usize>| {
            if *active == Some(index) {
                *active = neighbor;
            }
        };
        go_on(&mut main);
        if let Some(split) = &mut self.split {
            split.active.iter_mut().for_each(go_on);
        }
        self.own_windows.main_tab = main;
        self.active_tab = Some(index);
    }

    /// Takes the tab at `index` back into the main window, which shows it.
    pub fn move_to_main_window(&mut self, index: usize) {
        if self.has_own_window(index) {
            self.focus_main_window();
            self.own_windows.tabs.retain(|tab| *tab != index);
            self.set_focused_active(Some(index));
        }
    }

    /// What a pane shows once the tab that was at `index` is no longer its own:
    /// the next one of the main window's, else the last before it.
    fn main_neighbor(&self, index: usize) -> Option<usize> {
        let is_main = |tab: &usize| !self.has_own_window(*tab);
        let len = self.open_tabs.len();
        (index.min(len)..len).find(is_main).or_else(|| (0..index.min(len)).rev().find(is_main))
    }

    /// Splits the editor in two: the new right pane opens on the same tab the
    /// current pane shows, and takes focus (matching how every editor's own
    /// "Split Right" lands the cursor in the new pane). A no-op if already
    /// split.
    pub fn split_editor(&mut self) {
        if self.split.is_none() {
            let shown = self.pane_active(0);
            self.split = Some(Split { active: [shown, shown], focused: 1 });
        }
    }

    /// Collapses back to a single pane, keeping the focused pane's active tab
    /// as the surviving one (`active_tab` already mirrors it). A no-op when
    /// not split.
    pub fn unsplit(&mut self) {
        self.own_windows.main_tab = self.pane_active(self.focused_pane());
        self.split = None;
    }

    /// Focuses pane `pane` (`0` or `1`), making its active tab the app-wide
    /// `active_tab`. A no-op when not split or `pane` is out of range.
    pub fn focus_pane(&mut self, pane: usize) {
        if let Some(split) = &mut self.split
            && pane < split.active.len()
        {
            split.focused = pane;
            self.active_tab = split.active[pane];
        }
    }

    /// Opens `path` in a new tab, or focuses its existing tab if already open.
    /// Either way it becomes the *focused pane's* active tab.
    pub fn open_tab(&mut self, path: PathBuf) -> Result<usize, OpenDocumentError> {
        if let Some(index) = self.find_tab(&path) {
            self.set_focused_active(Some(index));
            return Ok(index);
        }

        let mut document = Document::open(path, &self.languages)?;
        document.project_root = self.project.as_ref().map(|project| project.root.clone());
        self.give_back_breakpoints(&mut document);
        self.open_tabs.push(document);
        let index = self.open_tabs.len() - 1;
        self.set_focused_active(Some(index));
        Ok(index)
    }

    /// Every file's breakpoints a debugger should know of: each open tab's, none
    /// included, and those of the project's closed files.
    pub fn breakpoints(&self) -> impl Iterator<Item = (&Path, &Breakpoints)> + Clone {
        let root = self.project.as_ref().map(|project| project.root.as_path());
        let open = self.open_tabs.iter().map(|doc| (doc.path.as_path(), &doc.breakpoints));
        let closed = self.closed_breakpoints.iter().map(|(path, breakpoints)| (path.as_path(), breakpoints.current()));
        open.chain(closed.filter(move |(path, _)| root.is_some_and(|root| path.starts_with(root))))
    }

    /// Hands `document`, about to get a tab, the breakpoints its file has.
    fn give_back_breakpoints(&mut self, document: &mut Document) {
        let closed = self.closed_breakpoints.remove(&document.path);
        document.breakpoints = closed.map(|closed| closed.within(&document.buffer.to_string())).unwrap_or_default();
    }

    /// Finds a closed file's breakpoints again after it changed on disk, where
    /// it now holds `text`. Not to be called for one that cannot be read: it
    /// may come back, and its breakpoints stay where they were.
    pub fn follow_closed_file(&mut self, path: &Path, text: &str) {
        if let Some(closed) = self.closed_breakpoints.get_mut(path) {
            closed.follow(text);
        }
    }

    /// Takes the breakpoints of the closed files at or under `old` to `new`,
    /// where they were moved, or drops them with `None`: they were deleted.
    pub fn move_closed_breakpoints(&mut self, old: &Path, new: Option<&Path>) {
        let under: Vec<PathBuf> = self.closed_breakpoints.keys().filter(|path| path.starts_with(old)).cloned().collect();
        for path in under {
            let breakpoints = self.closed_breakpoints.remove(&path);
            if let (Some(new), Some(breakpoints), Ok(suffix)) = (new, breakpoints, path.strip_prefix(old)) {
                // Joining an empty suffix would add a trailing separator.
                let moved = if suffix.as_os_str().is_empty() { new.to_path_buf() } else { new.join(suffix) };
                self.closed_breakpoints.insert(moved, breakpoints);
            }
        }
    }

    /// The tabs in the main window's tab bar, in its order.
    pub fn main_tabs(&self) -> Vec<usize> {
        (0..self.open_tabs.len()).filter(|tab| !self.has_own_window(*tab)).collect()
    }

    pub fn focus_tab(&mut self, index: usize) {
        if index < self.open_tabs.len() {
            self.set_focused_active(Some(index));
        }
    }

    /// Whether the tab at `index` was opened in a project other than the one
    /// open now. One opened with no project belongs to none.
    pub fn is_tab_of_another_project(&self, index: usize) -> bool {
        self.is_of_another_project(&self.open_tabs[index])
    }

    fn is_of_another_project(&self, document: &Document) -> bool {
        let root = self.project.as_ref().map(|project| &project.root);
        document.project_root.is_some() && document.project_root.as_ref() != root
    }

    /// Removes the tab at `index`, pushing it onto `closed_tabs` (so
    /// `reopen_last_closed_tab` can restore it later) unless it is another
    /// project's, and moves each pane's
    /// active tab to a sensible neighbor if the closed tab was its active
    /// one. Every pane's index (not just the focused one's) is adjusted for
    /// the removed slot, since `open_tabs` is a shared pool: a tab the
    /// *other* pane was showing must still point at the right document, or
    /// go to a neighbor if it was the one closed.
    pub fn close_tab(&mut self, index: usize) {
        let document = self.open_tabs.remove(index);
        // Read before anything moves: `None` where the main window is used.
        let used_window = self.active_tab.filter(|tab| self.has_own_window(*tab));
        let main = self.pane_active(self.focused_pane());

        self.own_windows.tabs.retain(|tab| *tab != index);
        let shift = |tab: usize| if tab > index { tab - 1 } else { tab };
        self.own_windows.tabs.iter_mut().for_each(|tab| *tab = shift(*tab));
        let neighbor = self.main_neighbor(index);
        let after = |active: Option<usize>| if active == Some(index) { neighbor } else { active.map(shift) };
        if let Some(split) = &mut self.split {
            split.active = split.active.map(after);
        }
        self.own_windows.main_tab = after(main);
        // A window goes with its tab, and the main one is used again.
        self.active_tab = match used_window {
            Some(tab) if tab != index => Some(shift(tab)),
            _ => self.own_windows.main_tab,
        };

        if !document.breakpoints.is_empty() {
            let mut closed = ClosedBreakpoints::new(document.breakpoints.clone(), &document.buffer.to_string());
            if document.is_dirty() {
                // The edits went with the tab.
                closed.follow(&document.saved_buffer.to_string());
            }
            self.closed_breakpoints.insert(document.path.clone(), closed);
        }
        if self.is_of_another_project(&document) {
            // Not to come back in this one, as in `open_project`.
            return;
        }
        self.closed_tabs.push(document);
        if self.closed_tabs.len() > MAX_CLOSED_TABS {
            self.closed_tabs.remove(0); // drop the oldest
        }
    }

    /// Pops the most recently closed tab back onto `open_tabs` and focuses
    /// it. If a tab for that path is already open (e.g. the user reopened it
    /// manually since closing it), just focuses that tab instead of creating
    /// a duplicate. Returns the newly active tab's index, or `None` if
    /// there's nothing left to reopen.
    pub fn reopen_last_closed_tab(&mut self) -> Option<usize> {
        let mut document = self.closed_tabs.pop()?;

        if let Some(index) = self.find_tab(document.path()) {
            self.set_focused_active(Some(index));
            return Some(index);
        }

        self.give_back_breakpoints(&mut document);
        self.open_tabs.push(document);
        let index = self.open_tabs.len() - 1;
        self.set_focused_active(Some(index));
        Some(index)
    }

    /// Pushes a new terminal session and focuses it in the panel's own tab
    /// strip. Returns its `terminal_tabs` index. The caller (`app.rs`'s own
    /// `new_terminal_session`) is responsible for spawning the matching
    /// `PtySession` and keeping the two index-aligned.
    pub fn new_terminal_tab(&mut self) -> usize {
        let index = self.terminal_tabs.len();
        self.terminal_tabs.push(TerminalTab {
            title: format!("Terminal {}", index + 1),
            last_interaction: 0.0,
        });
        self.active_terminal = Some(index);
        index
    }

    /// Removes the terminal session at `index` and moves `active_terminal`
    /// to a sensible neighbor if it was active — same "next, or the
    /// previous one if it was last" shape `close_tab` already uses for file
    /// tabs. Still a no-op beyond that for now: no process to kill until
    /// Phase 6 wires one up. Never touches `closed_tabs`: a closed terminal
    /// session has nothing meaningful to reopen (a
    /// non-goal).
    pub fn close_terminal_tab(&mut self, index: usize) {
        self.terminal_tabs.remove(index);

        self.active_terminal = match self.active_terminal {
            None => None,
            Some(_) if self.terminal_tabs.is_empty() => None,
            Some(active) if active == index => Some(index.min(self.terminal_tabs.len() - 1)),
            Some(active) if active > index => Some(active - 1),
            Some(active) => Some(active),
        };
    }
}

#[cfg(test)]
#[path = "editor_state_test.rs"]
mod editor_state_test;
