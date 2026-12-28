//! Paints the completion popup.

use ropey::Rope;

use super::accepting::lambda_header;
use super::{CompletionItem, CompletionKind, CompletionState};
use crate::style::icons;
use crate::widgets::editor::text_area::TextAreaOutput;
use crate::widgets::editor::text_offset::byte_to_char;

/// Where the popup's `egui::Area` should anchor: one row below
/// `char_rect` (the trigger char's own rect, from `TextAreaOutput::
/// char_rect`), clamped so the popup never runs off `pane_rect`'s
/// right/bottom edge. A popup that does not fit below the row goes above
/// it instead when there is more room there, rather than being pushed up
/// over the row the user is typing on. `go_to_file.rs`/`quick_switcher.rs` never had to
/// solve this — both are centered `egui::Modal`s, not caret-anchored
/// popups — so this is genuinely new rather than a mirrored pattern.
pub(in crate::widgets::editor) fn popup_position(char_rect: egui::Rect, popup_size: egui::Vec2, pane_rect: egui::Rect) -> egui::Pos2 {
    // `.max(pane_rect.left()/.top())` first: if the popup is wider/taller
    // than the pane itself, staying flush with the near edge wins over
    // fitting the far edge, same priority a clamp for an oversized element
    // always has to pick.
    let x_max = (pane_rect.right() - popup_size.x).max(pane_rect.left());
    let y_max = (pane_rect.bottom() - popup_size.y).max(pane_rect.top());
    let x = char_rect.left().max(pane_rect.left()).min(x_max);
    let room_below = pane_rect.bottom() - char_rect.bottom();
    let room_above = char_rect.top() - pane_rect.top();
    let y = if popup_size.y <= room_below || room_below >= room_above {
        char_rect.bottom().max(pane_rect.top()).min(y_max)
    } else {
        (char_rect.top() - popup_size.y).max(pane_rect.top())
    };
    egui::pos2(x, y)
}

/// The most completion rows shown at once; more scroll.
const MAX_VISIBLE_ROWS: f32 = 12.0;

/// How tall the completion list (inside the popup frame) may grow: at most
/// `MAX_VISIBLE_ROWS` rows, and no taller than the larger of the room above
/// and below `char_rect`'s row minus the frame's own height, so
/// `popup_position` always finds a side it fits on without covering the
/// row.
pub(in crate::widgets::editor) fn list_max_height(char_rect: egui::Rect, pane_rect: egui::Rect, row_height: f32, frame_height: f32) -> f32 {
    let room = (pane_rect.bottom() - char_rect.bottom()).max(char_rect.top() - pane_rect.top());
    (MAX_VISIBLE_ROWS * row_height).min(room - frame_height).max(row_height)
}

impl CompletionState {
    /// Renders the popup's current `visible(text, cursor_byte)` list,
    /// positioned by `popup_position`, with `selected` shown as a
    /// highlighted row. The first frame a popup opens, `id`'s Area has no
    /// prior measured size to clamp against yet and renders at the
    /// unclamped position, self-correcting one frame later once
    /// `ctx.memory().area_rect` has something to read — the same
    /// one-frame-lag cost class `AGENTS.md` already accepts for
    /// highlighting/reparse.
    #[expect(
        clippy::too_many_arguments,
        reason = "each parameter is independently threaded per-frame render state (the id, the render target, the buffer in both its rope/str forms, the cursor, the pane bound), not a bundle waiting to be a struct — same shape and reasoning as widget::show's own allowance"
    )]
    pub(in crate::widgets::editor) fn paint(
        &self,
        ui: &egui::Ui,
        id: egui::Id,
        out: &TextAreaOutput,
        buffer: &Rope,
        text: &str,
        cursor_byte: usize,
        pane_rect: egui::Rect,
    ) {
        let anchor_char = byte_to_char(text, self.anchor_byte);
        let Some(char_rect) = out.char_rect(buffer, anchor_char) else {
            return;
        };
        let visible = self.visible(text, cursor_byte);
        let selected = self.selected.min(visible.len().saturating_sub(1));
        // Click-to-accept lands with the rest of §0's mouse handling; for now
        // the row just renders highlighted.
        show_list(ui, id, char_rect, pane_rect, visible.len(), |row| row_text(visible[row], ui), selected);
    }
}

/// The popup itself: a list of `count` rows next to `char_rect`'s row, inside
/// `bounds`, the `selected` one highlighted. Returns the row clicked, if any.
/// Only the rows in sight are asked of `row_text` and laid out: a large class
/// has thousands that fit two letters, and a server offers as many.
pub(crate) fn show_list(
    ui: &egui::Ui,
    id: egui::Id,
    char_rect: egui::Rect,
    bounds: egui::Rect,
    count: usize,
    row_text: impl Fn(usize) -> egui::text::LayoutJob,
    selected: usize,
) -> Option<usize> {
    let popup_size = ui
        .ctx()
        .memory(|mem| mem.area_rect(id))
        .map_or(egui::Vec2::ZERO, |r| r.size());
    let pos = popup_position(char_rect, popup_size, bounds);
    let spacing = &ui.style().spacing;
    let text_height = ui.fonts_mut(|fonts| fonts.row_height(&egui::FontId::default()));
    let row_size = spacing.interact_size.y.max(text_height + 2.0 * spacing.button_padding.y);
    let row_height = row_size + spacing.item_spacing.y;
    let frame_height = spacing.menu_margin.sum().y + 2.0 * ui.style().visuals.window_stroke.width;
    let max_height = list_max_height(char_rect, bounds, row_height, frame_height);
    // Scroll the selected row into view only when the selection moves,
    // so the mouse wheel can still browse the list.
    let scrolled_to_id = id.with("scrolled_to");
    let scroll_to_selected = ui.ctx().data(|d| d.get_temp::<usize>(scrolled_to_id)) != Some(selected);
    ui.ctx().data_mut(|d| d.insert_temp(scrolled_to_id, selected));

    // As wide as the widest row seen so far, or it would change its width as
    // it scrolls.
    let widest_id = id.with("widest");
    let widest = ui.ctx().data(|d| d.get_temp::<(usize, f32)>(widest_id)).filter(|(of, _)| *of == count).map_or(0.0, |(_, width)| width);

    let mut clicked = None;
    egui::Area::new(id)
        .fixed_pos(pos)
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                // Without this, a row's label wraps against whatever width
                // happens to be left between `pos` and the *screen's* edge
                // (an `Area`'s default layout width, not `bounds` —
                // `popup_position`'s own clamp only ever adjusts `pos`, it
                // can't widen the room left after it), which shrinks to
                // near zero the closer the caret sits to the pane's right
                // edge and wraps a label like "protected" one character per
                // line instead of showing it on one row. `Extend` makes a
                // row grow the `Area`/`Frame` to fit instead of wrapping —
                // same effect `go_to_file.rs`/`quick_switcher.rs` get via
                // an explicit `set_min_width`, just content-sized here
                // rather than a fixed modal width.
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                // The `Area` offers the size of the popup shown before, one
                // row perhaps; without a minimum the list could not grow past
                // egui's 64 points. It still shrinks to fewer rows.
                let list = egui::ScrollArea::vertical().max_height(max_height).min_scrolled_height(max_height);
                list.show_rows(ui, row_size, count, |ui, in_sight| {
                    ui.set_min_width(widest);
                    if scroll_to_selected {
                        // It may be out of sight, so not laid out.
                        let top = ui.max_rect().top() + (selected as f32 - in_sight.start as f32) * row_height;
                        let place = egui::pos2(ui.max_rect().left(), top);
                        ui.scroll_to_rect(egui::Rect::from_min_size(place, egui::vec2(0.0, row_size)), None);
                    }
                    for i in in_sight {
                        let row = egui::Button::selectable(i == selected, row_text(i)).min_size(egui::vec2(widest, row_size));
                        if ui.add(row).clicked() {
                            clicked = Some(i);
                        }
                    }
                    ui.ctx().data_mut(|d| d.insert_temp(widest_id, (count, ui.min_rect().width())));
                });
            });
        });
    clicked
}

/// What a row stands for, told by the glyph before it.
fn icon_of(kind: CompletionKind) -> char {
    match kind {
        CompletionKind::Method => icons::METHOD,
        CompletionKind::Field => icons::FIELD,
        CompletionKind::Type => icons::TYPE,
        CompletionKind::Package => icons::PACKAGE,
        CompletionKind::Keyword => icons::KEYWORD,
        CompletionKind::Template | CompletionKind::Abbreviation => icons::SNIPPET,
        CompletionKind::Property => icons::PROPERTY,
        CompletionKind::Annotation => icons::ANNOTATION,
        CompletionKind::NewName => icons::VARIABLE,
        CompletionKind::File => icons::FILE,
        CompletionKind::Folder => icons::FOLDER,
        CompletionKind::Word | CompletionKind::Markup => icons::WORD,
    }
}

/// One popup row's own text: the icon of its kind, `item.label`, plus `item.detail` (if any) in
/// the theme's dimmed/weak color right after it — e.g. a config
/// property's own `"java.lang.Integer = 8080"`. `weak_text_color` rather
/// than threading a `dark_mode` bool into `paint` just for this: egui's own
/// theme-aware "de-emphasized but still legible" color already exists for
/// exactly this, no new parameter needed.
fn row_text(item: &CompletionItem, ui: &egui::Ui) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let weak = egui::TextFormat::simple(egui::FontId::default(), ui.visuals().weak_text_color());
    job.append(&format!("{}  ", icon_of(item.kind)), 0.0, weak);
    // `first { }` and `first()` are two rows.
    let block = item.lambda.as_ref().map(|lambda| {
        let others = if lambda.after_others { "(…)" } else { "" };
        format!("{others} {{ {}}}", lambda_header(lambda))
    }).unwrap_or_default();
    job.append(
        &format!("{}{block}", item.label),
        0.0,
        egui::TextFormat::simple(egui::FontId::default(), ui.visuals().text_color()),
    );
    if let Some(detail) = &item.detail {
        job.append(
            &format!("  {detail}"),
            0.0,
            egui::TextFormat::simple(egui::FontId::default(), ui.visuals().weak_text_color()),
        );
    }
    job
}
