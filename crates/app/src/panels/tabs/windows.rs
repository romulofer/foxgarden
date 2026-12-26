//! Tabs in a window of their own: what such a window is, which window is used,
//! and what is typed in one that the whole app answers.

use std::path::Path;
use std::sync::{Arc, OnceLock};

use egui::{Event, ViewportBuilder, ViewportClass, ViewportId};
use fg_core::EditorState;
use fg_i18n::t;

use crate::keymap;
use crate::style::icons;
use crate::widgets::editor;

/// What the windows of the last frame leave to the app, which only looks at the
/// main one's input.
#[derive(Default)]
pub struct EditorWindows {
    /// The presses of the app's own keys, to be answered as if the main window
    /// had them.
    keys: Vec<Event>,
    /// How far the wheel zoomed, as `InputState::zoom_delta`.
    zoom: Option<f32>,
    /// Whether anything was done in one.
    is_active: bool,
    /// The one of the app's windows that had the keyboard.
    focused: Option<ViewportId>,
    /// The one that should.
    used: Option<ViewportId>,
}

impl EditorWindows {
    /// Hands the app's own keys pressed in a window to the main one's input.
    /// Tells whether there were any.
    pub fn take_keys(&mut self, ctx: &egui::Context) -> bool {
        if self.keys.is_empty() {
            return false;
        }
        // A terminal there would take them for its own.
        ctx.memory_mut(|memory| {
            if let Some(id) = memory.focused() {
                memory.surrender_focus(id);
            }
        });
        ctx.input_mut(|input| input.events.append(&mut self.keys));
        true
    }

    /// How far the wheel zoomed in one, and whether anything was done there.
    pub fn take_activity(&mut self) -> (f32, bool) {
        (self.zoom.take().unwrap_or(1.0), std::mem::take(&mut self.is_active))
    }

    /// Has the tab used that is in the window the user went to. Tells whether
    /// that was the main one.
    pub fn follow_focus(&mut self, ctx: &egui::Context, state: &mut EditorState) -> bool {
        let focused = ctx.input(|input| {
            input.raw.viewports.iter().find(|(_, info)| info.focused == Some(true)).map(|(id, _)| *id)
        });
        if focused.is_none() || focused == self.focused {
            return false;
        }
        self.focused = focused;
        match state.windows().iter().find(|tab| focused == Some(id_of(&state.open_tabs[**tab].path))) {
            Some(tab) => state.focus_tab(*tab),
            None => state.focus_main_window(),
        }
        self.used = Some(used_window(state));
        focused == Some(ViewportId::ROOT)
    }

    /// Gives the keyboard to the window of the tab that is used now, where
    /// something other than the user's own going there changed it.
    pub fn follow_state(&mut self, ctx: &egui::Context, state: &EditorState) {
        let used = used_window(state);
        // Not taken from another program.
        if self.used.replace(used).is_some_and(|before| before != used)
            && self.focused.is_some_and(|focused| focused != used)
        {
            ctx.send_viewport_cmd_to(used, egui::ViewportCommand::Focus);
        }
    }

    /// Shows the window of the tab at `tab`, with `content` in it. Tells what
    /// became of it.
    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        state: &mut EditorState,
        tab: usize,
        mut content: impl FnMut(&mut egui::Ui, &mut EditorState),
    ) -> WindowOutcome {
        let doc = &state.open_tabs[tab];
        let path = doc.path.clone();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let unsaved = if doc.is_dirty() { "• " } else { "" };
        let builder = ViewportBuilder::default()
            .with_title(format!("{unsaved}{name} — FoxGarden"))
            .with_inner_size([900.0, 700.0])
            .with_icon(icon());
        ctx.show_viewport_immediate(id_of(&path), builder, |ui, class| {
            let mut outcome = WindowOutcome::default();
            let is_own = class == ViewportClass::Immediate;
            if is_own {
                self.take_input(ui.ctx());
                outcome.is_closed = ui.input(|input| input.viewport().close_requested());
            }
            let mut show = |ui: &mut egui::Ui| {
                outcome.is_closed |= header(ui, &path);
                let rect = ui.max_rect();
                outcome.is_pressed = pressed_in(ui, rect);
                content(ui, state);
            };
            if is_own {
                egui::CentralPanel::default().show(ui, show);
            } else {
                show(ui);
            }
            outcome
        })
    }

    /// Keeps what the main window has to know of this one's input.
    fn take_input(&mut self, ctx: &egui::Context) {
        keymap::drop_typed_letters(ctx);
        let zoom = ctx.input(|input| input.zoom_delta());
        if zoom != 1.0 {
            self.zoom = Some(self.zoom.unwrap_or(1.0) * zoom);
        }
        ctx.input_mut(|input| {
            self.is_active |= !input.events.is_empty();
            let is_the_apps =
                |event: &mut Event| keymap::action_of(event).is_some_and(|action| !action.is_the_editors());
            self.keys.extend(input.events.extract_if(.., is_the_apps));
        });
        if !self.keys.is_empty() || self.is_active {
            // Answered at the start of a frame, which this one is past.
            ctx.request_repaint_of(ViewportId::ROOT);
        }
    }
}

#[derive(Default)]
pub(super) struct WindowOutcome {
    /// Its tab goes back to the main window.
    pub is_closed: bool,
    pub is_pressed: bool,
}

/// Whether a press began inside `rect` this frame. The editor takes the click
/// itself, so there is no response to ask.
pub(super) fn pressed_in(ui: &egui::Ui, rect: egui::Rect) -> bool {
    let pressed = ui.input(|input| input.pointer.any_pressed().then(|| input.pointer.press_origin()).flatten());
    pressed.is_some_and(|pos| rect.contains(pos))
}

/// The line above the text: whose it is, and the way back. Tells whether that
/// was taken.
fn header(ui: &mut egui::Ui, path: &Path) -> bool {
    let row = ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let is_back = ui.small_button(t().tabs.move_to_main_window).clicked();
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let text = format!("{} {}", icons::for_file(path), path.display());
                ui.add(egui::Label::new(egui::RichText::new(text).weak()).truncate());
            });
            is_back
        })
        .inner
    });
    ui.separator();
    row.inner
}

fn used_window(state: &EditorState) -> ViewportId {
    let tab = state.active_tab.filter(|_| state.is_window_used());
    tab.map_or(ViewportId::ROOT, |tab| id_of(&state.open_tabs[tab].path))
}

fn id_of(path: &Path) -> ViewportId {
    ViewportId::from_hash_of(("editor_window", path))
}

fn icon() -> Arc<egui::IconData> {
    static ICON: OnceLock<Arc<egui::IconData>> = OnceLock::new();
    ICON.get_or_init(|| Arc::new(crate::window_icon())).clone()
}

/// Gives the tab at `index` a window of its own, or takes it back.
pub fn toggle_window(ctx: &egui::Context, state: &mut EditorState, index: usize) {
    if state.has_own_window(index) {
        state.move_to_main_window(index);
        return;
    }
    state.move_to_window(index);
    if let Some(doc) = state.open_tabs.get(index) {
        ctx.data_mut(|data| data.insert_temp(new_window_id(&doc.path), true));
    }
}

/// Where to scroll a window shown for the first time: to the caret, which the
/// tab brought along.
pub(super) fn first_place(ctx: &egui::Context, path: &Path) -> Option<usize> {
    let is_new = ctx.data_mut(|data| data.remove_temp::<bool>(new_window_id(path))).is_some();
    is_new.then(|| editor::peek_caret(ctx, egui::Id::new(path.to_string_lossy().into_owned())).map_or(0, |c| c.primary))
}

fn new_window_id(path: &Path) -> egui::Id {
    egui::Id::new(("new_editor_window", path))
}

#[cfg(test)]
#[path = "windows_test.rs"]
mod windows_test;
