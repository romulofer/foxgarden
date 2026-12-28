//! The parts of the Settings menu about fonts and how the editor looks.

use fg_i18n::t;

use super::{MenuBarState, UI_SCALE_RANGE};
use crate::panels::bottom_dock::BottomDock;
use crate::style::fonts::{EditorFont, FONT_SIZE_RANGE};
use crate::widgets::modal::show_modal;

/// Settings > Font… — family and size together in one dialog, rather than a
/// "Font" submenu (family radios) plus a separately-placed "Font Size" row
/// sitting right underneath it in the Settings menu, which read as two
/// unrelated settings instead of the one "what does code look like" choice
/// they actually are. The bottom dock has a font of its own, chosen below.
pub(super) fn show_font_settings(
    ui: &egui::Ui,
    menu: &mut MenuBarState,
    editor_font: &mut EditorFont,
    font_size: &mut f32,
    bottom_dock: &mut BottomDock,
) {
    let outcome = show_modal(
        ui,
        "font_settings_dialog",
        menu.font_settings_open.then_some(()),
        |ui, ()| {
            ui.heading(t().dialogs.font_heading);
            ui.separator();
            show_font_choice(ui, t().dialogs.font_of_editor, editor_font, font_size);
            ui.separator();
            show_font_choice(ui, t().dialogs.font_of_bottom_panel, &mut bottom_dock.font, &mut bottom_dock.font_size);
            ui.separator();
            ui.button(t().common.close).clicked()
        },
    );
    if let Some((close_clicked, escape_pressed)) = outcome
        && (close_clicked || escape_pressed)
    {
        menu.font_settings_open = false;
    }
}

/// The family and the size of what `title` names.
fn show_font_choice(ui: &mut egui::Ui, title: &str, font: &mut EditorFont, size: &mut f32) {
    ui.strong(title);
    for choice in EditorFont::ALL {
        ui.radio_value(font, choice, choice.label());
    }
    ui.horizontal(|ui| {
        let label = ui.label(t().dialogs.font_size);
        // A plain numeric input (spinner) rather than the family
        // radios' click-to-pick shape — `DragValue` doubles as both
        // a drag-to-adjust slider and, on click, an editable number
        // box, so typing an exact size still works alongside the
        // drag.
        ui.add(egui::DragValue::new(size).range(FONT_SIZE_RANGE).speed(0.25)).labelled_by(label.id);
    });
}

/// Settings > Accessibility… — the whole-interface zoom, for a user who
/// can't read the default size. Deliberately its own dialog rather than a
/// second row inside Settings > Font…: that one is "what does *code* look
/// like" (family + size, both editor-only), and burying an
/// everything-scales control under a heading that says "Font" is exactly
/// where a low-vision user wouldn't look for it.
pub(super) fn show_accessibility_settings(ui: &egui::Ui, menu: &mut MenuBarState, ui_scale: &mut f32) {
    let outcome = show_modal(
        ui,
        "accessibility_dialog",
        menu.accessibility_open.then_some(()),
        |ui, ()| {
            ui.heading(t().dialogs.accessibility_heading);
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(t().dialogs.ui_scale);
                // Shown as a percentage, not as the raw `1.4` multiplier
                // egui wants — "140%" is how every other application spells
                // this setting, and the conversion is this one line.
                let mut percent = (*ui_scale * 100.0).round();
                let range = (UI_SCALE_RANGE.start() * 100.0)..=(UI_SCALE_RANGE.end() * 100.0);
                if ui
                    .add(egui::Slider::new(&mut percent, range).suffix("%").step_by(5.0))
                    .changed()
                {
                    *ui_scale = percent / 100.0;
                }
            });
            if ui.button(t().dialogs.ui_scale_reset).clicked() {
                *ui_scale = 1.0;
            }
            ui.separator();
            // Wrapped at a fixed width rather than left to size the dialog:
            // this paragraph is the longest string in it, and an unwrapped
            // label would make the whole modal as wide as the sentence —
            // which at a 300% interface scale is several times the window.
            ui.scope(|ui| {
                ui.set_max_width(360.0);
                ui.label(egui::RichText::new(t().dialogs.ui_scale_hint).weak().small());
            });
            ui.separator();
            ui.button(t().common.close).clicked()
        },
    );
    if let Some((close_clicked, escape_pressed)) = outcome
        && (close_clicked || escape_pressed)
    {
        menu.accessibility_open = false;
    }
}
