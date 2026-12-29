//! The bottom dock: one docked strip along the bottom edge with a tab per
//! bottom panel (Terminal, Build Output, Profiler), replacing the three
//! independent `*_panel_visible` booleans those panels each used to carry
//! (the "Tab-controlled bottom panels" request).
//!
//! The old shape let all three stack on top of each other — three separate
//! `egui::Panel::bottom`s, three separate View-menu checkboxes, three
//! separate shortcuts — so a running build plus an open terminal ate two
//! thirds of the window between them and neither could be reached without
//! hunting for its own toggle. One dock with a tab strip is the same
//! interaction the file tab bar (`panels::tabs`) already uses: clicking
//! `Terminal` shows the terminal *instead of* the build output, not
//! alongside it.
//!
//! This module owns only the strip and the "which tab, open or closed"
//! state; each tab's content stays in its own module (`terminal_panel`,
//! `build_panel`, `profiler_panel`), which is why the dock hands back a
//! plain `BottomTab` rather than trying to render any of them itself — the
//! three take wildly different borrows off `FoxGardenApp` (a `&mut
//! EditorState` plus live ptys, a `&mut BuildState`, a `&ProfilerState`
//! plus `&mut FlameGraphState`), and threading all of that through one
//! closure here would couple the strip to every panel it hosts.

use fg_i18n::t;

use crate::panels::command_palette::Command;
use crate::style::fonts::{DEFAULT_FONT_SIZE, EditorFont, FONT_SIZE_RANGE};

/// Which panel the dock is showing. `Terminal` is the default because it's
/// the one with a keyboard shortcut of its own (`Ctrl+\``) and so the one a
/// first-ever open is most likely to have meant.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum BottomTab {
    #[default]
    Terminal,
    Build,
    Profiler,
    /// Find in files (Ctrl+Shift+F, `search_panel`).
    Search,
    /// Every known error and warning of the project (Ctrl+Shift+M, `problems`).
    Problems,
}

impl BottomTab {
    /// Left-to-right strip order. Terminal first for the same reason it's
    /// the default; Profiler last, since it's the only one that can't be
    /// reached from the keyboard at all.
    pub const ALL: [Self; 5] = [Self::Terminal, Self::Build, Self::Problems, Self::Search, Self::Profiler];

    /// The tab's own strip label (localized — see `fg_i18n::catalog::Dock`).
    pub fn label(self) -> &'static str {
        match self {
            Self::Terminal => t().dock.terminal,
            Self::Build => t().dock.build,
            Self::Profiler => t().dock.profiler,
            Self::Search => t().dock.search,
            Self::Problems => t().dock.problems,
        }
    }

    /// The token `persist_settings` writes and `restore_settings` reads
    /// back. Spelled out rather than persisted as an index, so reordering
    /// `ALL` (or adding a fourth tab in the middle of it) can't silently
    /// reinterpret an existing user's saved choice as a different panel.
    pub fn key(self) -> &'static str {
        match self {
            Self::Terminal => "terminal",
            Self::Build => "build",
            Self::Profiler => "profiler",
            Self::Search => "search",
            Self::Problems => "problems",
        }
    }

    /// Inverse of [`BottomTab::key`]; `None` for anything unrecognized (a
    /// hand-edited or future-version settings file), which the caller then
    /// treats as "no saved choice" rather than as an error.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|tab| tab.key() == key)
    }
}

/// Whether the dock is open at all, and which tab it's showing. The two are
/// kept separate — rather than a single `Option<BottomTab>` — so closing
/// and reopening the dock lands back on the tab it was last showing instead
/// of resetting to the default every time.
#[derive(Clone, Copy, Debug)]
pub struct BottomDock {
    open: bool,
    active: BottomTab,
    /// What its tabs are written in, apart from the editor's own font
    /// (Settings > Font…).
    pub font: EditorFont,
    pub font_size: f32,
}

impl Default for BottomDock {
    fn default() -> Self {
        Self::restored(false, BottomTab::default())
    }
}

impl BottomDock {
    /// Rebuilds the dock from persisted settings (`app::restore_settings`).
    pub fn restored(open: bool, active: BottomTab) -> Self {
        Self { open, active, font: EditorFont::default(), font_size: DEFAULT_FONT_SIZE }
    }

    /// The dock with the font a session kept, `size` brought within what may
    /// be chosen.
    pub fn with_font(self, font: EditorFont, size: f32) -> Self {
        Self { font, font_size: size.clamp(*FONT_SIZE_RANGE.start(), *FONT_SIZE_RANGE.end()), ..self }
    }

    /// Whether the pointer is over the dock, and over nothing that lies on it.
    pub fn is_pointed_at(self, ctx: &egui::Context) -> bool {
        let Some(pointer) = ctx.pointer_hover_pos().filter(|_| self.open) else { return false };
        egui::containers::panel::PanelState::load(ctx, id()).is_some_and(|state| state.outer_rect.contains(pointer))
            && ctx.layer_id_at(pointer).is_none_or(|layer| layer.order == egui::Order::Background)
    }

    pub fn is_open(self) -> bool {
        self.open
    }

    pub fn active(self) -> BottomTab {
        self.active
    }

    /// Whether `tab`'s content is on screen right now — i.e. the dock is
    /// open *and* this is the tab it's showing. Every caller that used to
    /// read a `*_panel_visible` flag wants this one, not `is_open`.
    pub fn shows(self, tab: BottomTab) -> bool {
        self.open && self.active == tab
    }

    /// Shows `tab`, opening the dock if it was closed. Used by everything
    /// that has a *reason* to surface a specific panel (Run > Build
    /// starting a build, a profile capture landing), where the panel
    /// appearing is the point and toggling it off would be wrong.
    pub fn open_tab(&mut self, tab: BottomTab) {
        self.open = true;
        self.active = tab;
    }

    /// The menu-checkbox / shortcut gesture: showing `tab` already means
    /// close the dock; anything else (closed, or open on a different tab)
    /// means show `tab`. The middle case is the one the old three-booleans
    /// shape couldn't express — with a build panel open, `Ctrl+\`` now
    /// switches to the terminal rather than stacking a second panel under
    /// it.
    pub fn toggle(&mut self, tab: BottomTab) {
        if self.shows(tab) {
            self.open = false;
        } else {
            self.open_tab(tab);
        }
    }

    /// Hides the dock, or shows it again on the tab it was closed on.
    pub fn toggle_open(&mut self) {
        self.open = !self.open;
    }

    pub fn close(&mut self) {
        self.open = false;
    }
}

fn id() -> egui::Id {
    egui::Id::new("bottom_dock")
}

/// The lowest the dock can be dragged: its strip and a few rows.
const MIN_HEIGHT: f32 = 100.0;

/// What stays of the editor above a dock dragged all the way up.
const MIN_HEIGHT_ABOVE: f32 = 100.0;

/// The dock's place along the bottom edge of `ui`, as high as it was dragged.
pub fn panel(ui: &egui::Ui) -> egui::Panel {
    let max_height = (ui.available_height() - MIN_HEIGHT_ABOVE).max(MIN_HEIGHT);
    egui::Panel::bottom(id()).resizable(true).default_size(240.0).size_range(MIN_HEIGHT..=max_height)
}

/// Draws a tab's content below the strip, its monospace text in the dock's font:
/// buttons and fields stay the interface's, as the strip is. It takes all of
/// the room there and no more, whatever it holds: a panel is as high as its
/// content, so a short log let go of the height the dock was dragged to.
pub fn show_content<R>(ui: &mut egui::Ui, dock: BottomDock, add_content: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let area = ui.available_rect_before_wrap();
    let mut content = ui.new_child(egui::UiBuilder::new().max_rect(area));
    let font = egui::FontId::new(dock.font_size, dock.font.family());
    content.style_mut().text_styles.insert(egui::TextStyle::Monospace, font);
    let answer = add_content(&mut content);
    ui.advance_cursor_after_rect(area);
    answer
}

/// How high each row of a list in the dock is: its text, or a small button of
/// the interface's beside it.
pub fn row_height(ui: &egui::Ui) -> f32 {
    ui.text_style_height(&egui::TextStyle::Monospace).max(ui.text_style_height(&egui::TextStyle::Body))
}

/// Draws the strip itself at the top of the dock's panel and applies any
/// click to `dock`. Returns the tab to render underneath — which is just
/// `dock.active()` *after* this frame's own click, so clicking a tab swaps
/// the content in the same frame rather than a frame later.
pub fn show_tabs(ui: &mut egui::Ui, dock: &mut BottomDock) -> BottomTab {
    ui.horizontal(|ui| {
        for tab in BottomTab::ALL {
            if ui.selectable_label(dock.active() == tab, tab.label()).clicked() {
                dock.open_tab(tab);
            }
        }
        // Right-aligned, mirroring the file tab strip's own close affordance:
        // the dock's tabs switch between panels, so the only way to get the
        // whole strip off screen from here is a separate control.
        //
        // `allocate_ui_with_layout` with an explicit one-row height, not a
        // bare `with_layout`: a nested layout inside `horizontal` inherits
        // the *panel's* full remaining height, which silently stretches this
        // strip over the whole dock and leaves the panel below it a single
        // row. That cost a real crash when it first shipped — the terminal
        // was resized to a 1-row grid and `vt100` panicked parsing a
        // double-width glyph into it — so the height is pinned here rather
        // than inferred.
        let row_height = ui.spacing().interact_size.y;
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), row_height),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                let close = egui::RichText::new(crate::style::icons::CLOSE.to_string())
                    .small()
                    .weak();
                if ui.button(close).on_hover_text(crate::keymap::hint(t().dock.hide, Command::ToggleBottomPanel)).clicked() {
                    dock.close();
                }
            },
        );
    });
    ui.separator();
    dock.active()
}

#[cfg(test)]
#[path = "bottom_dock_test.rs"]
mod bottom_dock_test;
