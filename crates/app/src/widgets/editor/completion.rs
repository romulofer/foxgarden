//! The completion popup's state, filtering, rendering, and insertion —
//! shared by every trigger path (word-completion, dot-completion) so they
//! end at one popup instead of drifting into subtly different UIs.

use std::collections::HashSet;
use std::sync::mpsc::{Receiver, TryRecvError};

use fg_core::Language;
use fg_core::Document;
use fg_extension::{NameMatch, match_name};
use ropey::Rope;
use syntax::{MemberKind, TakenLambda, TypeMember};

use super::templates::CURSOR_MARKER;
use super::server_insertion::{self, ServerInsertion};
use super::text_area::TextAreaOutput;
use super::text_offset::{byte_to_char, char_to_byte};
use crate::lsp_client::ResponseError;
use crate::lsp_state::{CompletionServer, CompletionTrigger, LspState};

/// What kind of thing a `CompletionItem` represents — drives both its icon
/// (once rendered) and how `insert_completion` applies it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompletionKind {
    Word,
    Field,
    Method,
    Keyword,
    Template,
    /// A config property key (`application.properties`/`.yml` —
    /// `PLAN.md` Track 12), sourced from a scanned dependency jar's own
    /// bundled `spring-configuration-metadata.json` rather than anything
    /// parsed from the open project's own source.
    Property,
    /// A type declared in another file or in a library, its package in `detail`
    /// (`name_completion`).
    Type,
    /// A name for what is being declared, made from its type
    /// (`Extension::declared_names`).
    NewName,
    /// An annotation an extension knows (`@Component`, `@Data`, ...), its
    /// qualified name in `detail`. Accepting one also inserts a matching
    /// `import`, unlike every other kind here (see `widget.rs`'s accept
    /// handler).
    Annotation,
    /// A file named in a path string (`import ... from './task'`).
    File,
    /// A folder named in a path string, offered as `name/`. Accepting one
    /// lists what is inside it.
    Folder,
}

/// One candidate in the popup's list.
#[derive(Debug, Clone)]
pub struct CompletionItem {
    /// What's shown and what gets inserted.
    pub label: String,
    pub kind: CompletionKind,
    /// e.g. `"int"` for a field, `"(String) -> void"` for a method.
    pub detail: Option<String>,
    /// `Method` only: whether it takes at least one parameter —
    /// `insert_completion` places the cursor between `()` if so, right
    /// after otherwise. Ignored for every other kind.
    pub has_params: bool,
    /// Whether every value has it (`TypeMember::is_common`): listed after the
    /// others.
    pub is_common: bool,
    /// `Method` only: it is called with a function written after its name
    /// (`TypeMember::lambda`), so it goes in as `name { }` or `name() { }`.
    pub lambda: Option<TakenLambda>,
    /// What the file has to import to use it, in full.
    pub import: Option<String>,
    /// What goes in where that is not the label: `Mappers.toDto` for `toDto`.
    pub written: Option<String>,
}

impl CompletionItem {
    /// `member` as a row of its own, with nothing to import.
    pub(super) fn of_member(member: TypeMember) -> Self {
        let (kind, has_params) = match member.kind {
            MemberKind::Field => (CompletionKind::Field, false),
            MemberKind::Method => (CompletionKind::Method, !member.params.is_empty()),
            MemberKind::Type => (CompletionKind::Word, false),
        };
        Self {
            label: member.name,
            kind,
            detail: Some(member.type_text).filter(|text| !text.is_empty()),
            has_params,
            is_common: member.is_common,
            lambda: member.lambda.filter(|lambda| lambda.told_by.is_empty()),
            import: None,
            written: None,
        }
    }
}

/// Per-tab completion-popup state — `None` (via the caller's
/// `Option<CompletionState>`) means closed, same convention
/// `OverrideMethodDialog`/`GenerateMethodDialog` already use.
pub struct CompletionState {
    /// Byte offset of the trigger point (right after the `.`, or right
    /// after the word-start for a bare word-completion) — candidates are
    /// filtered against the buffer slice from here to the current cursor.
    anchor_byte: usize,
    /// What the popup shows: `local` merged with `lsp` (see
    /// `rebuild_candidates`), rebuilt only when a server reply lands.
    candidates: Vec<CompletionItem>,
    /// The candidates the editor found itself (buffer words, keywords,
    /// templates, tree-sitter members), kept so a later server reply can be
    /// merged against them again.
    local: Vec<CompletionItem>,
    /// What other files declare that starts like the word (`follow_names`).
    names: Vec<CompletionItem>,
    /// What the word may name without a receiver: the members of each `this`
    /// around it (`follow_members`).
    members: Vec<CompletionItem>,
    /// The library `members` was looked up in, by its address, itself `None`
    /// when there was none; `None` before the first time.
    members_of: Option<Option<usize>>,
    /// The words the text has as the name of a value, which a method of that
    /// name does not stand for.
    values: HashSet<String>,
    /// The word `names` was looked up for; `None` for a popup that is not a
    /// word's.
    names_of: Option<String>,
    /// Whether the word is the name of a new declaration, which the buffer's
    /// words fit only as they are typed: not `Order` for `Order order`.
    declares: bool,
    /// The latest server reply's items.
    lsp: Vec<LspCandidate>,
    /// Whether that reply said it was incomplete (`CompletionList::
    /// is_incomplete`): a server that caps its list (jdt.ls sends 50) must
    /// be asked again as more of the word is typed, or a match outside the
    /// first page never shows.
    lsp_incomplete: bool,
    selected: usize,
    /// A `textDocument/completion` request in flight (`PLAN.md` Track 20
    /// Phase 5), sent by `ask_server`.
    /// `None` once its response has been merged in (or it failed) — polled
    /// once a frame by `poll_lsp`, same non-blocking `try_recv` shape every
    /// other background op in this app already uses.
    pending_lsp: Option<Receiver<Result<serde_json::Value, ResponseError>>>,
    /// Where the caret was when the server was last asked, or would have been.
    pending_at: usize,
    /// How far the server was when last asked, or has fallen back to since: a
    /// server further along than this is asked again (`follow_server`).
    /// `None` for a popup no server has a part in (paths, config keys).
    asked_of: Option<CompletionServer>,
    /// That of the document the server is asked about.
    language: Option<Language>,
    /// Where the caret was when the request `lsp` answers was sent: the
    /// ranges in its items are counted from the text as it was then.
    lsp_asked_at: usize,
}

/// One item from a server's completion reply: the popup row, plus the
/// edits the server wants applied elsewhere in the file when it is
/// accepted (`CompletionItem::additional_text_edits`; the `import` a type
/// from another package needs, typically).
#[derive(Debug, Clone)]
pub(super) struct LspCandidate {
    pub(super) item: CompletionItem,
    pub(super) additional_edits: Vec<lsp_types::TextEdit>,
    /// The item as the server sent it, when it came without such edits but
    /// may have them once resolved (`LspState::resolve_completion`).
    pub(super) unresolved: Option<Box<lsp_types::CompletionItem>>,
    /// The text the server wants in place of the typed word, when the row's
    /// label alone does not say it.
    pub(super) insertion: Option<ServerInsertion>,
    /// Whether accepting it should list what comes next: the values of the
    /// attribute or property just inserted.
    pub(super) asks_again: bool,
}

/// A decoded `textDocument/completion` reply.
#[derive(Debug, Default)]
pub(super) struct LspReply {
    pub(super) items: Vec<LspCandidate>,
    pub(super) incomplete: bool,
}

/// Where the popup's `egui::Area` should anchor: one row below
/// `char_rect` (the trigger char's own rect, from `TextAreaOutput::
/// char_rect`), clamped so the popup never runs off `pane_rect`'s
/// right/bottom edge. A popup that does not fit below the row goes above
/// it instead when there is more room there, rather than being pushed up
/// over the row the user is typing on. `go_to_file.rs`/`quick_switcher.rs` never had to
/// solve this — both are centered `egui::Modal`s, not caret-anchored
/// popups — so this is genuinely new rather than a mirrored pattern.
pub(super) fn popup_position(char_rect: egui::Rect, popup_size: egui::Vec2, pane_rect: egui::Rect) -> egui::Pos2 {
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
pub(super) fn list_max_height(char_rect: egui::Rect, pane_rect: egui::Rect, row_height: f32, frame_height: f32) -> f32 {
    let room = (pane_rect.bottom() - char_rect.bottom()).max(char_rect.top() - pane_rect.top());
    (MAX_VISIBLE_ROWS * row_height).min(room - frame_height).max(row_height)
}

impl CompletionState {
    /// Opens a popup anchored at `anchor_byte`, holding `candidates`
    /// unfiltered until the first `visible` call narrows them against
    /// whatever's typed after the anchor. `selected` starts on the first
    /// row.
    pub(super) fn open(anchor_byte: usize, candidates: Vec<CompletionItem>) -> Self {
        Self {
            anchor_byte,
            local: candidates.clone(),
            candidates,
            names: Vec::new(),
            members: Vec::new(),
            members_of: None,
            values: HashSet::new(),
            names_of: None,
            declares: false,
            lsp: Vec::new(),
            lsp_incomplete: false,
            selected: 0,
            pending_lsp: None,
            pending_at: anchor_byte,
            asked_of: None,
            language: None,
            lsp_asked_at: anchor_byte,
        }
    }

    /// `open` for a word, which may also name what another file declares.
    pub(super) fn open_for_a_word(anchor_byte: usize, candidates: Vec<CompletionItem>) -> Self {
        Self { names_of: Some(String::new()), ..Self::open(anchor_byte, candidates) }
    }

    /// `open` for the name of a new declaration, which may be named after a type
    /// that another file declares.
    pub(super) fn open_for_a_new_name(anchor_byte: usize, candidates: Vec<CompletionItem>) -> Self {
        Self { declares: true, ..Self::open_for_a_word(anchor_byte, candidates) }
    }

    /// Takes what `find` gives for the word before `cursor_byte` and where it
    /// starts, when it is another one than last time.
    pub(super) fn follow_names(&mut self, text: &str, cursor_byte: usize, find: impl FnOnce(&str, usize) -> Vec<CompletionItem>) {
        let Some(word) = text.get(self.anchor_byte..cursor_byte) else { return };
        if self.names_of.as_deref().is_none_or(|known| known == word) {
            return;
        }
        let names = find(word, self.anchor_byte);
        self.names_of = Some(word.to_string());
        if !(names.is_empty() && self.names.is_empty()) {
            self.names = names;
            self.gather_candidates();
        }
    }

    /// Takes what `find` gives for a word that starts where this one does, once
    /// for each `library` (its address). They are the same whatever is typed.
    pub(super) fn follow_members(&mut self, text: &str, library: Option<usize>, find: impl FnOnce(usize) -> Vec<CompletionItem>) {
        if self.names_of.is_none() || self.declares || self.members_of == Some(library) {
            return;
        }
        let members = find(self.anchor_byte);
        self.members_of = Some(library);
        if !(members.is_empty() && self.members.is_empty()) {
            self.members = members;
            self.values = words_naming_values(text);
            self.gather_candidates();
        }
    }

    /// Asks `doc`'s server for the word ending at `cursor_byte`. One that is
    /// not ready is asked by `follow_server` once it is.
    pub(super) fn ask_server(&mut self, doc: &mut Document, lsp: &mut LspState, cursor_byte: usize, trigger: CompletionTrigger) {
        self.asked_of = Some(lsp.completion_server(doc));
        self.language = doc.language;
        self.pending_at = cursor_byte;
        self.pending_lsp = lsp.request_completion(doc, cursor_byte, trigger);
    }

    /// Leaves `doc`'s server unasked until something is typed after the
    /// anchor, where everything it knows would fit.
    pub(super) fn ask_server_from_the_next_character(&mut self, doc: &Document, lsp: &LspState) {
        self.asked_of = Some(lsp.completion_server(doc));
        self.lsp_incomplete = true;
    }

    /// Asks `doc`'s server again when there is a reason to: it can answer now
    /// what it could not when last asked (it was starting, or importing the
    /// project), or its last reply was incomplete and the caret has moved in
    /// the word since. Called on every frame the popup is open; each reason
    /// holds once, so an idle popup sends nothing.
    pub(super) fn follow_server(&mut self, doc: &mut Document, lsp: &mut LspState, cursor_byte: usize) {
        let Some(asked_of) = self.asked_of else { return };
        let server = lsp.completion_server(doc);
        let asked_of = asked_of.min(server);
        self.asked_of = Some(asked_of);
        if server < CompletionServer::Importing {
            // Whatever was asked went with the server that was running.
            self.pending_lsp = None;
        } else if self.pending_lsp.is_some() || cursor_byte < self.anchor_byte {
            // One request at a time, and only for the popup's own word.
        } else if server > asked_of {
            self.ask_server(doc, lsp, cursor_byte, CompletionTrigger::Typing);
        } else if self.wants_lsp_refresh(cursor_byte) {
            self.ask_server(doc, lsp, cursor_byte, CompletionTrigger::MoreOfIncompleteList);
        }
    }

    /// Whether a popup with nothing to show for the word before `cursor_byte`
    /// may still get something: a reply is on its way, or `server` (the
    /// document's, now) is to be asked again.
    pub(super) fn may_still_fill(&self, text: &str, cursor_byte: usize, server: CompletionServer) -> bool {
        let word = text.get(self.anchor_byte..cursor_byte).unwrap_or_default();
        if self.pending_lsp.is_some() {
            // A tag or a CSS name holds more than identifier characters.
            return !word.contains(|c: char| c.is_whitespace() || "(){}[];,".contains(c));
        }
        self.asked_of.is_some_and(|asked_of| {
            server.is_on_its_way() || server > asked_of || (server > CompletionServer::Absent && self.wants_lsp_refresh(cursor_byte))
        }) && word.chars().all(|c| c.is_alphanumeric() || c == '_')
    }

    /// Whether the popup only waits for its server to be ready, showing
    /// nothing for the word before `cursor_byte`: another may take its place.
    pub(super) fn is_only_waiting(&self, text: &str, cursor_byte: usize) -> bool {
        self.pending_lsp.is_none() && self.visible(text, cursor_byte).is_empty()
    }

    /// Attaches an in-flight `textDocument/completion` request sent with the
    /// caret at `asked_at`, whose reply the test sends.
    #[cfg(test)]
    pub(super) fn set_pending_lsp(
        &mut self,
        rx: Receiver<Result<serde_json::Value, ResponseError>>,
        asked_at: usize,
    ) {
        self.pending_lsp = Some(rx);
        self.pending_at = asked_at;
    }

    /// Non-blocking poll of `pending_lsp`, called once a frame. A real
    /// response gets decoded and merged into `candidates`, replacing the
    /// previous reply's items (see `merge_candidates`). A request error or a disconnected
    /// channel (the server exited mid-request) just clears `pending_lsp`
    /// silently — this is a best-effort second source; whatever local
    /// candidates already opened the popup with (possibly none) are a
    /// perfectly fine result on their own, so nothing here is surfaced as
    /// a user-facing error.
    pub(super) fn poll_lsp(&mut self) {
        let Some(rx) = &self.pending_lsp else { return };
        match rx.try_recv() {
            Ok(Ok(value)) => {
                let mut reply = from_lsp_response(value);
                if let Some(language) = self.language {
                    reply.items.iter_mut().for_each(|candidate| tell_what_it_takes(&mut candidate.item, language));
                }
                self.lsp_incomplete = reply.incomplete;
                self.lsp_asked_at = self.pending_at;
                self.merge_candidates(reply.items);
                self.pending_lsp = None;
            }
            Ok(Err(_)) | Err(TryRecvError::Disconnected) => self.pending_lsp = None,
            Err(TryRecvError::Empty) => {}
        }
    }

    /// Whether a request to the server is in flight.
    pub(super) fn has_pending_lsp(&self) -> bool {
        self.pending_lsp.is_some()
    }

    /// Whether the server should be asked again with the caret at
    /// `cursor_byte`: its last reply was incomplete (jdt.ls caps one at 50
    /// items) and was for another prefix, and no request is in flight.
    fn wants_lsp_refresh(&self, cursor_byte: usize) -> bool {
        self.lsp_incomplete && self.pending_lsp.is_none() && self.pending_at != cursor_byte
    }

    /// Takes `new_items` as the server's current answer, replacing the
    /// previous reply's (an incomplete list asked again holds the better
    /// matches). Server items are told apart by label *and* detail, so two
    /// types sharing a simple name (`java.util.List`, `java.awt.List`) both
    /// show. A local candidate with the same label as a server item gives
    /// way to it, since the server's carries the import it may need;
    /// templates are kept, as no server knows them. So are annotations, which
    /// carry their import too: the server's item for the same one is left
    /// out, and one of that name from another package shows beside it.
    fn merge_candidates(&mut self, new_items: Vec<LspCandidate>) {
        let annotations: Vec<&CompletionItem> = self.local.iter().filter(|c| c.kind == CompletionKind::Annotation).collect();
        let mut seen: HashSet<(String, Option<String>)> = HashSet::new();
        self.lsp = new_items
            .into_iter()
            .filter(|c| !annotations.iter().any(|annotation| is_same_annotation(annotation, &c.item)))
            .filter(|c| seen.insert((c.item.label.clone(), c.item.detail.clone())))
            .collect();
        self.gather_candidates();
    }

    /// Puts `local`, `members`, `names` and `lsp` together. A member, or a name
    /// that has an import, takes the place of the same word of the buffer.
    fn gather_candidates(&mut self) {
        let lsp_labels: HashSet<&str> = self.lsp.iter().map(|c| c.item.label.as_str()).collect();
        let is_the_word = |c: &&CompletionItem| c.kind != CompletionKind::Method || !self.values.contains(&c.label);
        let members: HashSet<&str> = self.members.iter().map(|c| c.label.as_str()).collect();
        let named: HashSet<&str> = self.members.iter().filter(is_the_word).chain(&self.names).map(|c| c.label.as_str()).collect();
        let local = self.local.iter().filter(|c| match c.kind {
            CompletionKind::Template | CompletionKind::Annotation | CompletionKind::NewName => true,
            CompletionKind::Word => !lsp_labels.contains(c.label.as_str()) && !named.contains(c.label.as_str()),
            _ => !lsp_labels.contains(c.label.as_str()),
        });
        let names = self.names.iter().filter(|c| !members.contains(c.label.as_str()));
        let names = self.members.iter().chain(names).filter(|c| !lsp_labels.contains(c.label.as_str()));
        let new_names: HashSet<&str> = self.local.iter().filter(|c| c.kind == CompletionKind::NewName).map(|c| c.label.as_str()).collect();
        let lsp = self.lsp.iter().map(|c| &c.item).filter(|item| !new_names.contains(item.label.as_str()));
        self.candidates = local.chain(names).chain(lsp).cloned().collect();
    }

    /// The server's candidate behind the row `item`, `None` for a local one.
    fn server_candidate(&self, item: &CompletionItem) -> Option<&LspCandidate> {
        self.lsp
            .iter()
            .find(|c| c.item.label == item.label && c.item.detail == item.detail)
    }

    /// Whether accepting `item` should open the popup again at the new caret.
    pub(super) fn asks_again(&self, item: &CompletionItem) -> bool {
        self.server_candidate(item).is_some_and(|c| c.asks_again)
    }

    /// The server's own item behind `item`, when its import is still to be
    /// asked for.
    pub(super) fn unresolved(&self, item: &CompletionItem) -> Option<&lsp_types::CompletionItem> {
        self.server_candidate(item)?.unresolved.as_deref()
    }

    /// `text` with `item` accepted in place of what is typed from the anchor
    /// to `cursor_byte`, and the caret (in characters) after it. A server's
    /// item goes in as the server spelled it, with its edits elsewhere in
    /// the file (the `import` its type needs).
    pub(super) fn accept(&self, text: &str, cursor_byte: usize, item: &CompletionItem) -> (String, usize) {
        let candidate = self.server_candidate(item);
        let (start, (completed, cursor)) = candidate
            .and_then(|c| c.insertion.as_ref())
            .and_then(|insertion| {
                let range = insertion.replaced_range(text, self.anchor_byte, self.lsp_asked_at, cursor_byte)?;
                Some((range.start, insertion.apply(text, range)))
            })
            .unwrap_or_else(|| {
                let anchor_char = byte_to_char(text, self.anchor_byte);
                let cursor_char = byte_to_char(text, cursor_byte);
                (self.anchor_byte, insert_completion(text, anchor_char, cursor_char, item))
            });
        let edits = candidate.map_or(&[][..], |c| c.additional_edits.as_slice());
        apply_additional_edits(completed, start, cursor, edits)
    }

    pub(super) fn anchor_byte(&self) -> usize {
        self.anchor_byte
    }

    pub(super) fn selected(&self) -> usize {
        self.selected
    }

    /// This frame's candidate list: `self.candidates` narrowed and ordered
    /// by `filter_and_rank` against the buffer slice from
    /// `anchor_byte` to `cursor_byte`. Recomputed fresh on every call
    /// rather than cached — a single already-open buffer's pass over its
    /// own candidate list is cheap, the same "only runs while the popup is
    /// open" reasoning that keeps this from being cached across
    /// keystrokes.
    pub(super) fn visible<'a>(&'a self, text: &str, cursor_byte: usize) -> Vec<&'a CompletionItem> {
        let prefix = text.get(self.anchor_byte..cursor_byte).unwrap_or_default();
        let mut visible = filter_and_rank(&self.candidates, prefix);
        if self.declares {
            // With nothing typed yet, all that is known is that it is no type.
            let is_typed_alike = |label: &str| if prefix.is_empty() { !label.starts_with(char::is_uppercase) } else { label.starts_with(prefix) };
            visible.retain(|item| is_typed_alike(&item.label));
        }
        visible
    }

    /// Moves `selected` by `delta` (positive = down), clamped to
    /// `[0, visible_len - 1]` — same `saturating_sub`/`min(len - 1)` clamp
    /// shape `go_to_file.rs:134-139` already uses for its own list
    /// navigation. `visible_len` is the caller's current `visible(...)
    /// .len()` — passed in rather than recomputed here so a single frame's
    /// arrow-key handling and its subsequent `paint` agree on the same
    /// filtered length without filtering twice.
    pub(super) fn move_selection(&mut self, delta: isize, visible_len: usize) {
        if visible_len == 0 {
            self.selected = 0;
            return;
        }
        let current = self.selected.min(visible_len - 1) as isize;
        self.selected = (current + delta).clamp(0, visible_len as isize - 1) as usize;
    }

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
    pub(super) fn paint(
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
        show_list(ui, id, char_rect, pane_rect, visible.iter().map(|item| row_text(item, ui)), selected);
    }
}

/// The popup itself: `rows` in a list next to `char_rect`'s row, inside
/// `bounds`, the `selected` one highlighted. Returns the row clicked, if any.
pub(crate) fn show_list(
    ui: &egui::Ui,
    id: egui::Id,
    char_rect: egui::Rect,
    bounds: egui::Rect,
    rows: impl Iterator<Item = egui::text::LayoutJob>,
    selected: usize,
) -> Option<usize> {
    let popup_size = ui
        .ctx()
        .memory(|mem| mem.area_rect(id))
        .map_or(egui::Vec2::ZERO, |r| r.size());
    let pos = popup_position(char_rect, popup_size, bounds);
    let spacing = &ui.style().spacing;
    let row_height = spacing.interact_size.y + spacing.item_spacing.y;
    let frame_height = spacing.menu_margin.sum().y + 2.0 * ui.style().visuals.window_stroke.width;
    let max_height = list_max_height(char_rect, bounds, row_height, frame_height);
    // Scroll the selected row into view only when the selection moves,
    // so the mouse wheel can still browse the list.
    let scrolled_to_id = id.with("scrolled_to");
    let scroll_to_selected = ui.ctx().data(|d| d.get_temp::<usize>(scrolled_to_id)) != Some(selected);
    ui.ctx().data_mut(|d| d.insert_temp(scrolled_to_id, selected));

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
                list.show(ui, |ui| {
                    for (i, row) in rows.enumerate() {
                        let response = ui.selectable_label(i == selected, row);
                        if i == selected && scroll_to_selected {
                            response.scroll_to_me(None);
                        }
                        if response.clicked() {
                            clicked = Some(i);
                        }
                    }
                });
            });
        });
    clicked
}

/// One popup row's own text: `item.label`, plus `item.detail` (if any) in
/// the theme's dimmed/weak color right after it — e.g. a config
/// property's own `"java.lang.Integer = 8080"`. `weak_text_color` rather
/// than threading a `dark_mode` bool into `paint` just for this: egui's own
/// theme-aware "de-emphasized but still legible" color already exists for
/// exactly this, no new parameter needed.
fn row_text(item: &CompletionItem, ui: &egui::Ui) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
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

/// What is written in `lambda` before its body: `index, order -> `.
fn lambda_header(lambda: &TakenLambda) -> String {
    if lambda.names.is_empty() { String::new() } else { format!("{} -> ", lambda.names.join(", ")) }
}

/// The words of `text` that stand for a value somewhere: neither called nor
/// written after a `.` or a `::`.
fn words_naming_values(text: &str) -> HashSet<String> {
    let is_of_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut words = HashSet::new();
    let mut rest = text;
    let mut before = None;
    while let Some(start) = rest.find(is_of_word) {
        let before_word = rest[..start].chars().next_back().or(before);
        let (word, after) = rest[start..].split_at(rest[start..].find(|c| !is_of_word(c)).unwrap_or(rest.len() - start));
        let is_called = after.trim_start_matches(' ').starts_with(['(', '{', '<']);
        if !is_called && !matches!(before_word, Some('.' | ':')) && !words.contains(word) {
            words.insert(word.to_string());
        }
        before = word.chars().next_back();
        rest = after;
    }
    words
}

/// Whether the server's `item` is the annotation the popup already has as
/// `annotation`. Its detail tells, unless it is no qualified name.
fn is_same_annotation(annotation: &CompletionItem, item: &CompletionItem) -> bool {
    let names_another = item.detail != annotation.detail
        && item
            .detail
            .as_deref()
            .and_then(|detail| detail.strip_suffix(item.label.as_str()))
            .is_some_and(|package| package.ends_with('.'));
    item.label == annotation.label && !names_another
}

/// The `candidates` that fit `prefix` (`match_name`), ordered
/// by: how well they fit, then
/// the name typed in full, then the annotations and the new names an extension
/// knows before whatever else there is, then the members every value has after a
/// type's own, then shorter labels before longer ones, then alphabetical — a stable, predictable order with no frequency/recency
/// scoring.
pub(super) fn filter_and_rank<'a>(candidates: &'a [CompletionItem], prefix: &str) -> Vec<&'a CompletionItem> {
    let mut matched: Vec<(NameMatch, &CompletionItem)> =
        candidates.iter().filter_map(|c| Some((match_name(&c.label, prefix)?, c))).collect();
    matched.sort_by(|(a_match, a), (b_match, b)| {
        a_match
            .cmp(b_match)
            .then_with(|| (b.label == prefix).cmp(&(a.label == prefix)))
            .then_with(|| is_known_to_fit(b).cmp(&is_known_to_fit(a)))
            .then_with(|| a.is_common.cmp(&b.is_common))
            .then_with(|| a.label.len().cmp(&b.label.len()))
            .then_with(|| a.label.cmp(&b.label))
    });
    matched.into_iter().map(|(_, item)| item).collect()
}

fn is_known_to_fit(item: &CompletionItem) -> bool {
    matches!(item.kind, CompletionKind::Annotation | CompletionKind::NewName)
}

/// Applies `item` at the popup's position: replaces
/// `text[anchor_char..cursor_char]` with `item.label` (or `item.written`), plain prefix-replace
/// for `Word`/`Keyword`/`Field`. For `Method`, appends `()` and places the
/// cursor between the parens (`has_params`) or right after, or `{ }` with the
/// cursor in it (`lambda`; between the parens before it when other values are
/// needed) — built as `"{label}(${cursor})"` run through
/// `templates::expand`'s own marker-strip-and-locate step, rather than a second
/// cursor mechanism. What is called already keeps the arguments it has.
/// `Template` never reaches this function — its caller calls
/// `templates::expand` directly instead.
pub(super) fn insert_completion(
    text: &str,
    anchor_char: usize,
    cursor_char: usize,
    item: &CompletionItem,
) -> (String, usize) {
    let anchor_byte = char_to_byte(text, anchor_char);
    let cursor_byte = char_to_byte(text, cursor_char);

    let name = item.written.as_ref().unwrap_or(&item.label);
    let after = &text[cursor_byte..];
    let has_lambda = item.lambda.is_some() && after.trim_start_matches(' ').starts_with('{');
    let needs_others = item.lambda.as_ref().is_some_and(|lambda| lambda.after_others);
    let is_called = after.starts_with('(') || (has_lambda && !needs_others);
    let body = match (item.kind, &item.lambda) {
        (CompletionKind::Method, _) if is_called => name.clone(),
        (CompletionKind::Method, Some(lambda)) if !has_lambda => {
            let header = lambda_header(lambda);
            match lambda.after_others {
                true => format!("{}({CURSOR_MARKER}) {{ {header}}}", name),
                false => format!("{} {{ {header}{CURSOR_MARKER} }}", name),
            }
        }
        (CompletionKind::Method, _) if item.has_params => format!("{}({CURSOR_MARKER})", name),
        (CompletionKind::Method, _) => format!("{}()", name),
        _ => name.clone(),
    };
    let cursor_offset = body
        .find(CURSOR_MARKER)
        .map_or(body.chars().count(), |byte_pos| body[..byte_pos].chars().count());
    let expansion = body.replace(CURSOR_MARKER, "");

    let new_text = format!("{}{expansion}{}", &text[..anchor_byte], &text[cursor_byte..]);
    let new_cursor = anchor_char + cursor_offset;
    (new_text, new_cursor)
}

/// Decodes a raw `textDocument/completion` response (`PLAN.md` Track 20
/// Phase 5) into this popup's own `CompletionItem`s. `None`/a parse
/// failure (a malformed or absent response) is just an empty `Vec` — one
/// missing/broken source is never a reason to fail the whole popup, same
/// spirit as every other LSP source in this app degrading silently.
fn from_lsp_response(value: serde_json::Value) -> LspReply {
    let (items, incomplete) = match serde_json::from_value::<Option<lsp_types::CompletionResponse>>(value) {
        Ok(Some(lsp_types::CompletionResponse::Array(items))) => (items, false),
        Ok(Some(lsp_types::CompletionResponse::List(list))) => (list.items, list.is_incomplete),
        Ok(None) | Err(_) => (Vec::new(), false),
    };
    LspReply {
        items: items
            .into_iter()
            .map(|mut item| {
                // `data` is what a server finds the item by when asked again.
                let unresolved = (item.additional_text_edits.is_none() && item.data.is_some()).then(|| Box::new(item.clone()));
                let additional_edits = item.additional_text_edits.take().unwrap_or_default();
                let asks_again = item.command.as_ref().is_some_and(|c| c.command == server_insertion::SUGGEST_COMMAND);
                let (item, insertion) = completion_item_from_lsp(item);
                LspCandidate { item, additional_edits, unresolved, insertion, asks_again }
            })
            .collect(),
        incomplete,
    }
}

/// Splices an accepted server item's `additional_edits` (its `import`)
/// into `completed_text` — the buffer with the item itself already
/// inserted at `anchor_byte` — and moves `cursor_char` past whatever they
/// add. The server computed them before the rest of the word was typed,
/// so only edits that end at or before `anchor_byte` are trusted: the text
/// there is still what the server saw. If any edit reaches past it, none
/// are applied and only the item itself goes in.
pub(super) fn apply_additional_edits(
    completed_text: String,
    anchor_byte: usize,
    cursor_char: usize,
    edits: &[lsp_types::TextEdit],
) -> (String, usize) {
    if edits.is_empty() {
        return (completed_text, cursor_char);
    }
    let all_before_anchor = edits.iter().all(|edit| {
        crate::lsp_state::utf16_range_to_bytes(&completed_text, edit.range).is_some_and(|range| range.end <= anchor_byte)
    });
    if !all_before_anchor {
        return (completed_text, cursor_char);
    }
    match crate::workspace_edit::apply_text_edits(&completed_text, edits) {
        Ok(edited) => {
            let added = edited.chars().count() as isize - completed_text.chars().count() as isize;
            (edited, cursor_char.saturating_add_signed(added))
        }
        Err(_) => (completed_text, cursor_char),
    }
}

/// The popup's row for a server's item, and the server's own text for it.
/// A method or function keeps going in as `name()` (see
/// `bare_label_and_has_params`), unless its name is not an identifier
/// (CSS's `linear-gradient`, `::before`), where that would cut it short.
fn completion_item_from_lsp(item: lsp_types::CompletionItem) -> (CompletionItem, Option<ServerInsertion>) {
    let (name, has_params) = bare_label_and_has_params(&item.label);
    let is_identifier = !name.is_empty() && !item.label[name.len()..].starts_with('-');
    let kind = match item.kind {
        Some(
            lsp_types::CompletionItemKind::METHOD
            | lsp_types::CompletionItemKind::FUNCTION
            | lsp_types::CompletionItemKind::CONSTRUCTOR,
        ) if is_identifier => CompletionKind::Method,
        Some(
            lsp_types::CompletionItemKind::FIELD
            | lsp_types::CompletionItemKind::PROPERTY
            | lsp_types::CompletionItemKind::VARIABLE
            | lsp_types::CompletionItemKind::CONSTANT
            | lsp_types::CompletionItemKind::ENUM_MEMBER,
        ) => CompletionKind::Field,
        Some(lsp_types::CompletionItemKind::KEYWORD) => CompletionKind::Keyword,
        _ => CompletionKind::Word,
    };
    let insertion = (kind != CompletionKind::Method).then(|| ServerInsertion::from_item(&item)).flatten();
    let label = match &insertion {
        Some(insertion) => insertion.row_label(&item.label).unwrap_or(&name).to_string(),
        // Nothing but a label: it is what goes in, unless it is decorated.
        None if !item.label.contains([' ', '(', '<', ':']) => item.label.clone(),
        None => name,
    };
    let item = CompletionItem {
        label,
        kind,
        detail: item.detail,
        has_params,
        is_common: false,
        lambda: None,
        import: None,
        written: None,
    };
    (item, insertion)
}

/// Has a server's function go in as its signature in `detail` asks for, which
/// the label may leave out: `filter { }`.
fn tell_what_it_takes(item: &mut CompletionItem, language: Language) {
    let described = item.detail.as_ref().filter(|_| item.kind == CompletionKind::Method);
    if let Some(function) = described.and_then(|detail| syntax::described_function(language, detail)) {
        item.has_params = !function.params.is_empty();
        item.lambda = function.lambda;
    }
}

/// Extracts a bare, insertable identifier from a raw LSP `label` — real
/// servers routinely decorate it with a signature/return type (e.g.
/// `"add(E e) : boolean"`), which `insert_completion` (this file, above)
/// must never see as-is: it treats `Method`'s own `label` as bare, adding
/// `()`/a cursor marker itself, so an undecorated label would come out as
/// `"add(E e) : boolean()"` in the buffer. Rather than trusting `insert_
/// text`/`text_edit` instead (either of which may be `Snippet`-formatted
/// with `$1`/`${1:name}` tab-stop syntax this popup has no way to
/// navigate — inserting *that* verbatim would be worse, not better),
/// this reads only `label`, which the protocol never allows to itself be
/// a snippet. Also recovers a real `has_params` signal from the same
/// text (`"add(E e)"` → `true`, `"length"` → `false`) instead of a blind
/// kind-based guess.
fn bare_label_and_has_params(raw: &str) -> (String, bool) {
    let name_end = raw
        .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
        .unwrap_or(raw.len());
    let name = raw[..name_end].to_string();
    let rest = raw[name_end..].trim_start();
    let has_params = rest
        .strip_prefix('(')
        .and_then(|after_open| after_open.find(')').map(|close| !after_open[..close].trim().is_empty()))
        .unwrap_or(false);
    (name, has_params)
}

#[cfg(test)]
#[path = "completion_test.rs"]
mod completion_test;
