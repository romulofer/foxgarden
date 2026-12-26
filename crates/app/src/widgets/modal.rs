/// How wide a dialog gets at most: a separator or a wrapped line takes all the
/// width on offer, which would stretch a small form across the window.
const MAX_WIDTH: f32 = 640.0;

/// Shows a modal with `id` if `guard` is `Some`, calling `body` with the
/// guard's contents to draw the label/buttons. Returns `Some((result,
/// escape_pressed))`, so callers can signal outcomes (a dismissal, a
/// confirmed action) back out without needing interior mutability inside
/// the closure — `body` is free to mutate whatever state it captures by
/// reference from the caller's scope, same as it could inside a bare
/// `egui::Modal::show` call. `escape_pressed` is `true` exactly when this
/// modal is the topmost one, no popup (e.g. a combo box) inside it is
/// open, and Escape was pressed this frame — every caller must treat that
/// identically to its own "Cancel"/dismiss action, since a modal that
/// doesn't close on Escape is a common, easy-to-miss papercut.
///
/// Factors out the "clone `ctx`, open a `Modal` with this id" skeleton
/// every confirm/about/error dialog in this app was independently
/// reimplementing (`app::show_error_modal`, `menu_bar::show_about`,
/// `tabs::show_close_confirm`, `side_panel::show_delete_confirm`) — see the
/// now-resolved entry in `TECHNICAL_DEBT.md` for why that duplication was
/// worth fixing rather than leaving as four near-identical copies.
pub fn show_modal<T, R>(
    ui: &egui::Ui,
    id: &str,
    guard: Option<T>,
    body: impl FnOnce(&mut egui::Ui, &T) -> R,
) -> Option<(R, bool)> {
    show_at_most(ui, id, MAX_WIDTH, guard, body)
}

/// `show_modal` for what has use for the whole window's width: a list next to its
/// details.
pub fn show_wide_modal<T, R>(
    ui: &egui::Ui,
    id: &str,
    guard: Option<T>,
    body: impl FnOnce(&mut egui::Ui, &T) -> R,
) -> Option<(R, bool)> {
    show_at_most(ui, id, f32::INFINITY, guard, body)
}

fn show_at_most<T, R>(
    ui: &egui::Ui,
    id: &str,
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
    // treatment because every modal has the same failure mode.
    let screen = ctx.content_rect();
    let max_size = egui::vec2((screen.width() * 0.9).min(width), screen.height() * 0.85);
    let layers = |ctx: &egui::Context| ctx.memory(|memory| memory.areas().visible_layer_ids());
    let before = layers(&ctx);
    let response = egui::Modal::new(egui::Id::new(id)).show(&ctx, |ui| {
        ui.set_max_size(max_size);
        egui::ScrollArea::both()
            .id_salt((id, "modal_scroll"))
            .show(ui, |ui| body(ui, &data))
            .inner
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
    Some((response.inner, escape_pressed))
}

#[cfg(test)]
#[path = "modal_test.rs"]
mod modal_test;
