use fg_i18n::t;

use crate::style::icons;

/// How wide a dialog gets at most: a separator or a wrapped line takes all the
/// width on offer, which would stretch a small form across the window.
const MAX_WIDTH: f32 = 640.0;

/// Between a dialog's edge and what is in it.
const MARGIN: i8 = 16;
/// How much of that at the right is the scroll bar's, which floats over what is
/// under it.
const SCROLL_BAR_ROOM: i8 = 12;
/// Between the rows of a dialog: egui's own 3 points crowd its text.
const ROW_SPACING: f32 = 6.0;
/// The sides of the button that closes a dialog.
const CLOSE_SIZE: f32 = 24.0;

/// Shows a modal with `id` if `guard` is `Some`: the title bar with `title` and
/// a button at its right that closes it, then what `body` draws from the guard's
/// contents. Returns `Some((result, dismissed))`, so callers can signal outcomes
/// (a confirmed action) back out without needing interior mutability inside
/// the closure — `body` is free to mutate whatever state it captures by
/// reference from the caller's scope, same as it could inside a bare
/// `egui::Modal::show` call. `dismissed` is `true` in the frame that button was
/// clicked, or Escape pressed while this modal is the topmost one and no popup
/// (e.g. a combo box) inside it is open. Every caller must treat that
/// identically to its own "Cancel"/dismiss action, since a modal that
/// doesn't close on Escape is a common, easy-to-miss papercut.
///
/// `title` may name what the guard holds: with none, it is not looked at.
pub fn show_modal<T, R>(
    ui: &egui::Ui,
    id: &str,
    title: &str,
    guard: Option<T>,
    body: impl FnOnce(&mut egui::Ui, &T) -> R,
) -> Option<(R, bool)> {
    show_at_most(ui, id, title, MAX_WIDTH, guard, body)
}

/// `show_modal` for what has use for the whole window's width: a list next to its
/// details.
pub fn show_wide_modal<T, R>(
    ui: &egui::Ui,
    id: &str,
    title: &str,
    guard: Option<T>,
    body: impl FnOnce(&mut egui::Ui, &T) -> R,
) -> Option<(R, bool)> {
    show_at_most(ui, id, title, f32::INFINITY, guard, body)
}

fn show_at_most<T, R>(
    ui: &egui::Ui,
    id: &str,
    title: &str,
    width: f32,
    guard: Option<T>,
    body: impl FnOnce(&mut egui::Ui, &T) -> R,
) -> Option<(R, bool)> {
    let data = guard?;
    let ctx = ui.ctx().clone();
    // Capped to the window and scrollable inside that cap. A modal sizes
    // itself to its content, which is fine at 100% and stops being fine
    // under Settings > Accessibility…'s interface zoom: at 300% this
    // dialog's own buttons rendered past the right and bottom edges of the
    // window, including the "Back to 100%" that undoes the zoom — found
    // live, and a trap rather than a cosmetic problem, since the setting
    // that caused it was then unreachable. Every modal gets the same
    // treatment because every modal has the same failure mode. The title bar
    // does not scroll, so what closes the dialog is always in sight.
    let screen = ctx.content_rect();
    let max_size = egui::vec2((screen.width() * 0.9).min(width), screen.height() * 0.85);
    let layers = |ctx: &egui::Context| ctx.memory(|memory| memory.areas().visible_layer_ids());
    let before = layers(&ctx);
    let frame = egui::Frame::popup(ui.style()).inner_margin(egui::Margin { right: MARGIN - SCROLL_BAR_ROOM, ..MARGIN.into() });
    let response = egui::Modal::new(egui::Id::new(id)).frame(frame).show(&ctx, |ui| {
        ui.set_max_size(max_size + egui::vec2(f32::from(SCROLL_BAR_ROOM), 0.0));
        ui.spacing_mut().item_spacing.y = ROW_SPACING;
        let bar = TitleBar::show_beside(ui, title, SCROLL_BAR_ROOM.into());
        let inner = egui::ScrollArea::both()
            .id_salt((id, "modal_scroll"))
            .content_margin(egui::Margin { right: SCROLL_BAR_ROOM, ..egui::Margin::ZERO })
            .show(ui, |ui| body(ui, &data))
            .inner;
        (inner, bar.finish(ui))
    });
    // A menu or combo box that `body` just opened goes above the modal. A click
    // that begins and ends in one frame raises both at once, and egui then
    // keeps the order they had: a popup last seen before the modal was closed
    // and opened again would stay behind it.
    let modal = response.response.layer_id;
    for popup in layers(&ctx) {
        if popup.order == modal.order && popup != modal && !before.contains(&popup) {
            ctx.set_sublayer(modal, popup);
        }
    }
    // Deliberately narrower than `ModalResponse::should_close` (which also
    // treats a backdrop click as a close) — only Escape was asked for, and
    // backdrop-click-to-close is a distinct UX decision this app hasn't
    // made yet.
    let escape_pressed = response.is_top_modal
        && !response.any_popup_open
        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    let (inner, close_clicked) = response.inner;
    Some((inner, close_clicked || escape_pressed))
}

/// The top of a dialog: its title and, at the right, the button that closes it.
/// The dialog is as wide as what is in it, which is known only once that was
/// drawn: `show` leaves the room, `finish` puts the button there.
#[must_use]
pub struct TitleBar {
    row: egui::Rect,
    /// Left free at the right of the button.
    room: f32,
}

impl TitleBar {
    pub fn show(ui: &mut egui::Ui, title: &str) -> Self {
        Self::show_beside(ui, title, 0.0)
    }

    fn show_beside(ui: &mut egui::Ui, title: &str, room: f32) -> Self {
        let row = ui
            .horizontal(|ui| {
                let button = CLOSE_SIZE + ui.spacing().item_spacing.x;
                ui.scope(|ui| {
                    ui.set_max_width((ui.available_width() - button - room).max(0.0));
                    ui.add(egui::Label::new(egui::RichText::new(title).heading()).wrap());
                });
                ui.allocate_space(egui::vec2(CLOSE_SIZE + room, CLOSE_SIZE));
            })
            .response
            .rect;
        ui.add_space(ui.spacing().item_spacing.y);
        Self { row, room }
    }

    /// Whether the button was clicked. Call it once the rest is drawn.
    pub fn finish(self, ui: &mut egui::Ui) -> bool {
        let right = ui.min_rect().right() - self.room;
        let line = ui.visuals().widgets.noninteractive.bg_stroke;
        ui.painter().hline(self.row.left()..=right, self.row.bottom() + ui.spacing().item_spacing.y, line);
        let place = egui::Rect::from_min_size(egui::pos2(right - CLOSE_SIZE, self.row.top()), egui::Vec2::splat(CLOSE_SIZE));
        let button = ui.put(place, egui::Button::new(icons::CLOSE.to_string()).frame_when_inactive(false));
        // The icon says nothing to a screen reader.
        button.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, t().common.close_dialog));
        button.on_hover_text(t().common.close_dialog).clicked()
    }
}

#[cfg(test)]
#[path = "modal_test.rs"]
mod modal_test;
