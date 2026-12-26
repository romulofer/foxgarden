//! Find and replace in the open file (Ctrl+F / Ctrl+H): a bar above the
//! editor pane holds the query, every match in the painted rows is
//! highlighted, and Enter / Shift+Enter (or F3 / Shift+F3) select the next /
//! previous one. Its replace row (Ctrl+H, or the bar's chevron) replaces the
//! selected match and moves on, or every match at once.
//!
//! The bar is drawn by `panels::tabs` *before* `editor::show`, not inside
//! it: `show` sets aside every keyboard event while its own text area lacks
//! focus (`KeyboardStash`), which would starve a text field drawn there.
//! The state lives in the context's temp data under the editor's own id, so
//! each open file (and each split pane) keeps its own query, and nothing new
//! is threaded through `show`'s parameter list.
//!
//! Matches are recomputed only when the query, an option or the buffer
//! revision changes, never on an idle frame; painting binary-searches them
//! down to the rows the text area shaped. A replacement goes through
//! `widget::apply_edit`, so it reparses and is one undo step, replace-all
//! included.

use std::ops::Range;
use std::sync::Arc;

use egui::{Event, Key, Modifiers};
use fg_core::{Document, TextBuffer};
use fg_i18n::{msg, t};
use regex::{Regex, RegexBuilder};
use syntax::IncrementalParser;

use super::text_area::{self, Caret, TextAreaOutput};
use crate::shortcut;
use crate::style::{icons, theme};

/// What a request to open the bar shows: the query alone, or the replace
/// row under it as well.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindMode {
    Find,
    Replace,
}

/// The bar's toggles: how the query is matched.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct FindOptions {
    pub case_sensitive: bool,
    pub whole_word: bool,
    /// The query is a regular expression (`regex` crate syntax, `^`/`$` per
    /// line), and the replacement may use its groups (`$1`, `${name}`) and
    /// `\n`/`\t`.
    pub regex: bool,
}

#[derive(Clone, Default)]
struct FindState {
    open: bool,
    replace_open: bool,
    query: String,
    replacement: String,
    options: FindOptions,
    cache: Option<CachedMatches>,
    /// The field opening the bar focused, focused again on the next frame:
    /// opened from a menu or the palette, the click's release makes an egui
    /// text field give its focus up on the frame it was requested.
    focus_again: Option<egui::Id>,
}

#[derive(Clone)]
struct CachedMatches {
    revision: u64,
    query: String,
    options: FindOptions,
    matches: Arc<Vec<Range<usize>>>,
    /// The query, with the regex option on, does not compile.
    invalid: bool,
}

impl FindState {
    /// Every match of the query in the buffer, as sorted char ranges.
    /// `text` is called only when the cached answer is stale.
    fn matches(&mut self, revision: u64, text: impl FnOnce() -> String) -> Arc<Vec<Range<usize>>> {
        if self.query.is_empty() {
            return Arc::default();
        }
        if let Some(cached) = &self.cache
            && cached.revision == revision
            && cached.options == self.options
            && cached.query == self.query
        {
            return cached.matches.clone();
        }
        let found = find_matches(&text(), &self.query, self.options);
        let invalid = found.is_none();
        let matches = Arc::new(found.unwrap_or_default());
        self.cache = Some(CachedMatches {
            revision,
            query: self.query.clone(),
            options: self.options,
            matches: matches.clone(),
            invalid,
        });
        matches
    }

    /// Whether the last `matches` call found the query to be a regex that
    /// does not compile.
    fn invalid_regex(&self) -> bool {
        self.cache
            .as_ref()
            .is_some_and(|c| c.invalid && c.query == self.query && c.options == self.options)
    }
}

fn state_id(editor_id: egui::Id) -> egui::Id {
    editor_id.with("find_state")
}

/// The query field's id: the editor's own id plus a fixed suffix, so tests
/// and the bar agree on it without sharing state.
pub(super) fn query_id(editor_id: egui::Id) -> egui::Id {
    editor_id.with("find_query")
}

/// The replacement field's id, on the same scheme as `query_id`.
pub(super) fn replacement_id(editor_id: egui::Id) -> egui::Id {
    editor_id.with("find_replacement")
}

fn load(ctx: &egui::Context, editor_id: egui::Id) -> Option<FindState> {
    ctx.data(|d| d.get_temp::<FindState>(state_id(editor_id)))
}

fn store(ctx: &egui::Context, editor_id: egui::Id, state: FindState) {
    ctx.data_mut(|d| d.insert_temp(state_id(editor_id), state));
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The compiled query for the regex option, or `None` when it does not
/// compile. `^`/`$` match at every line, as in other editors.
fn build_regex(query: &str, case_sensitive: bool) -> Option<Regex> {
    RegexBuilder::new(query)
        .case_insensitive(!case_sensitive)
        .multi_line(true)
        .build()
        .ok()
}

/// Every non-overlapping, non-empty occurrence of `query` in `text`, as char
/// ranges in ascending order; `None` when the regex option is on and the
/// query does not compile. `whole_word` keeps only those not touching an
/// identifier character (`alnum` or `_`) on either side.
pub(super) fn find_matches(text: &str, query: &str, options: FindOptions) -> Option<Vec<Range<usize>>> {
    if query.is_empty() {
        return Some(Vec::new());
    }
    if options.regex {
        regex_matches(text, query, options)
    } else {
        Some(literal_matches(text, query, options))
    }
}

fn regex_matches(text: &str, query: &str, options: FindOptions) -> Option<Vec<Range<usize>>> {
    let regex = build_regex(query, options.case_sensitive)?;
    let mut chars = CharCounter::new(text);
    let mut found = Vec::new();
    for m in regex.find_iter(text) {
        // An empty match (`^`, `a*`) selects nothing and replaces nothing.
        if m.is_empty() {
            continue;
        }
        if options.whole_word
            && (text[..m.start()].chars().next_back().is_some_and(is_word)
                || text[m.end()..].chars().next().is_some_and(is_word))
        {
            continue;
        }
        let start = chars.at(m.start());
        found.push(start..chars.at(m.end()));
    }
    Some(found)
}

fn literal_matches(text: &str, query: &str, options: FindOptions) -> Vec<Range<usize>> {
    let needle: Vec<char> = query.chars().collect();
    let haystack: Vec<char> = text.chars().collect();
    let same = |a: char, b: char| {
        a == b
            || (!options.case_sensitive
                && if a.is_ascii() && b.is_ascii() {
                    a.eq_ignore_ascii_case(&b)
                } else {
                    a.to_lowercase().eq(b.to_lowercase())
                })
    };

    let mut found = Vec::new();
    let mut start = 0;
    while start + needle.len() <= haystack.len() {
        let end = start + needle.len();
        let hit = haystack[start..end].iter().zip(&needle).all(|(&a, &b)| same(a, b))
            && (!options.whole_word
                || ((start == 0 || !is_word(haystack[start - 1]))
                    && (end == haystack.len() || !is_word(haystack[end]))));
        if hit {
            found.push(start..end);
            start = end;
        } else {
            start += 1;
        }
    }
    found
}

/// Turns ascending byte offsets into char offsets in one pass over `text`.
struct CharCounter<'a> {
    text: &'a str,
    byte: usize,
    chars: usize,
}

impl<'a> CharCounter<'a> {
    fn new(text: &'a str) -> Self {
        Self { text, byte: 0, chars: 0 }
    }

    /// The char offset of `byte`, which must not be before the last one asked.
    fn at(&mut self, byte: usize) -> usize {
        self.chars += self.text[self.byte..byte].chars().count();
        self.byte = byte;
        self.chars
    }
}

/// The byte ranges of ascending char ranges in `text`, in one pass.
fn to_byte_ranges(text: &str, ranges: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut offsets = text.char_indices().map(|(byte, _)| byte).chain(std::iter::once(text.len()));
    let mut next_char = 0;
    let mut last = 0;
    let mut byte_of = |char_idx: usize| {
        while next_char <= char_idx {
            last = offsets.next().unwrap_or(text.len());
            next_char += 1;
        }
        last
    };
    ranges.iter().map(|r| byte_of(r.start)..byte_of(r.end)).collect()
}

/// `\n`, `\t` and `\\` in a regex-mode replacement, as other editors read
/// them; any other backslash stays as typed.
pub fn unescape_replacement(replacement: &str) -> String {
    let mut out = String::with_capacity(replacement.len());
    let mut chars = replacement.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// What replaces the match at `bytes`: `replacement` as typed, or with a
/// regex, with that match's groups expanded into it.
fn replacement_for(text: &str, bytes: Range<usize>, regex: Option<&Regex>, replacement: &str) -> String {
    let captures = regex
        .and_then(|r| r.captures_at(text, bytes.start))
        .filter(|c| c.get_match().range() == bytes);
    match captures {
        Some(captures) => {
            let mut out = String::new();
            captures.expand(replacement, &mut out);
            out
        }
        None => replacement.to_owned(),
    }
}

/// `text` with each of `matches` (ascending char ranges, as `find_matches`
/// returns them for `query` and `options`) replaced, and the char range
/// each replacement ended up at.
pub(super) fn replace_matches(
    text: &str,
    matches: &[Range<usize>],
    query: &str,
    options: FindOptions,
    replacement: &str,
) -> (String, Vec<Range<usize>>) {
    let (regex, replacement) = if options.regex {
        (build_regex(query, options.case_sensitive), unescape_replacement(replacement))
    } else {
        (None, replacement.to_owned())
    };
    let mut out = String::with_capacity(text.len());
    let mut placed = Vec::with_capacity(matches.len());
    let mut last = 0;
    // How far the chars after the edits so far have moved.
    let mut shift: isize = 0;
    for (bytes, chars) in to_byte_ranges(text, matches).into_iter().zip(matches) {
        out.push_str(&text[last..bytes.start]);
        let inserted = replacement_for(text, bytes.clone(), regex.as_ref(), &replacement);
        let start = chars.start.saturating_add_signed(shift);
        let len = inserted.chars().count();
        placed.push(start..start + len);
        shift += len as isize - chars.len() as isize;
        out.push_str(&inserted);
        last = bytes.end;
    }
    out.push_str(&text[last..]);
    (out, placed)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    /// The first match starting at or after the selection's end.
    Next,
    /// The last match ending at or before the selection's start.
    Previous,
    /// The first match starting at or after the selection's start: while
    /// typing, so a match the selection already covers stays selected as
    /// the query grows.
    FromSelectionStart,
}

/// Which match `step` lands on from `selection`, wrapping around either end.
pub(super) fn target(matches: &[Range<usize>], selection: Range<usize>, step: Step) -> Option<Range<usize>> {
    if matches.is_empty() {
        return None;
    }
    let index = match step {
        Step::Next => matches.partition_point(|m| m.start < selection.end) % matches.len(),
        Step::FromSelectionStart => matches.partition_point(|m| m.start < selection.start) % matches.len(),
        Step::Previous => matches
            .partition_point(|m| m.end <= selection.start)
            .checked_sub(1)
            .unwrap_or(matches.len() - 1),
    };
    Some(matches[index].clone())
}

/// The 0-based position of the match `selection` covers exactly, if any.
pub(super) fn current_index(matches: &[Range<usize>], selection: &Range<usize>) -> Option<usize> {
    let index = matches.partition_point(|m| m.start < selection.start);
    matches.get(index).filter(|m| *m == selection).map(|_| index)
}

/// What is selected in `doc`'s editor (the focused pane's, else the first's), in
/// chars; empty at the caret where nothing is.
fn selection_of(ctx: &egui::Context, doc: &Document) -> Option<Range<usize>> {
    let pane = super::focused_pane(ctx, &doc.path).unwrap_or(0);
    Some(text_area::peek_caret(ctx, super::widget::editor_id(&doc.path, pane))?.range())
}

/// The first and the last line of what is selected in `doc`'s editor, the
/// caret's own where nothing is, for every caret there is.
pub fn selected_lines(ctx: &egui::Context, doc: &Document) -> Option<Vec<(usize, usize)>> {
    Some(lines_of_carets(doc, selection_of(ctx, doc)?))
}

/// The lines of `selection`, the first caret's, and of the other carets', from
/// top to bottom. Those that meet are one.
pub(super) fn lines_of_carets(doc: &Document, selection: Range<usize>) -> Vec<(usize, usize)> {
    let selections = std::iter::once(selection).chain(doc.extra_selections.iter().cloned());
    let mut all: Vec<(usize, usize)> = selections.map(|selection| lines_of(doc, selection)).collect();
    all.sort_unstable();
    let mut apart: Vec<(usize, usize)> = Vec::with_capacity(all.len());
    for (first, last) in all {
        match apart.last_mut() {
            Some(before) if first <= before.1 + 1 => before.1 = before.1.max(last),
            _ => apart.push((first, last)),
        }
    }
    apart
}

/// The first and the last line of `selection`, in chars. One that ends where a
/// line begins has nothing of that line.
fn lines_of(doc: &Document, selection: Range<usize>) -> (usize, usize) {
    let line_of = |offset: usize| doc.buffer.char_to_line(offset.min(doc.buffer.len_chars()));
    let first = line_of(selection.start);
    let last = if selection.is_empty() { first } else { line_of(selection.end - 1) };
    (first, last)
}

/// The text selected in `doc`'s editor (the focused pane's, else the
/// first's) when it lies on one line: what find in files starts from.
pub fn single_line_selection(ctx: &egui::Context, doc: &Document) -> Option<String> {
    let selection = selection_of(ctx, doc)?;
    (!selection.is_empty() && doc.buffer.char_to_line(selection.start) == doc.buffer.char_to_line(selection.end))
        .then(|| doc.buffer.slice(selection).to_string())
}

/// Removes a press of `key` with exactly `modifiers` from this frame's
/// events; true when there was one.
fn take_key(ui: &egui::Ui, key: Key, modifiers: Modifiers) -> bool {
    ui.input_mut(|i| {
        let position = i.events.iter().position(|e| {
            matches!(e, Event::Key { key: k, pressed: true, modifiers: m, .. } if *k == key && m.matches_exact(modifiers))
        });
        position.map(|p| i.events.remove(p)).is_some()
    })
}

/// Focuses a field of the bar with its whole text selected, so typing
/// replaces what was there.
fn focus_field(ctx: &egui::Context, field_id: egui::Id, chars: usize) {
    let mut text_state = egui::text_edit::TextEditState::load(ctx, field_id).unwrap_or_default();
    text_state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
        egui::text::CCursor::new(0),
        egui::text::CCursor::new(chars),
    )));
    text_state.store(ctx, field_id);
    ctx.memory_mut(|m| m.request_focus(field_id));
}

/// What the replace row asked for this frame.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Replace {
    /// The selected match, then select the next one.
    Current,
    All,
}

/// The find bar for `doc`'s editor in `pane`. Ctrl+F (with the editor or
/// the bar focused) opens it, Ctrl+H with its replace row, and so does
/// `request` (Tools > Find… / Replace…, the command palette), prefilled
/// with a single-line selection; it draws nothing while closed. Call it
/// before `editor::show` for the same pane, so Ctrl+F, Ctrl+H and F3 never
/// reach the text area.
pub fn show_bar(
    ui: &mut egui::Ui,
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    pane: usize,
    request: Option<FindMode>,
) {
    let ctx = ui.ctx().clone();
    let editor_id = super::widget::editor_id(&doc.path, pane);
    let query_id = query_id(editor_id);
    let replacement_id = replacement_id(editor_id);
    let editor_focused = ctx.memory(|m| m.has_focus(editor_id));
    let bar_focused = ctx.memory(|m| m.has_focus(query_id) || m.has_focus(replacement_id));
    let keyboard_here = editor_focused || bar_focused;
    let caret = text_area::peek_caret(&ctx, editor_id).unwrap_or(Caret::at(0));

    let mut open_mode = request;
    if keyboard_here {
        if take_key(ui, Key::F, Modifiers::COMMAND) {
            open_mode = Some(FindMode::Find);
        } else if take_key(ui, Key::H, Modifiers::COMMAND) {
            open_mode = Some(FindMode::Replace);
        }
    }
    let stored = load(&ctx, editor_id);
    if open_mode.is_none() && !stored.as_ref().is_some_and(|s| s.open) {
        return;
    }
    let mut state = stored.unwrap_or_default();
    if let Some(field) = state.focus_again.take() {
        ctx.memory_mut(|m| m.request_focus(field));
    }

    let mut step = None;
    if let Some(mode) = open_mode {
        let selection = caret.range();
        if !bar_focused
            && !selection.is_empty()
            && doc.buffer.char_to_line(selection.start) == doc.buffer.char_to_line(selection.end)
        {
            state.query = doc.buffer.slice(selection).to_string();
        }
        state.open = true;
        state.replace_open = mode == FindMode::Replace;
        let (field, chars) = if state.replace_open && !state.query.is_empty() {
            (replacement_id, state.replacement.chars().count())
        } else {
            (query_id, state.query.chars().count())
        };
        focus_field(&ctx, field, chars);
        if request.is_some() {
            state.focus_again = Some(field);
        }
    } else if keyboard_here {
        if take_key(ui, Key::F3, Modifiers::SHIFT) {
            step = Some(Step::Previous);
        } else if take_key(ui, Key::F3, Modifiers::NONE) {
            step = Some(Step::Next);
        }
    }

    let mut refocus = None;
    let mut close = false;
    let mut replace = None;
    let can_edit = !doc.read_only;
    ui.vertical(|ui| {
        let mut toggle_width = 0.0;
        ui.horizontal(|ui| {
            let chevron = if state.replace_open {
                icons::CHEVRON_DOWN
            } else {
                icons::CHEVRON_RIGHT
            };
            let toggle = ui
                .button(chevron.to_string())
                .on_hover_text(t().editor.find_toggle_replace);
            toggle_width = toggle.rect.width() + ui.spacing().item_spacing.x;
            if toggle.clicked() {
                state.replace_open = !state.replace_open;
                refocus = Some(if state.replace_open { replacement_id } else { query_id });
            }

            let response = ui.add(
                egui::TextEdit::singleline(&mut state.query)
                    .id(query_id)
                    .hint_text(t().editor.find_hint)
                    .desired_width(240.0),
            );
            if response.changed() {
                step = Some(Step::FromSelectionStart);
            }
            if response.lost_focus() {
                if ui.input(|i| i.key_pressed(Key::Enter)) {
                    step = Some(if ui.input(|i| shortcut::pressed(i, Key::Enter, |held| held.shift)) {
                        Step::Previous
                    } else {
                        Step::Next
                    });
                    refocus = Some(query_id);
                } else if ui.input(|i| i.key_pressed(Key::Escape)) {
                    close = true;
                }
            }

            let toggles = [
                (
                    &mut state.options.case_sensitive,
                    icons::CASE_SENSITIVE,
                    t().editor.find_match_case,
                ),
                (
                    &mut state.options.whole_word,
                    icons::WHOLE_WORD,
                    t().editor.find_whole_word,
                ),
                (&mut state.options.regex, icons::REGEX, t().editor.find_regex),
            ];
            for (flag, icon, hint) in toggles {
                if ui
                    .add(egui::Button::selectable(*flag, icon.to_string()))
                    .on_hover_text(hint)
                    .clicked()
                {
                    *flag = !*flag;
                    step = Some(Step::FromSelectionStart);
                    refocus = Some(query_id);
                }
            }

            let matches = state.matches(doc.buffer.revision(), || doc.buffer.to_string());
            if !state.query.is_empty() {
                let label = if state.invalid_regex() {
                    t().editor.find_invalid_regex.to_string()
                } else if matches.is_empty() {
                    t().editor.find_no_results.to_string()
                } else if let Some(index) = current_index(&matches, &caret.range()) {
                    msg::find_position(index + 1, matches.len())
                } else if matches.len() == 1 {
                    t().editor.find_one_result.to_string()
                } else {
                    msg::find_count(matches.len())
                };
                ui.label(label);
            }

            let buttons = [
                (icons::ARROW_UP, t().editor.find_previous, Step::Previous),
                (icons::ARROW_DOWN, t().editor.find_next, Step::Next),
            ];
            for (icon, hint, button_step) in buttons {
                if ui
                    .add_enabled(!matches.is_empty(), egui::Button::new(icon.to_string()))
                    .on_hover_text(hint)
                    .clicked()
                {
                    step = Some(button_step);
                    refocus = Some(query_id);
                }
            }
            if ui
                .button(icons::CLOSE.to_string())
                .on_hover_text(t().editor.find_close)
                .clicked()
            {
                close = true;
            }
        });

        if !state.replace_open {
            return;
        }
        ui.horizontal(|ui| {
            ui.add_space(toggle_width - ui.spacing().item_spacing.x);
            let response = ui.add(
                egui::TextEdit::singleline(&mut state.replacement)
                    .id(replacement_id)
                    .hint_text(t().editor.find_replace_hint)
                    .desired_width(240.0),
            );
            if response.lost_focus() {
                if ui.input(|i| i.key_pressed(Key::Enter)) {
                    replace = Some(Replace::Current);
                    refocus = Some(replacement_id);
                } else if ui.input(|i| i.key_pressed(Key::Escape)) {
                    close = true;
                }
            }
            let has_matches = !state.matches(doc.buffer.revision(), || doc.buffer.to_string()).is_empty();
            let buttons = [
                (icons::REPLACE, t().editor.find_replace, Replace::Current),
                (icons::REPLACE_ALL, t().editor.find_replace_all, Replace::All),
            ];
            for (icon, hint, action) in buttons {
                if ui
                    .add_enabled(can_edit && has_matches, egui::Button::new(icon.to_string()))
                    .on_hover_text(hint)
                    .clicked()
                {
                    replace = Some(action);
                    refocus = Some(replacement_id);
                }
            }
        });
    });

    let mut selection = None;
    if let Some(action) = replace
        && !close
        && can_edit
    {
        let matches = state.matches(doc.buffer.revision(), || doc.buffer.to_string());
        let current = caret.range();
        let replaced = match action {
            Replace::Current => current_index(&matches, &current).map(|index| vec![matches[index].clone()]),
            Replace::All => (!matches.is_empty()).then(|| matches.to_vec()),
        };
        match replaced {
            Some(targets) => {
                let old_text = doc.buffer.to_string();
                let (new_text, placed) =
                    replace_matches(&old_text, &targets, &state.query, state.options, &state.replacement);
                super::widget::apply_edit(&ctx, editor_id, doc, parser, &old_text, &new_text);
                let after = placed.last().map_or(0, |p| p.end);
                selection = Some(match action {
                    // On to the next match after the replacement, if any is left.
                    Replace::Current => {
                        let left = state.matches(doc.buffer.revision(), || new_text);
                        target(&left, after..after, Step::FromSelectionStart).unwrap_or(after..after)
                    }
                    Replace::All => after..after,
                });
            }
            // No match is selected yet: select the next one, replace nothing.
            None => step = Some(Step::Next),
        }
    }

    if let Some(step) = step
        && !close
        && selection.is_none()
    {
        let matches = state.matches(doc.buffer.revision(), || doc.buffer.to_string());
        selection = target(&matches, caret.range(), step);
    }
    if let Some(found) = selection {
        text_area::set_caret(
            &ctx,
            editor_id,
            Caret {
                anchor: found.start,
                primary: found.end,
            },
        );
        // The match count reads the caret before this move.
        ctx.request_repaint();
    }

    if close {
        state.open = false;
        ctx.memory_mut(|m| m.request_focus(editor_id));
    } else if let Some(field) = refocus {
        ctx.memory_mut(|m| m.request_focus(field));
    }
    store(&ctx, editor_id, state);
}

/// Highlights the open find bar's matches in the rows `out` shaped: the one
/// the selection covers stronger than the rest. A no-op while the bar is
/// closed or empty.
pub(super) fn paint_matches(ui: &egui::Ui, editor_id: egui::Id, buffer: &TextBuffer, out: &TextAreaOutput) {
    let ctx = ui.ctx();
    let Some(mut state) = load(ctx, editor_id).filter(|s| s.open && !s.query.is_empty()) else {
        return;
    };
    let matches = state.matches(buffer.revision(), || buffer.to_string());
    store(ctx, editor_id, state);

    let (Some((first_line, _)), Some((last_line, _))) = (out.row_galleys.first(), out.row_galleys.last()) else {
        return;
    };
    let window_start = buffer.line_to_char(*first_line);
    let window_end = if last_line + 1 < buffer.len_lines() {
        buffer.line_to_char(last_line + 1)
    } else {
        buffer.len_chars()
    };
    let from = matches.partition_point(|m| m.end <= window_start);
    let to = matches.partition_point(|m| m.start < window_end).max(from);

    let selection = text_area::peek_caret(ctx, editor_id).map(|c| c.range());
    let dark_mode = ui.visuals().dark_mode;
    let painter = ui.painter();
    for found in &matches[from..to] {
        let (Some(start), Some(end)) = (out.char_rect(buffer, found.start), out.char_rect(buffer, found.end)) else {
            continue;
        };
        let rect = egui::Rect::from_min_max(start.left_top(), egui::pos2(end.left(), end.bottom()));
        if selection.as_ref() == Some(found) {
            let color = theme::find_current_match(dark_mode);
            painter.rect_filled(rect, 2.0, color.gamma_multiply(0.5));
            painter.rect_stroke(rect, 2.0, egui::Stroke::new(1.0, color), egui::StrokeKind::Inside);
        } else {
            painter.rect_filled(rect, 2.0, theme::find_match(dark_mode));
        }
    }
}

#[cfg(test)]
#[path = "find_test.rs"]
mod find_test;
