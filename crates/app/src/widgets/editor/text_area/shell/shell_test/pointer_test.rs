//! Selecting with the pointer, and the block selection.

use egui::{Event, Modifiers};

use super::{frame, sized_raw_input};
use crate::widgets::editor::text_area::render::layout_visible;
use crate::widgets::editor::text_area::shell::state::ShellState;
use crate::widgets::editor::text_area::shell::*;

#[test]
fn char_offset_for_pos_resolves_a_point_on_the_first_row_to_its_column() {
    let ctx = egui::Context::default();
    let buffer = Rope::from_str("hello\nworld");
    let mut out = None;
    let _ = ctx.run_ui(sized_raw_input(vec![]), |ui| {
        egui::ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
            out = Some(layout_visible(
                ui,
                egui::Id::new("test"),
                &buffer,
                egui::FontId::monospace(14.0),
                &[],
                &[],
            ));
        });
    });
    let out = out.expect("layout_visible ran inside the scroll area closure");
    // Clicking at the content origin should resolve to char 0.
    let offset = char_offset_for_pos(&out, &buffer, out.content_origin);
    assert_eq!(offset, 0);
}

/// Same shape as `sized_raw_input`, but for a pointer-drag test: modifiers
/// (`Alt`, here) have to be set explicitly since, unlike `sized_raw_input`,
/// there's no `Event::Key` in these frames for it to derive them from.
fn pointer_raw_input(events: Vec<Event>, modifiers: Modifiers) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(800.0, 600.0),
        )),
        events,
        modifiers,
        ..Default::default()
    }
}

/// Same shape as `frame`, but for `pointer_raw_input` — kept separate
/// rather than adding a `modifiers` parameter to `frame` itself, since only
/// a pointer-drag gesture needs a frame-level modifier with no accompanying
/// `Event::Key`.
fn pointer_frame(
    ctx: &egui::Context,
    id: egui::Id,
    buffer: &Rope,
    events: Vec<Event>,
    modifiers: Modifiers,
) -> ShellOutput {
    let mut result = None;
    let text = buffer.to_string();
    let _ = ctx.run_ui(pointer_raw_input(events, modifiers), |ui| {
        ui.memory_mut(|m| m.request_focus(id));
        egui::ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
            result = Some(show(
                ui,
                id,
                buffer,
                0,
                &text,
                egui::FontId::monospace(14.0),
                egui::Color32::WHITE,
                false,
                &[],
                &[],
                false,
                true,
            ));
        });
    });
    result.expect("show ran inside the scroll area closure")
}

/// The Track 7 Phase 1 checkpoint test: a real Alt+drag gesture (press,
/// then a small move so egui itself classifies it as a drag rather than a
/// click — same distinction a real mouse gesture has — then a further move
/// two rows down and well to the right) must produce a `BlockSelection`
/// spanning every row the drag crossed, with real column width, and must
/// leave the ordinary linear `Caret` completely untouched (block selection is its own mode, not a reinterpretation of the existing
/// one).
#[test]
fn alt_drag_produces_a_rectangular_block_selection_spanning_multiple_rows() {
    let ctx = egui::Context::default();
    let id = egui::Id::new("alt_drag_block");
    let buffer = Rope::from_str("aaaaaaaaaa\nbbbbbbbbbb\ncccccccccc\n");
    let alt = Modifiers {
        alt: true,
        ..Modifiers::NONE
    };

    // Frame 0: an event-free pass purely to learn this widget's real
    // on-screen geometry (content origin, row height) — the same "derive
    // real pixel positions from an actual layout pass rather than guessing
    // them" approach the `char_offset_for_pos` test above already uses.
    let geometry = frame(&ctx, id, &buffer, vec![], false).base;
    let press_pos = geometry.content_origin + egui::vec2(0.0, geometry.row_height * 0.5);
    // Just past the press point, past whatever pixel threshold egui uses to
    // tell a click from a drag apart — small enough to still land on row 0.
    let drag_start_pos = press_pos + egui::vec2(12.0, 0.0);
    let drag_pos = geometry.content_origin + egui::vec2(60.0, geometry.row_height * 2.5);

    // Frame 1: just the press — egui needs to see this land on its own
    // frame before any later movement can be classified as a drag rather
    // than folded into the same click.
    pointer_frame(
        &ctx,
        id,
        &buffer,
        vec![Event::PointerButton {
            pos: press_pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: alt,
        }],
        alt,
    );

    // Frame 2: a small move while still down — the frame where egui itself
    // first classifies this gesture as a drag (`drag_started()`); the
    // block's anchor corner is the press point, not this position.
    pointer_frame(&ctx, id, &buffer, vec![Event::PointerMoved(drag_start_pos)], alt);

    // Frame 3: the button's still down from frame 1 (egui tracks that
    // across frames on the same `Context`, the same continuity
    // `undo_restores_the_snapshot_from_before_two_frames_of_coalesced_
    // typing` above already relies on for its own multi-frame flow) — this
    // further move is a plain `dragged()` frame, extending the block's far
    // corner while its anchor (set in frame 2) stays fixed.
    let out = pointer_frame(&ctx, id, &buffer, vec![Event::PointerMoved(drag_pos)], alt);

    let block = ctx
        .data(|d| d.get_temp::<ShellState>(id))
        .and_then(|s| s.block_selection)
        .expect("Alt+drag across two rows must produce a block selection");
    assert_eq!(*block.lines().start(), 0, "the drag started on row 0");
    assert_eq!(*block.lines().end(), 2, "the drag ended on row 2");
    assert!(
        !block.cols().is_empty(),
        "the drag moved well to the right, so the block must have real width"
    );
    assert_eq!(
        out.caret,
        Some(Caret::at(0)),
        "block-select must never move the ordinary linear caret"
    );
}

/// `TECHNICAL_DEBT.md` #34: egui reports `drag_started()` only after the
/// pointer has moved past its click threshold, so anchoring the selection
/// at that frame's position started it one character after the press.
/// The anchor must be the character under the press point.
#[test]
fn drag_select_anchors_at_the_press_point_not_where_the_drag_was_recognized() {
    let ctx = egui::Context::default();
    let id = egui::Id::new("drag_anchor_at_press");
    let buffer = Rope::from_str("abcdefghijklmnop\n");

    let geometry = frame(&ctx, id, &buffer, vec![], false).base;
    let (_, galley) = &geometry.row_galleys[0];
    let char_width = galley.rows[0].rect().width() / 16.0;
    // Pressed on the left half of `c` (offset 2), so a press-point anchor
    // sits before `c`.
    let press_pos = geometry.content_origin + egui::vec2(char_width * 2.25, geometry.row_height * 0.5);
    // Past egui's 6 px click threshold: the drag is recognized over `d`.
    let drag_start_pos = press_pos + egui::vec2(char_width * 1.2, 0.0);
    let far_pos = geometry.content_origin + egui::vec2(char_width * 8.25, geometry.row_height * 0.5);
    assert!(
        (drag_start_pos - press_pos).length() > 6.0,
        "the second move must be far enough for egui to call it a drag"
    );

    pointer_frame(
        &ctx,
        id,
        &buffer,
        vec![Event::PointerButton {
            pos: press_pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        }],
        Modifiers::NONE,
    );
    pointer_frame(&ctx, id, &buffer, vec![Event::PointerMoved(drag_start_pos)], Modifiers::NONE);
    let out = pointer_frame(&ctx, id, &buffer, vec![Event::PointerMoved(far_pos)], Modifiers::NONE);

    let caret = out.caret.expect("a focused drag reports its caret");
    assert_eq!(caret.anchor, 2, "the selection starts at the pressed character");
    assert_eq!(caret.primary, 8, "the moving end follows the pointer");
}

/// Same as `pointer_frame`, but forces the enclosing `ScrollArea` to a
/// given vertical offset — the piece the viewport-crossing drag test below
/// needs and `pointer_frame` (always at offset 0) can't express. The
/// `id_salt` is fixed so `ScrollArea` state (and the widget's own
/// `ShellState`) persists across the multi-frame gesture on the same `ctx`.
fn scrolled_pointer_frame(
    ctx: &egui::Context,
    id: egui::Id,
    buffer: &Rope,
    events: Vec<Event>,
    offset_y: f32,
) -> ShellOutput {
    let mut result = None;
    let text = buffer.to_string();
    let _ = ctx.run_ui(pointer_raw_input(events, Modifiers::NONE), |ui| {
        ui.memory_mut(|m| m.request_focus(id));
        egui::ScrollArea::vertical()
            .max_height(400.0)
            .id_salt("scrolled_drag_scroll_area")
            .vertical_scroll_offset(offset_y)
            .show(ui, |ui| {
                result = Some(show(
                    ui,
                    id,
                    buffer,
                    0,
                    &text,
                    egui::FontId::monospace(14.0),
                    egui::Color32::WHITE,
                    false,
                    &[],
                    &[],
                    false,
                    true,
                ));
            });
    });
    result.expect("show ran inside the scroll area closure")
}

/// Track 19 Phase 3's still-owed live-verify, closed headlessly instead: a
/// mouse drag-select whose *anchor* line scrolls entirely out of the shaped
/// viewport mid-gesture — the one scenario `xdotool` against a WM-less Xvfb
/// could never reproduce (see the track's own two follow-up-session notes).
/// It's exactly the case virtualization has to get right: only the visible
/// slice is ever shaped, yet the selection has to stay anchored to a char
/// offset the widget is no longer painting. Proven deep in a 2,000-line
/// buffer, with the anchor row forced above the viewport top by a real
/// `ScrollArea` offset change between the drag-start and the drag frames —
/// not a seeded `Caret`, a real press → move → move pointer gesture.
#[test]
fn drag_select_stays_anchored_when_its_anchor_scrolls_out_of_view() {
    let ctx = egui::Context::default();
    let id = egui::Id::new("scrolled_drag");
    let lines: Vec<String> = (0..2000).map(|i| format!("line{i:04}")).collect();
    let buffer = Rope::from_str(&lines.join("\n"));

    // One event-free probe (at the top) purely to learn real pixel geometry
    // — row height and the content's left edge — rather than guessing it,
    // the same approach `alt_drag_...` uses. Vertical scroll never changes
    // either, so the top is as good a probe point as any.
    let probe = scrolled_pointer_frame(&ctx, id, &buffer, vec![], 0.0).base;
    let rh = probe.row_height;
    let ox = probe.content_origin.x;

    // The anchor lands two rows below each viewport's top, so it's
    // comfortably on-screen when pressed; the far end likewise. `content_
    // origin.y` is `-offset` for a `ScrollArea` at a forced offset (its
    // content top scrolled that far above the viewport top), so both
    // positions resolve to the same 2.5-row screen y under their own frame's
    // offset — well inside the 400px viewport.
    let anchor_line = 1002usize;
    let far_line = 1015usize;
    let offset1 = (anchor_line - 2) as f32 * rh;
    let offset2 = (far_line - 2) as f32 * rh;
    let screen_y = 2.5 * rh;
    let press_pos = egui::pos2(ox + 4.0, screen_y);
    // Just past egui's click-vs-drag threshold, still on the anchor row.
    let drag_start_pos = press_pos + egui::vec2(12.0, 0.0);
    let far_pos = egui::pos2(ox + 4.0, screen_y);

    // Frame 1: the press, on its own frame, so egui can classify the later
    // move as a drag rather than fold it into a click.
    scrolled_pointer_frame(
        &ctx,
        id,
        &buffer,
        vec![Event::PointerButton {
            pos: press_pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        }],
        offset1,
    );
    // Frame 2: a small move while still down — `drag_started()`, which
    // fixes the anchor at the press point (frame 1's position).
    scrolled_pointer_frame(&ctx, id, &buffer, vec![Event::PointerMoved(drag_start_pos)], offset1);
    // Frame 3: the viewport has scrolled down 13 rows (the anchor row is now
    // above its top, no longer shaped) and the still-held pointer moves to a
    // row deep in the *new* viewport — a plain `dragged()` frame extending
    // the far end while the off-screen anchor stays put.
    let out = scrolled_pointer_frame(&ctx, id, &buffer, vec![Event::PointerMoved(far_pos)], offset2);

    let caret = ctx
        .data(|d| d.get_temp::<ShellState>(id))
        .map(|s| s.caret)
        .expect("the drag gesture ran, so ShellState exists");

    assert_eq!(
        buffer.char_to_line(caret.anchor),
        anchor_line,
        "the anchor stays pinned to the line the drag started on"
    );
    assert_eq!(
        buffer.char_to_line(caret.primary),
        far_line,
        "the moving end followed the pointer to the far line"
    );
    assert!(
        !caret.is_collapsed(),
        "a real multi-line selection, not a collapsed caret"
    );

    // The whole point: the anchor line is genuinely off-screen in the final
    // frame (only the visible slice was shaped), yet the selection above is
    // still correct. In the no-wrap case a visual row is its own line.
    assert!(
        !out.base.visible_rows.contains(&anchor_line),
        "the anchor line must have scrolled out of the shaped viewport"
    );
    assert!(
        out.base.visible_rows.contains(&far_line),
        "the far line must be inside the shaped viewport it was clicked in"
    );
}

/// The Track 7 Phase 2 checkpoint test: with a block selection already
/// active (seeded directly rather than re-driving the drag gesture — that
/// path is `alt_drag_produces_a_rectangular_block_selection_spanning_
/// multiple_rows`'s own job above), typing must edit every spanned row at
/// the same column and must still leave the ordinary linear `Caret`
/// completely alone, exactly like Phase 1's drag itself does.
#[test]
fn typing_over_an_active_block_selection_edits_every_spanned_row() {
    let ctx = egui::Context::default();
    let id = egui::Id::new("block_type");
    let buffer = Rope::from_str("aaaa\nbbbb\ncccc");

    ctx.data_mut(|d| {
        d.insert_temp(
            id,
            ShellState {
                block_selection: Some(BlockSelection::at(0, 2).moved_to(2, 2)),
                ..ShellState::default()
            },
        );
    });

    let out = frame(&ctx, id, &buffer, vec![Event::Text("X".into())], false);

    assert_eq!(out.new_text.as_deref(), Some("aaXaa\nbbXbb\nccXcc"));
    assert_eq!(
        out.caret,
        Some(Caret::at(0)),
        "block-scoped typing must not move the ordinary linear caret"
    );
    let block = ctx
        .data(|d| d.get_temp::<ShellState>(id))
        .and_then(|s| s.block_selection)
        .expect("the block selection stays active across the edit, so further typing keeps working");
    assert_eq!(
        block.cols(),
        3..3,
        "collapses right after the inserted char, same as every spanned row"
    );
}

/// The Track 7 Phase 3 checkpoint test: pasting a multi-line clipboard while
/// a block selection is active replaces each spanned row's own column range
/// with the matching clipboard line, same seeded-state pattern as the Phase
/// 2 typing test above, and leaves the ordinary linear `Caret` untouched.
#[test]
fn pasting_over_an_active_block_selection_replaces_each_spanned_row_with_its_matching_clipboard_line() {
    let ctx = egui::Context::default();
    let id = egui::Id::new("block_paste");
    let buffer = Rope::from_str("aXXa\nbXXb\ncXXc");

    ctx.data_mut(|d| {
        d.insert_temp(
            id,
            ShellState {
                block_selection: Some(BlockSelection::at(0, 1).moved_to(2, 3)),
                ..ShellState::default()
            },
        );
    });

    let out = frame(&ctx, id, &buffer, vec![Event::Paste("11\n22\n33".into())], false);

    assert_eq!(out.new_text.as_deref(), Some("a11a\nb22b\nc33c"));
    assert_eq!(
        out.caret,
        Some(Caret::at(0)),
        "block-scoped paste must not move the ordinary linear caret"
    );
    let block = ctx
        .data(|d| d.get_temp::<ShellState>(id))
        .and_then(|s| s.block_selection)
        .expect("the block selection stays active across the paste");
    assert_eq!(
        block.cols(),
        3..3,
        "collapses right after the first row's own pasted text"
    );
}
