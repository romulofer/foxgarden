mod buffer_edits;
mod completing;
mod completion_sources;
mod decorations;
mod events;
mod generating;
mod gutters;
mod highlighting;
mod import_offers;
mod import_path;
mod line_caches;
mod line_commands;
mod navigation;
mod popups;
mod selecting;
mod signatures;
mod type_lookup;
mod typing;

use egui::{Event, FontId, Key};
use fg_core::{Document, Language, Project};
use syntax::IncrementalParser;

use super::auto_edit::CaseConversion;
use super::code_action::CodeActionGutter;
use super::codegen::{
    AccessorKind, GenerateAccessorsDialog, GenerateMethodDialog, GenerateMethodKind, OverrideMethodDialog,
};
use super::completion::CompletionState;
use super::context_menu;
use super::folding;
use super::hover::HoverState;
use super::minimap;
use super::parameter_info::ParameterInfoState;
use super::painting::paint_paused_line_highlight;
use super::peek::PeekState;
use super::references::FindReferencesState;
use super::rename::RenameBox;
use super::run_gutter::RunRequest;
use super::templates::UserTemplates;
use super::text_area;
use super::text_area::Caret;
use crate::keymap::{self, Action};
use crate::shortcut;
use crate::goto_definition::GotoDefinitionState;
use crate::style::fonts::EditorFont;
use crate::style::indent::IndentSettings;
use crate::style::theme;
use crate::style::view::ViewSettings;

pub(in crate::widgets::editor) use buffer_edits::apply_edit;
pub use buffer_edits::record_undo_step;
use events::{KeyboardStash, strip_mutating_events, take_event};
use highlighting::{HighlightSpansKey, highlight_spans_for, highlight_window};
use line_caches::foldable_ranges_for;
pub(in crate::widgets::editor) use navigation::editor_id;
use navigation::editor_id_salt;
pub use navigation::{focus, focused_pane, jump_to, place_caret, select_range};
pub(in crate::widgets::editor) use signatures::types_inherited;
pub(in crate::widgets::editor) use type_lookup::{ParsedFile, StaticMember, TypesByName, read_and_parse};

use completing::{
    follow_popup, import_typed_annotation, open_completion_on_request, open_for_abbreviation, open_for_annotation,
    open_for_config_key,
    open_for_members, open_for_path, open_for_server, open_for_word, press_in_popup,
};
use decorations::{paint_blame, paint_over_text, pin_headers, show_diagnostics};
use generating::{add_accessors, add_method, add_overrides};
use gutters::Gutters;
use line_commands::{
    add_doc_comments, convert_case, copy_whole_line, edit_whole_lines, join_with_next_line, move_or_duplicate_lines,
    sort_or_unique_lines, toggle_comments,
};
use popups::{offer_quick_fixes, paint_completion, show_hover, show_parameter_info, show_places};
use selecting::{
    add_caret_at_click, end_multi_cursor, expand_or_shrink_selection, select_by_clicks, select_next_occurrence,
};
use typing::{
    edit_at_every_caret, press_home, press_tab, take_in_typed, type_around_selection, type_into_written_quotes,
};

/// The one-shot "the user asked for this on the frame it was clicked"
/// requests the Tools/Edit menus raise for the editor to act on.
///
/// A struct rather than five positional parameters (`Option<CaseConversion>`
/// followed by four bare `bool`s) because that run of same-typed arguments
/// was silently mis-threadable: swapping "sort lines" for "unique lines" at
/// any of the ~50 call sites — production or test — compiles cleanly and
/// runs the wrong transform. Named fields make the mistake impossible, and
/// `Default` means a caller that wants none of them says so once.
#[derive(Clone, Copy, Default)]
pub struct EditorRequests {
    pub case_conversion: Option<CaseConversion>,
    pub sort_lines: bool,
    pub unique_lines: bool,
    /// Tools > Generate Doc Comment.
    pub doc_comment: bool,
    pub fold_all: bool,
    pub expand_all: bool,
    /// Edit > Find… / Replace…: opens the find bar, which `panels::tabs`
    /// draws before `show`; `show` itself ignores it.
    pub find: Option<super::find::FindMode>,
}

/// Renders `doc`'s buffer as an editable text area, keeping `parser`'s
/// incremental tree in sync with edits.
/// `parser` is `None` for files with no recognized language (anything other
/// than `.java`/`.kt`) — such files still open and edit normally, they just
/// get plain rendering and no diagnostics; auto-pair/auto-indent/multi-cursor
/// are language-agnostic and keep working regardless.
#[expect(
    clippy::too_many_arguments,
    reason = "each parameter is independently threaded editor-frame state, not a bundle waiting to be a struct — see TECHNICAL_DEBT.md #5 (the 'splitting widget.rs further' entry) for why bundling into a struct isn't a clear win here, and context_menu::show_context_menu's own allowance for the same shape"
)]
pub fn show(
    ui: &mut egui::Ui,
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    // Which editor pane this render is for (`PLAN.md` Track 11): `0` is the
    // only pane when unsplit and the left pane when split; `1` is the right
    // pane. Folded into the widget id so the same file open in both panes gets
    // independent caret/scroll/undo state instead of sharing one.
    pane: usize,
    editor_font: EditorFont,
    font_size: f32,
    indent_settings: IndentSettings,
    view_settings: ViewSettings,
    generate_request: Option<AccessorKind>,
    generate_dialog: &mut Option<GenerateAccessorsDialog>,
    generate_method_request: Option<GenerateMethodKind>,
    generate_method_dialog: &mut Option<GenerateMethodDialog>,
    project: Option<&Project>,
    override_method_request: bool,
    override_method_dialog: &mut Option<OverrideMethodDialog>,
    completion: &mut Option<CompletionState>,
    hover: &mut HoverState,
    parameter_info: &mut ParameterInfoState,
    goto_definition: &mut GotoDefinitionState,
    peek: &mut PeekState,
    requests: EditorRequests,
    last_error: &mut Option<String>,
    pending_input: &mut Vec<Event>,
    cached_clipboard_text: &mut Option<String>,
    custom_templates: &UserTemplates,
    config_properties: &mut crate::panels::config_properties::ConfigPropertiesState,
    lsp: &mut crate::lsp_state::LspState,
    find_references: &mut FindReferencesState,
    rename_box: &mut RenameBox,
    code_action_gutter: &mut CodeActionGutter,
    debug_state: &crate::debug_state::DebugState,
    save_options: &fg_core::SaveOptions,
    // Set to the entry point whose ▶ was clicked this frame, for the caller
    // to turn into a real run — an out-parameter for the same reason
    // `last_error` is one: this function already returns nothing and has
    // several other "tell the caller what the user did" channels of exactly
    // this shape.
    run_request: &mut Option<RunRequest>,
    // Set to the 0-based line whose expect/actual marker was clicked this
    // frame, for the caller to jump from.
    counterpart_request: &mut Option<usize>,
) {
    // Undo/Redo/Select All from the right-click menu (below) can't be
    // driven directly — they're handled entirely *inside* egui's own
    // `TextEdit::show()`, in response to real input events, and that
    // widget's undo history is private state with no other API to trigger
    // it. A click queues the matching key event into `pending_input`
    // instead; since a fresh `InputState` is rebuilt from the platform's
    // raw input every frame (nothing pushed into it survives on its own),
    // draining the queue back in *before* `TextEdit::show()` runs below —
    // right here, at the top of the very next frame after the click — is
    // what makes the queued event arrive as genuine input for that frame,
    // one frame later than a click on anything else in the menu. That's
    // imperceptible, and it means Ctrl+Z and the menu item share the exact
    // same undo stack instead of risking two that quietly disagree.
    // Every shortcut this function intercepts acts on this editor's persisted
    // caret, which exists whether or not the editor has keyboard focus. So
    // while it doesn't, this frame's keyboard events are set aside for the
    // whole call and handed back when it returns (`KeyboardStash`'s drop):
    // without that, Tab typed into the terminal indented the open file,
    // Alt+Up there swapped its lines, and a read-only editor's stripping
    // below swallowed the keystrokes before the terminal ever saw them.
    let keyboard_stash = KeyboardStash::unless_focused(ui, egui::Id::new(editor_id_salt(&doc.path, pane)));

    if !pending_input.is_empty() {
        let events = std::mem::take(pending_input);
        ui.ctx().input_mut(|i| i.events.extend(events));
    }

    // `doc.read_only` blocks every edit path below in one place, rather than
    // adding an individual guard at each of them: stripping the mutating
    // events out of this frame's queue up front means every one of this
    // file's own shortcut interceptions (which all key off specific events
    // still being present in that queue) and `TextEdit::show()`'s own
    // built-in editing both simply find nothing to act on. Read-only
    // navigation — arrow keys, Home/End, PageUp/Down, Escape, click-to-
    // position, drag-to-select, scrolling, Copy, Ctrl+D occurrence select —
    // is untouched, since none of those events are in the blocked set.
    // Deliberately not done via `TextEdit::interactive(false)`: that egui
    // builtin also disables selection entirely ("you cannot interact with
    // the text (neither edit or select it)"), which would break exactly the
    // read-only browsing this feature is meant to still allow.
    if doc.read_only {
        strip_mutating_events(ui);
        // A read-only file can't accept the popup's own insertion anyway
        // — same "no point offering an edit this file can't take" reasoning
        // `generate_request`/`override_method_request` already apply below.
        *completion = None;
    }
    let generate_request = if doc.read_only { None } else { generate_request };
    let generate_method_request = if doc.read_only { None } else { generate_method_request };
    let override_method_request = !doc.read_only && override_method_request;
    let case_conversion_request = if doc.read_only { None } else { requests.case_conversion };
    let sort_lines_request = requests.sort_lines;
    let unique_lines_request = requests.unique_lines;
    let doc_comment_request = !doc.read_only && requests.doc_comment;
    let fold_all_request = requests.fold_all;
    let expand_all_request = requests.expand_all;

    // Mutable: the wrap-selection interception below may replace it with an
    // already-edited version *before* `TextEdit::show()` ever runs, so
    // everything downstream (the layouter's highlighting, the
    // `response.changed()` diff) sees the post-wrap text as its baseline
    // rather than redoing (or fighting with) the edit egui would otherwise
    // apply on its own. Every interception below that produces a new text
    // reassigns this same binding (never a separate copy — a review found
    // two `String`s kept in permanent lockstep here, one of them dead
    // weight), so it's always this frame's current buffer content by the
    // time anything downstream reads it.
    let mut old_text = doc.buffer.to_string();
    // A stable id (rather than the default position-based auto id) keeps
    // this widget's identity — and thus its cursor/selection state — tied
    // to the document, not to where `show` happens to be called from in the
    // ui tree; it also lets tests request focus deterministically. Set via
    // `.id(widget_id)` below, not `.id_salt(id_salt)`: the latter still
    // combines the salt with whichever `Ui` calls `.show()`
    // (`ui.make_persistent_id`), so it silently changes if `show`'s
    // internals end up calling the builder through a different nested
    // `Ui` than before (as happened when the line-number gutter moved the
    // `TextEdit` inside a `ui.horizontal` one level deeper) — the opposite
    // of the position-independence this comment claims. `Id::new` is a
    // pure hash of the salt with no `Ui` involved, so it actually holds.
    // Pane 0 keeps the bare-path id so `jump_to`/`set_caret` (which target the
    // primary pane) still resolve to it and a single-pane editor's persisted
    // caret is byte-for-byte unchanged; a second pane on the same file gets a
    // distinct id (a NUL separator can't collide with any real path byte) so
    // the two panes don't share one caret/scroll/undo history.
    let id_salt = editor_id_salt(&doc.path, pane);
    let widget_id = egui::Id::new(&id_salt);

    // A click outside the editor ends multi-cursor mode only once it is over
    // and left no menu open (see where the flag is set below): a menu command
    // must still see the carets it was chosen for. Generate Doc Comment is the
    // one that acts on all of them; the others act on the primary alone.
    let collapse_after_click = widget_id.with("collapse_after_click");
    if ui.data(|d| d.get_temp::<bool>(collapse_after_click)).is_some() {
        let click_is_over = !egui::Popup::is_any_open(ui.ctx()) && !ui.input(|i| i.pointer.any_down());
        let single_cursor_command = generate_request.is_some()
            || generate_method_request.is_some()
            || override_method_request
            || case_conversion_request.is_some()
            || sort_lines_request
            || unique_lines_request;
        if !doc_comment_request && (click_is_over || single_cursor_command) {
            doc.extra_selections.clear();
        }
        if doc_comment_request || doc.extra_selections.is_empty() {
            ui.data_mut(|d| d.remove::<bool>(collapse_after_click));
        }
    }

    let multi_cursor_active_at_start = !doc.extra_selections.is_empty();

    // `text_area::set_caret` only takes effect on the *next* `show`, so
    // every path below that wants to override the widget's post-frame
    // caret/selection just records the target here, and a single
    // `set_caret` call happens at the very end — the same "collect, apply
    // once" shape `TextEditState::store`'s once-per-frame constraint used
    // to force.
    let mut manual_caret: Option<Caret> = None;

    // The imports of completion items accepted a moment ago, when their server
    // only gives them on request. Applied ahead of everything else this frame,
    // with every caret moved along, so typing goes on where it was.
    while !doc.read_only
        && let Some(resolved) = lsp.take_resolved_completion(&doc.path, &old_text)
    {
        apply_edit(ui.ctx(), widget_id, doc, parser, &old_text, &resolved.new_text);
        for pane in 0..2 {
            text_area::map_caret(ui.ctx(), editor_id(&doc.path, pane), |offset| resolved.map_offset(offset));
        }
        for selection in &mut doc.extra_selections {
            *selection = resolved.map_offset(selection.start)..resolved.map_offset(selection.end);
        }
        // A popup opened since counts from the old text; the next character
        // typed opens it again.
        *completion = None;
        old_text = resolved.new_text;
    }

    if !multi_cursor_active_at_start && !doc.read_only {
        open_completion_on_request(
            ui,
            widget_id,
            doc,
            parser,
            project,
            lsp,
            config_properties,
            completion,
            &old_text,
            custom_templates,
        );
    }

    // Escape closes the completion popup first when both are open.
    if completion.is_none()
        && parameter_info.is_visible_in(widget_id)
        && take_event(ui, |e| matches!(e, Event::Key { key: Key::Escape, pressed: true, .. })).is_some()
    {
        parameter_info.clear();
    }
    let mut opens_parameter_info =
        !multi_cursor_active_at_start && ui.input(|i| keymap::pressed(i, Action::ParameterInfo));

    // The keys of the open quick-fix picker, before anything else sees them.
    if code_action_gutter.is_picking() {
        let is_picker_key = |e: &Event| {
            let Event::Key { key, pressed: true, modifiers, .. } = e else { return false };
            modifiers.is_none() && matches!(key, Key::ArrowUp | Key::ArrowDown | Key::Enter | Key::Tab | Key::Escape)
        };
        if let Some(Event::Key { key, .. }) = take_event(ui, is_picker_key) {
            code_action_gutter.press(key);
        }
    }

    if !multi_cursor_active_at_start {
        press_in_popup(
            ui,
            widget_id,
            doc,
            parser,
            lsp,
            completion,
            &mut old_text,
            &mut manual_caret,
            &mut opens_parameter_info,
            project,
            config_properties,
            custom_templates,
        );
        type_around_selection(ui, widget_id, doc, parser, &mut old_text, &mut manual_caret);
        type_into_written_quotes(ui, widget_id, doc, parser, &mut old_text, &mut manual_caret);
        press_tab(
            ui,
            widget_id,
            doc,
            parser,
            &mut old_text,
            &mut manual_caret,
            custom_templates,
            indent_settings,
        );
        move_or_duplicate_lines(ui, widget_id, doc, parser, &mut old_text, &mut manual_caret);
        let has_edited = edit_whole_lines(ui, widget_id, doc, parser, &mut old_text, &mut manual_caret, indent_settings)
            || copy_whole_line(ui, widget_id, doc, parser, &mut old_text, &mut manual_caret);
        if has_edited {
            // It counts from a place in the text before.
            *completion = None;
        }
        if !ui.input(|i| shortcut::pressed(i, Key::Home, |held| held.command)) {
            press_home(ui, widget_id, &old_text, &mut manual_caret);
        }
        toggle_comments(ui, widget_id, doc, parser, &mut old_text, &mut manual_caret);
        convert_case(
            ui,
            widget_id,
            doc,
            parser,
            &mut old_text,
            &mut manual_caret,
            case_conversion_request,
            last_error,
        );
    } else {
        edit_at_every_caret(ui, widget_id, doc, parser, &mut old_text, &mut manual_caret);
    }

    if !multi_cursor_active_at_start && !doc.read_only && (sort_lines_request || unique_lines_request) {
        sort_or_unique_lines(
            ui,
            widget_id,
            doc,
            parser,
            &mut old_text,
            &mut manual_caret,
            sort_lines_request,
        );
    }

    let take_focus = doc_comment_request
        && add_doc_comments(ui, widget_id, doc, parser, &mut old_text, &mut manual_caret, last_error);

    if !multi_cursor_active_at_start {
        expand_or_shrink_selection(ui, widget_id, &id_salt, parser, &old_text, &mut manual_caret);
    }

    // Code folding (`PLAN.md` Track 10): recomputed fresh every frame from the
    // live tree — cheap, and it means an edit that changes the tree's shape
    // needs no separate reconciliation pass, see `Document::folded_lines`'s
    // doc comment — then narrowed to just the currently-collapsed ones as
    // the line-space hidden-range list `text_area`'s `FoldMap` skips.
    // Those on screen, unless some are collapsed: what is on screen follows
    // from which ones, wherever in the file they are.
    let font_id = FontId::new(font_size, editor_font.family());
    let needs_all_folds = fold_all_request || !doc.folded_lines.is_empty();
    let unfolded_window = (!needs_all_folds)
        .then(|| highlight_window(ui, widget_id, doc, &font_id, view_settings.word_wrap, &[], &old_text));
    let (folds, has_folds) =
        foldable_ranges_for(ui, widget_id, parser.as_ref(), doc.buffer.revision(), &old_text, unfolded_window.as_ref());
    if fold_all_request {
        folding::fold_all(&folds, &mut doc.folded_lines);
    }
    if expand_all_request {
        folding::expand_all(&mut doc.folded_lines);
    }
    let hidden = folding::hidden_ranges(&doc.buffer, &folds, &doc.folded_lines);

    // The quick fixes of a wrong import need no server.
    let is_checked_here = !doc.read_only && doc.language.is_some_and(|language| config_properties.type_library.has_types_of(language));
    let gutters = Gutters::measure(ui, widget_id, doc, parser, &old_text, lsp, is_checked_here, folds, has_folds, editor_font, font_size);
    let gutter_width = gutters.gutter_width;

    // `text_area` shapes with real per-token colors (`HighlightSpan`) instead
    // of egui's own `layouter` closure — resolved here (against `old_text`'s
    // *not-yet-reparsed-this-frame* tree, the same timing the old layouter
    // read `parser` at, since it ran inside the same `TextEdit::show()` call
    // that any of this frame's own edits land in too) rather than inside
    // `text_area`, which stays decoupled from `syntax`/`theme` on purpose.
    let dark_mode = ui.visuals().dark_mode;
    // Only the visible window is highlighted (see `highlight_window`) —
    // the query is the expensive part of a keystroke on a large file, and
    // the rows outside the viewport are never shaped, so their colors
    // aren't needed.
    let (_, highlight_range) = match unfolded_window {
        Some(window) if hidden.is_empty() => window,
        _ => highlight_window(ui, widget_id, doc, &font_id, view_settings.word_wrap, &hidden, &old_text),
    };
    let spans = highlight_spans_for(
        ui,
        widget_id,
        parser.as_ref(),
        &old_text,
        HighlightSpansKey {
            revision: doc.buffer.revision(),
            byte_range: highlight_range,
            dark_mode,
            with_punctuation: view_settings.color_punctuation,
        },
    );
    let text_color = theme::default_text(dark_mode);
    if view_settings.show_minimap {
        let row_height = ui.fonts_mut(|fonts| fonts.row_height(&font_id));
        let (ctx, lines) = (ui.ctx().clone(), doc.buffer.len_lines());
        minimap::follow(ui, widget_id, row_height, |line| {
            text_area::rows_above(&ctx, widget_id, view_settings.word_wrap, &hidden, lines, line)
        });
    }

    // Alt+Click adds a bare secondary cursor at the click position without
    // disturbing the primary one — captured here, *before* the widget's own
    // `show` runs, since that call's own internal click handling
    // unconditionally moves the primary cursor to wherever was just
    // clicked (Alt held or not — it doesn't know the difference). Holding
    // onto the primary selection as it stood right before that happens is
    // what lets the block below restore it afterward. `i.pointer.
    // primary_clicked()` is the cheap pre-check (mirrors `wrap_selection`'s
    // `has_candidate_keystroke` above: don't pay for a persisted-caret load
    // on every idle/non-click frame) — the actual click position comes from
    // `shell_out.base.response.interact_pointer_pos()` once it exists, below.
    let alt_click_prior_primary = if ui.input(|i| i.modifiers.alt && i.pointer.primary_clicked()) {
        text_area::peek_caret(ui.ctx(), widget_id)
    } else {
        None
    };

    // The gutter and the text field are laid out side by side, in that
    // order, inside one `horizontal` — that's what shifts the editor right
    // to make room, and what gives `paint_line_numbers` (called once
    // `shell_out` is available, alongside the other overlay painting below)
    // the gutter's left edge to right-align digits against. Both live
    // inside the *same* `ScrollArea` call site (`panels::tabs::show`), so
    // they scroll together as one unit rather than independently.
    // Quick-fix keyboard trigger ("clicking it, or a keyboard shortcut
    // with the cursor on that line"): Alt+Enter opens the
    // same picker the gutter lightbulb does — IntelliJ's own intention-action
    // key. The Enter event is pulled out of this frame's queue here, *before*
    // `text_area::show_interactive` below would otherwise insert a newline
    // for it (`is_mutating_event`'s Enter arm deliberately ignores modifiers,
    // so an un-stripped Alt+Enter would drop a blank line in). Whether the
    // caret line actually has an offer to show is decided later, once
    // `code_action_gutter.update` has run — the same one-frame lifecycle the
    // lightbulb itself has; the popup is opened there (`open_picker`).
    let alt_enter_quickfix = keymap::take(ui, Action::QuickFix);

    let horizontal_response = ui.horizontal(|ui| {
        let gutter_left = ui.cursor().left();
        ui.add_space(gutter_width);
        let out = text_area::show_interactive(
            ui,
            widget_id,
            &doc.buffer,
            doc.buffer.revision(),
            &old_text,
            font_id,
            text_color,
            doc.read_only,
            &spans,
            &hidden,
            view_settings.word_wrap,
            view_settings.cursor_blink,
        );
        (out, gutter_left)
    });
    // The bounding rect of the whole gutter+text row, captured before
    // `shell_out` is destructured further below — used to redraw the
    // focus-aware border `egui::TextEdit` painted around itself for free,
    // lost when this widget replaced it (`PLAN.md` Track 19) with the
    // virtualized `text_area::show_interactive` shell, which paints only
    // rows/caret and never a frame.
    let editor_rect = horizontal_response.response.rect;
    // What of the editor is on screen, which is where its popups must fit. The
    // text's own rect ends with the last line of a short file and goes on past
    // the screen in a long one.
    let pane_rect = ui.clip_rect();
    let (mut shell_out, gutter_left) = horizontal_response.inner;

    if view_settings.show_minimap
        && let Some((first, _)) = shell_out.base.row_galleys.first()
        && let Some((last, _)) = shell_out.base.row_galleys.last()
    {
        minimap::report_shown(ui.ctx(), widget_id, *first..last + 1);
    }

    let text_changed_this_frame = shell_out.new_text.is_some();
    if let Some(raw_new_text) = shell_out.new_text.take() {
        take_in_typed(
            ui,
            widget_id,
            doc,
            parser,
            &mut old_text,
            &mut manual_caret,
            indent_settings,
            raw_new_text,
            shell_out.caret.map(|c| c.primary),
            multi_cursor_active_at_start,
        );
    }

    follow_popup(
        ui,
        doc,
        parser,
        completion,
        &old_text,
        &shell_out,
        project,
        lsp,
        config_properties,
        text_changed_this_frame,
        multi_cursor_active_at_start,
    );
    let is_config_file_language = matches!(doc.language, Some(Language::Properties) | Some(Language::Yaml));
    let may_complete = !multi_cursor_active_at_start && !doc.read_only && text_changed_this_frame;
    let in_module_path = may_complete
        && open_for_path(ui, doc, parser, completion, &old_text, &shell_out);
    if may_complete && !in_module_path {
        open_for_server(ui, doc, parser, completion, &old_text, &shell_out, &manual_caret, lsp);
        if !is_config_file_language {
            open_for_word(
                ui,
                doc,
                parser,
                completion,
                &old_text,
                &shell_out,
                project,
                lsp,
                config_properties,
                custom_templates,
            );
        }
    }
    if may_complete && is_config_file_language {
        open_for_config_key(ui, doc, completion, &old_text, &shell_out, project, config_properties);
    }

    // Before a `.` is typed, so that it finds the library open.
    if text_changed_this_frame
        && !doc.read_only
        && let Some(language) = doc.language
    {
        let has_no_server = lsp.completion_server(doc) == crate::lsp_state::CompletionServer::Absent;
        config_properties.type_library.ensure_opened(language, has_no_server);
        if let Some(project) = project {
            config_properties.free_members.refresh(language, project, !lsp.completion_server(doc).knows_the_project());
        }
    }

    super::missing_imports::mark(ui.ctx(), doc, parser.as_ref(), project, lsp, config_properties, &old_text);

    // Without a key too: what a `.` was typed after may be known only now.
    if !multi_cursor_active_at_start && !doc.read_only && !in_module_path {
        open_for_members(
            ui,
            doc,
            parser,
            completion,
            &old_text,
            &shell_out,
            project,
            lsp,
            config_properties,
        );
    }
    if may_complete && !in_module_path && !is_config_file_language {
        open_for_abbreviation(ui, doc, parser, completion, &old_text, &shell_out, &manual_caret, indent_settings);
    }
    if may_complete {
        open_for_annotation(ui, doc, parser, completion, &old_text, &shell_out, lsp);
        import_typed_annotation(
            ui,
            widget_id,
            doc,
            parser,
            &mut old_text,
            &mut manual_caret,
            completion,
            &shell_out,
        );
    }

    if let Some(prior_primary) = alt_click_prior_primary {
        add_caret_at_click(ui, doc, &mut manual_caret, &shell_out, prior_primary);
    }

    let selects_next = [Action::SelectNextOccurrence, Action::SelectNextOccurrenceMatchingCase];
    let selects_next = ui.input(|i| selects_next.into_iter().any(|action| keymap::pressed(i, action)));
    if selects_next {
        select_next_occurrence(ui, doc, &mut manual_caret, &shell_out);
    }

    join_with_next_line(ui, widget_id, doc, parser, &mut old_text, &mut manual_caret, &shell_out);

    select_by_clicks(ui, &old_text, &mut manual_caret, &shell_out);

    add_accessors(
        ui,
        widget_id,
        doc,
        parser,
        &mut old_text,
        &mut manual_caret,
        last_error,
        indent_settings,
        generate_request,
        generate_dialog,
    );

    add_method(
        ui,
        widget_id,
        doc,
        parser,
        &mut old_text,
        &mut manual_caret,
        last_error,
        indent_settings,
        generate_method_request,
        generate_method_dialog,
    );

    add_overrides(
        ui,
        widget_id,
        doc,
        parser,
        &mut old_text,
        &mut manual_caret,
        last_error,
        indent_settings,
        project,
        lsp,
        config_properties,
        override_method_request,
        override_method_dialog,
    );

    // Right-click context menu: see `context_menu::show_context_menu`.
    // `shell_out.caret` is copied out before calling it so that function
    // doesn't need to borrow `shell_out` at all — `Caret` is `Copy`, so this
    // costs nothing.
    context_menu::show_context_menu(
        &shell_out.base.response,
        widget_id,
        doc,
        parser,
        shell_out.caret,
        &mut old_text,
        &mut manual_caret,
        pending_input,
        last_error,
        cached_clipboard_text,
        save_options,
    );

    if !doc.extra_selections.is_empty() && !selects_next {
        end_multi_cursor(ui, doc, editor_rect, collapse_after_click);
    }

    let completion_id = paint_completion(ui, widget_id, doc, completion, &old_text, &shell_out, lsp, pane_rect);

    // What the call at the caret takes. The caret is where it will be: an
    // accepted completion or an edit of this frame's may have moved it.
    opens_parameter_info |= !multi_cursor_active_at_start
        && !doc.read_only
        && text_changed_this_frame
        && ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Text(s) if s == "(" || s == ",")));
    show_parameter_info(
        ui,
        widget_id,
        doc,
        parser,
        &old_text,
        &manual_caret,
        &shell_out,
        parameter_info,
        project,
        lsp,
        config_properties,
        opens_parameter_info,
        completion_id,
        pane_rect,
    );

    show_hover(
        ui,
        widget_id,
        doc,
        parser,
        &shell_out,
        hover,
        lsp,
        debug_state,
        pane_rect,
        completion_id.is_some() || code_action_gutter.is_picking(),
    );

    offer_quick_fixes(
        ui,
        widget_id,
        doc,
        parser,
        &old_text,
        completion,
        code_action_gutter,
        project,
        lsp,
        config_properties,
        last_error,
        alt_enter_quickfix,
    );

    show_places(
        ui,
        widget_id,
        doc,
        &shell_out,
        project,
        lsp,
        goto_definition,
        peek,
        find_references,
        rename_box,
        pane_rect,
    );

    paint_over_text(ui, widget_id, doc, parser, &old_text, &shell_out, view_settings, indent_settings);

    show_diagnostics(ui, widget_id, doc, &old_text, &mut manual_caret, &shell_out);

    gutters.paint_lines(ui, &shell_out, doc, gutter_left, dark_mode);

    if view_settings.show_inline_blame {
        paint_blame(ui, doc, &shell_out, editor_font, font_size, dark_mode);
    }

    gutters.show_marks(
        ui,
        &shell_out,
        widget_id,
        &id_salt,
        doc,
        code_action_gutter,
        run_request,
        counterpart_request,
        gutter_left,
        pane_rect,
        dark_mode,
    );

    // The debuggee's own paused line (`PLAN.md` Track 23 Phase 2) — only
    // painted for the document it's actually paused in, matching the path
    // `DebugState::paused_location` reports.
    if let Some((paused_path, paused_line)) = debug_state.paused_location()
        && paused_path == doc.path
    {
        paint_paused_line_highlight(ui, &shell_out.base, paused_line, dark_mode);
    }

    if view_settings.show_sticky_scroll {
        pin_headers(ui, doc, parser, &old_text, &shell_out, editor_font, font_size);
    }

    // Redraws the border `egui::TextEdit` used to paint around itself —
    // highlighted while focused, subdued otherwise — same stroke choice
    // `TextEdit`'s own frame logic makes (`ui.visuals().selection.stroke`
    // focused, `widgets.inactive.bg_stroke` otherwise), so swapping to the
    // virtualized shell didn't also silently drop this cue that the pane is
    // (or isn't) the one keystrokes go to. Painted last so it isn't drawn
    // over by sticky scroll or any other overlay above.
    if view_settings.show_editor_outline {
        let stroke = if shell_out.caret.is_some() {
            ui.visuals().selection.stroke
        } else {
            ui.visuals().widgets.inactive.bg_stroke
        };
        // `Inside`, not `Outside`: the top and left edges of `editor_rect`
        // sit exactly on the surrounding `ScrollArea`/`horizontal`'s own
        // clip rect, so a stroke drawn *outside* those edges (half past the
        // boundary) was silently clipped away there — only the bottom/right
        // edges (with slack beyond them) ever showed up.
        ui.painter().rect_stroke(
            editor_rect,
            ui.visuals().widgets.inactive.corner_radius,
            stroke,
            egui::StrokeKind::Inside,
        );
    }

    // Auto-indent inserts content *before* where the widget placed the
    // cursor (unlike auto-pair, which only ever inserts after it), so the
    // cursor needs to be pushed forward past the inserted indentation
    // manually. The multi-cursor paths above reuse the same mechanism to
    // land the primary cursor after a multi-edit or a Ctrl+D word/
    // occurrence jump.
    // Last, because a click on a menu takes the focus away from the text area
    // when it is drawn.
    if take_focus {
        ui.memory_mut(|mem| mem.request_focus(widget_id));
    }
    if let Some(caret) = manual_caret {
        text_area::set_caret(ui.ctx(), widget_id, caret);
    }

    // The box has the keyboard while it is open, so what was held back from the
    // text area has to be there again.
    drop(keyboard_stash);
    if rename_box.paint(ui, egui::Id::new(("rename_box", widget_id)), &shell_out.base, &doc.buffer, pane_rect) {
        ui.memory_mut(|mem| mem.request_focus(widget_id));
    }
}

#[cfg(test)]
#[path = "diagnostic_navigation_test.rs"]
mod diagnostic_navigation_test;

#[cfg(test)]
mod widget_test;
