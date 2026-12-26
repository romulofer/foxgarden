//! What is shown over the text: completion, parameters, hover, quick fixes,
//! and the places a name leads to.

use fg_core::{Document, Project};
use fg_i18n::msg;
use syntax::IncrementalParser;

use crate::goto_definition::GotoDefinitionState;
use crate::keymap::{self, Action};
use crate::widgets::editor::code_action::CodeActionGutter;
use crate::widgets::editor::completion::CompletionState;
use crate::widgets::editor::hover::HoverState;
use crate::widgets::editor::parameter_info::ParameterInfoState;
use crate::widgets::editor::peek::PeekState;
use crate::widgets::editor::references::FindReferencesState;
use crate::widgets::editor::rename::RenameBox;
use crate::widgets::editor::text_area::Caret;
use crate::widgets::editor::text_offset::char_to_byte;
use crate::widgets::editor::widget::import_offers::find_imports;
use crate::widgets::editor::widget::signatures::find_signatures;
use crate::widgets::editor::{parameter_info, text_area};

/// Paints the completion popup, or closes one with nothing left to offer. Its
/// id, if it was painted.
#[expect(clippy::too_many_arguments, reason = "the state `show` threads through, as `show` itself takes it")]
pub(super) fn paint_completion(
    ui: &mut egui::Ui,
    widget_id: egui::Id,
    doc: &Document,
    completion: &mut Option<CompletionState>,
    old_text: &str,
    shell_out: &text_area::ShellOutput,
    lsp: &crate::lsp_state::LspState,
    pane_rect: egui::Rect,
) -> Option<egui::Id> {
    // Completion popup: post-frame close check + render.
    // Reads `shell_out.caret`/`old_text` — the cursor and buffer as they
    // stand *after* this frame's own typing/edits landed, the same timing
    // the occurrence highlight below reads them at — so a keystroke that
    // narrows the filtered list to nothing closes the popup the same frame
    // it happens, rather than one frame late. `pane_rect` is what
    // `popup_position` clamps against.
    let mut completion_id = None;
    if let Some(state) = completion.as_ref() {
        match shell_out.caret.map(|c| char_to_byte(old_text, c.primary)) {
            Some(cursor_byte) if !state.visible(old_text, cursor_byte).is_empty() => {
                let popup_id = egui::Id::new(("completion_popup", widget_id));
                state.paint(
                    ui,
                    popup_id,
                    &shell_out.base,
                    &doc.buffer,
                    old_text,
                    cursor_byte,
                    pane_rect,
                );
                completion_id = Some(popup_id);
            }
            // Empty right now, but the server could still fill it (a
            // JDK/stdlib-typed receiver has no local candidates at all until
            // it answers) — stay open with nothing painted this frame.
            Some(cursor_byte) if state.may_still_fill(old_text, cursor_byte, lsp.completion_server(doc)) => {}
            _ => *completion = None,
        }
    }
    completion_id
}

/// What the call at the caret takes.
#[expect(clippy::too_many_arguments, reason = "the state `show` threads through, as `show` itself takes it")]
pub(super) fn show_parameter_info(
    ui: &mut egui::Ui,
    widget_id: egui::Id,
    doc: &mut Document,
    parser: &Option<IncrementalParser>,
    old_text: &str,
    manual_caret: &Option<Caret>,
    shell_out: &text_area::ShellOutput,
    parameter_info: &mut ParameterInfoState,
    project: Option<&Project>,
    lsp: &mut crate::lsp_state::LspState,
    config_properties: &mut crate::panels::config_properties::ConfigPropertiesState,
    opens_parameter_info: bool,
    completion_id: Option<egui::Id>,
    pane_rect: egui::Rect,
) {
    if opens_parameter_info || parameter_info.is_of(widget_id) {
        let caret = manual_caret.as_ref().or(shell_out.caret.as_ref()).filter(|_| shell_out.caret.is_some());
        if let Some(caret) = caret
            && let Some(language) = doc.language
            && doc.extra_selections.is_empty()
        {
            let text = old_text;
            let caret = parameter_info::Caret {
                editor: widget_id,
                language,
                parser: parser.as_ref(),
                text,
                byte: char_to_byte(text, caret.primary),
            };
            // A click elsewhere is about something else.
            let clicked = ui.input(|i| i.pointer.any_down());
            parameter_info.follow(&caret, doc, lsp, opens_parameter_info, clicked);
            find_signatures(parameter_info, &caret, doc, project, lsp, config_properties);
            let completion_rect = completion_id.and_then(|id| ui.ctx().memory(|memory| memory.area_rect(id)));
            parameter_info.paint(ui, &shell_out.base, doc, &caret, pane_rect, completion_rect);
        } else {
            parameter_info.clear();
        }
    }
}

/// What is told of the name under the pointer.
#[expect(clippy::too_many_arguments, reason = "the state `show` threads through, as `show` itself takes it")]
pub(super) fn show_hover(
    ui: &mut egui::Ui,
    widget_id: egui::Id,
    doc: &mut Document,
    parser: &Option<IncrementalParser>,
    shell_out: &text_area::ShellOutput,
    hover: &mut HoverState,
    lsp: &mut crate::lsp_state::LspState,
    debug_state: &crate::debug_state::DebugState,
    pane_rect: egui::Rect,
    popup_is_painted: bool,
) {
    // Hover docs (`PLAN.md` Track 20 Phase 3): tracks the pointer's dwell
    // time over whatever identifier it's currently sitting on and fires a
    // `textDocument/hover` request once it's rested there long enough (see
    // `hover::HoverState::update`'s own doc comment). Skipped entirely
    // while the completion popup or the quick fixes show — the two would otherwise
    // visually collide over the same screen area for no useful combination,
    // the same reasoning that never has both a completion popup and a
    // hover tooltip open at once for any real editor. `hover_pos()` (not
    // `interact_pointer_pos()`) is what egui's own tooltips key off too:
    // `None` while a drag (a text selection) is in progress, which is
    // exactly when a hover popup would be the most unwelcome.
    if popup_is_painted {
        hover.clear();
    } else {
        let hover_id = egui::Id::new(("hover_popup", widget_id));
        // The tooltip is anchored directly beneath the identifier the
        // pointer is on (`completion::popup_position`), so a couple of
        // pixels of downward drift puts the pointer inside the tooltip's
        // own `Order::Foreground` area — at which point egui stops
        // reporting the text area underneath as hovered at all, `update`
        // below would drop the tracked hover, and the tooltip the user was
        // reaching for would vanish and only come back after another full
        // `HOVER_DELAY`. Freezing the whole hover state while the pointer
        // is over the tooltip breaks that flicker loop. Gated on
        // `has_content` because `area_rect` keeps answering with the last
        // rect an id was shown at, which would otherwise let a stale
        // rectangle from an already-dismissed tooltip freeze this forever.
        let tooltip = ui.ctx().memory(|mem| mem.area_rect(hover_id));
        if !hover.has_pointer(ui.ctx().pointer_hover_pos(), tooltip) {
            let hovered = shell_out
                .base
                .response
                .hover_pos()
                .and_then(|pos| crate::widgets::editor::hover::hovered_span(&shell_out.base, &doc.buffer, pos));
            if hover.belongs_to(widget_id, hovered.is_some()) {
                hover.update(doc, hovered, lsp);
            }
        }
        if hover.belongs_to(widget_id, false) {
            hover.update_variable(doc, parser.as_ref(), debug_state);
            hover.paint(ui, hover_id, &shell_out.base, &doc.buffer, pane_rect, debug_state);
        }
    }
}

/// The quick fixes of the caret's line, and the imports Alt+Enter looks for.
#[expect(clippy::too_many_arguments, reason = "the state `show` threads through, as `show` itself takes it")]
pub(super) fn offer_quick_fixes(
    ui: &egui::Ui,
    widget_id: egui::Id,
    doc: &mut Document,
    parser: &Option<IncrementalParser>,
    old_text: &str,
    completion: &mut Option<CompletionState>,
    code_action_gutter: &mut CodeActionGutter,
    project: Option<&Project>,
    lsp: &mut crate::lsp_state::LspState,
    config_properties: &mut crate::panels::config_properties::ConfigPropertiesState,
    last_error: &mut Option<String>,
    alt_enter_quickfix: bool,
) {
    // Quick-fix intention actions (`PLAN.md` Track 15 Phase 1): re-requests
    // whenever the caret's own line or its diagnostic changes; painting
    // (which needs the gutter's own left edge, not available yet at this
    // point in the frame) happens later, alongside the fold gutter.
    // `text_area::peek_caret` (the *persisted* caret), not `shell_out.
    // caret` — the latter is `None` exactly when the widget isn't focused
    // this exact frame (`ShellOutput::caret`'s own doc comment), which
    // clicking the lightbulb itself below causes: it's a separate `ui.
    // interact` in the same frame, and egui clears the text area's own
    // focus for any click outside its rect. Reading the persisted value
    // instead means the lightbulb survives being clicked, rather than
    // vanishing the instant it's interacted with.
    if let Some(caret) = text_area::peek_caret(ui.ctx(), widget_id) {
        let caret_line = doc.buffer.char_to_line(caret.primary.min(doc.buffer.len_chars()));
        code_action_gutter.update(doc, caret_line, lsp);
    } else {
        code_action_gutter.clear();
    }
    // Alt+Enter (stripped from this frame's queue above) opens the picker for
    // whatever offer `update` just resolved for the caret line, if any, or else
    // for the imports of the name or the operator at the caret.
    if alt_enter_quickfix {
        *completion = None;
        if !code_action_gutter.open_picker()
            && !doc.read_only
            && !lsp.completion_server(doc).knows_the_project()
            && let Some(caret) = text_area::peek_caret(ui.ctx(), widget_id)
        {
            let mut name = crate::widgets::editor::multi_cursor::word_range_at(old_text, caret.primary);
            if name.is_empty() {
                name = crate::widgets::editor::multi_cursor::operator_range_at(old_text, caret.primary);
            }
            if !name.is_empty() {
                code_action_gutter.look_for_imports(doc, doc.buffer.char_to_line(name.start), name);
            }
        }
    }
    if let Some(name) = code_action_gutter.looked_for() {
        let word: String = old_text.chars().skip(name.start).take(name.len()).collect();
        find_imports(code_action_gutter, doc, parser, project, lsp, config_properties, old_text, name);
        if code_action_gutter.looked_for().is_none() && !code_action_gutter.is_picking() {
            crate::errors::report(last_error, msg::no_import_found(&word));
        }
    }
}

/// Where a name is declared or used, and its rename.
#[expect(clippy::too_many_arguments, reason = "the state `show` threads through, as `show` itself takes it")]
pub(super) fn show_places(
    ui: &mut egui::Ui,
    widget_id: egui::Id,
    doc: &mut Document,
    shell_out: &text_area::ShellOutput,
    project: Option<&Project>,
    lsp: &mut crate::lsp_state::LspState,
    goto_definition: &mut GotoDefinitionState,
    peek: &mut PeekState,
    find_references: &mut FindReferencesState,
    rename_box: &mut RenameBox,
    pane_rect: egui::Rect,
) {
    // While Ctrl is held over an identifier the Ctrl+Click below would
    // actually act on, swap the cursor to a pointing hand — the same
    // hovered-span test the click handler itself uses (`hover_pos()`, not
    // `interact_pointer_pos()`, so this reacts to the pointer just resting
    // there, no click needed), giving the same "this is clickable" cue a
    // browser gives over a real hyperlink before Ctrl+Click resolves
    // anywhere. `set_cursor_icon` only takes effect for the rest of this
    // frame — egui resets it to the default every frame — so this has to
    // run on every frame the condition holds, not just once.
    if ui.input(|i| i.modifiers.command)
        && let Some(pos) = shell_out.base.response.hover_pos()
        && crate::widgets::editor::hover::hovered_span(&shell_out.base, &doc.buffer, pos).is_some()
    {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    // Go to definition (`PLAN.md` Track 20 Phase 4): Ctrl+Click an
    // identifier to request `textDocument/definition` and jump there via
    // `pending_navigation` (`app.rs`), the same cross-tab jump primitive
    // the HTTP route map and a clicked compiler-error row both already
    // use. Resolving *which* identifier was clicked reuses `hover`'s own
    // span logic (`hovered_span`) rather than duplicating it — the "is the
    // pointer really on a symbol, not just nearest one" problem is
    // identical either way, just against `interact_pointer_pos()` (the
    // click's own position) instead of `hover_pos()`. `goto_definition`
    // itself only tracks the async request/reply; nothing is painted here.
    if ui.input(|i| i.modifiers.command && i.pointer.primary_clicked())
        && let Some(pos) = shell_out.base.response.interact_pointer_pos()
        && let Some(span) = crate::widgets::editor::hover::hovered_span(&shell_out.base, &doc.buffer, pos)
    {
        let text = doc.buffer.to_string();
        goto_definition.request(doc, char_to_byte(&text, span.start), lsp);
    }
    // The same from the keyboard (F12), of the name at the caret.
    if ui.input(|i| keymap::pressed(i, Action::GoToDefinition))
        && let Some(caret) = text_area::peek_caret(ui.ctx(), widget_id)
    {
        let text = doc.buffer.to_string();
        goto_definition.request(doc, char_to_byte(&text, caret.primary), lsp);
    }

    // Peek definition (`PLAN.md` Track 17 Phase 1): Alt+F12 requests
    // `textDocument/definition` at the current caret and shows the result
    // inline via `peek.paint` below, rather than jumping there — unlike
    // Ctrl+Click above, this never touches `pending_navigation` or opens/
    // switches a tab, so the main editor's own tab and scroll position stay
    // completely undisturbed, exactly the point of a *peek*. `text_area::
    // peek_caret` (not `shell_out.caret`, which is only set on an edit/
    // click this exact frame) is this widget's own "read the persisted
    // caret regardless of what happened this frame" accessor — the same one
    // `alt_click_prior_primary` above already uses for the same reason.
    if ui.input(|i| keymap::pressed(i, Action::PeekDefinition))
        && let Some(caret) = text_area::peek_caret(ui.ctx(), widget_id)
    {
        let text = doc.buffer.to_string();
        peek.request(doc, caret.primary, char_to_byte(&text, caret.primary), lsp);
    }
    peek.update(lsp, doc, project.map(|p| p.root.as_path()));
    peek.paint(
        ui,
        egui::Id::new(("peek_popup", widget_id)),
        &shell_out.base,
        &doc.buffer,
        pane_rect,
    );

    // Find references (`PLAN.md` Track 20 Phase 6): Shift+F12 requests
    // `textDocument/references` at the current caret and lists every hit
    // in a popup (`find_references.paint` below) — same caret-source
    // reasoning as Alt+F12's own Peek definition just above.
    if ui.input(|i| keymap::pressed(i, Action::FindReferences))
        && let Some(caret) = text_area::peek_caret(ui.ctx(), widget_id)
    {
        let text = doc.buffer.to_string();
        find_references.request(doc, caret.primary, char_to_byte(&text, caret.primary), lsp);
    }
    find_references.update(lsp, doc);
    find_references.paint(
        ui,
        egui::Id::new(("find_references_popup", widget_id)),
        &shell_out.base,
        &doc.buffer,
        pane_rect,
    );

    // Rename symbol (`PLAN.md` Track 20 Phase 7): F2 opens an inline "new
    // name" box pre-filled with the identifier under the caret —
    // `rename_box.paint` below renders it and hands a confirmed Enter
    // back through `take_confirmed`, which `app.rs` polls once a frame to
    // actually fire `textDocument/rename` (`crate::rename::RenameState`,
    // an app.rs-level concern since applying the reply's `WorkspaceEdit`
    // can touch files well beyond this one tab).
    if ui.input(|i| keymap::pressed(i, Action::Rename))
        && let Some(caret) = text_area::peek_caret(ui.ctx(), widget_id)
    {
        rename_box.start(doc, caret.primary);
    }
    rename_box.paint(
        ui,
        egui::Id::new(("rename_box", widget_id)),
        &shell_out.base,
        &doc.buffer,
        pane_rect,
    );
}
