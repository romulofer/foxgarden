//! Every icon glyph the UI draws, in one place.
//!
//! These used to be emoji (`📁`, `☕`, `🔷`, …), which reads fine on a
//! machine that happens to have a colour emoji font installed and renders
//! as a row of empty boxes — file names, tabs, the whole project tree —
//! on one that doesn't. That isn't hypothetical: a clean environment
//! (verified in a bare X server this session) shows tofu for every one of
//! them, because egui's own bundled fonts cover only a small emoji subset
//! and nothing else in the chain covered the rest.
//!
//! The glyphs here come from `SymbolsNerdFontMono`, which this app already
//! embeds (`style::fonts`) for the terminal panel's sake — so they ship
//! with the binary and look identical everywhere, with no dependency on
//! what the host has installed. Codepoints are from the Nerd Fonts cheat
//! sheet and were each verified present in the embedded font file.

/// A directory in the project tree, closed and open.
pub const FOLDER: char = '\u{f07b}';
pub const FOLDER_OPEN: char = '\u{f07c}';

/// A file no extension gave an icon to. Per-language icons are contributed
/// (`Contributions::file_icons`).
pub const FILE: char = '\u{f15b}';

/// Side-panel toolbar actions.
pub const OPEN_FOLDER: char = '\u{f07c}';
pub const NEW_FILE: char = '\u{f0214}';
pub const TERMINAL: char = '\u{f120}';
/// Selects the open file in the tree, as IntelliJ's target button does.
pub const LOCATE_FILE: char = '\u{f01a4}';

/// A read-only tab, and the dot marking one with unsaved changes.
pub const LOCK: char = '\u{f023}';
pub const UNSAVED: char = '\u{f111}';
pub const ADD: char = '\u{f067}';
/// A tab's close button, and any small remove/cancel button.
pub const CLOSE: char = '\u{f00d}';
/// A small confirm button (the tree's inline rename).
pub const CHECK: char = '\u{f00c}';

/// Beside the menus: run, debug and stop the project.
pub const RUN: char = '\u{f04b}';
pub const DEBUG: char = '\u{f188}';
pub const STOP: char = '\u{f04d}';

/// The find bar's options and match navigation (codicons).
pub const CASE_SENSITIVE: char = '\u{eab1}';
pub const WHOLE_WORD: char = '\u{eb7e}';
pub const ARROW_UP: char = '\u{eaa1}';
pub const ARROW_DOWN: char = '\u{ea9a}';
pub const REGEX: char = '\u{eb38}';
/// The find bar's replace row: the toggle that shows it (collapsed and
/// expanded) and its two buttons.
pub const CHEVRON_RIGHT: char = '\u{eab6}';
pub const CHEVRON_DOWN: char = '\u{eab4}';
pub const REPLACE: char = '\u{eb3d}';
pub const REPLACE_ALL: char = '\u{eb3c}';

/// What a row of the completion popup is (codicons, as VS Code has them).
pub const METHOD: char = '\u{ea8c}';
pub const FIELD: char = '\u{eb5f}';
pub const TYPE: char = '\u{eb5b}';
pub const PACKAGE: char = '\u{eb29}';
pub const KEYWORD: char = '\u{eb62}';
pub const SNIPPET: char = '\u{eb66}';
pub const PROPERTY: char = '\u{eb65}';
pub const ANNOTATION: char = '\u{eb26}';
pub const VARIABLE: char = '\u{ea88}';
pub const WORD: char = '\u{ea93}';

/// Status bar: the button for the bottom panel, while it is shown and hidden.
pub const BOTTOM_PANEL: char = '\u{ebf2}';
pub const BOTTOM_PANEL_HIDDEN: char = '\u{ec01}';

/// Status-bar diagnostics counters.
pub const ERROR: char = '\u{f057}';
pub const INFO: char = '\u{f05a}';
pub const WARNING: char = '\u{f071}';

/// The icon for `path`: the one its language's extension contributed, else
/// the generic file glyph.
pub fn for_file(path: &std::path::Path) -> char {
    syntax::file_icon(path).unwrap_or(FILE)
}

#[cfg(test)]
#[path = "icons_test.rs"]
mod icons_test;
