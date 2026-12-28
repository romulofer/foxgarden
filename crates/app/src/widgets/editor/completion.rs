//! The completion popup's state, filtering, rendering, and insertion —
//! shared by every trigger path (word-completion, dot-completion) so they
//! end at one popup instead of drifting into subtly different UIs.

mod accepting;
mod extension_items;
mod popup;
mod ranking;
mod server_items;

use std::collections::HashSet;
use std::sync::mpsc::{Receiver, TryRecvError};

use fg_core::Language;
use fg_core::Document;
use syntax::{MemberKind, TakenLambda, TypeMember};
use super::text_offset::byte_to_char;
use crate::lsp_client::ResponseError;
use crate::lsp_state::{CompletionServer, CompletionTrigger, LspState};

pub(in crate::widgets::editor) use accepting::{apply_additional_edits, insert_completion};
pub(in crate::widgets::editor) use popup::popup_position;
pub(crate) use popup::show_list;
pub(in crate::widgets::editor) use ranking::filter_and_rank;
use ranking::{is_same_annotation, words_naming_values};
pub(in crate::widgets::editor) use server_items::LspCandidate;
use server_items::{from_lsp_response, tell_what_it_takes};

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
    /// A package in the path of an `import`, or a type that is not the end of
    /// it. Accepting one writes the `.` after it and lists what it has.
    Package,
    /// An Emmet abbreviation, its label what was typed. Its markup is `written`.
    Abbreviation,
    /// A tag, an attribute, a value or an entity known without a server.
    Markup,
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
    /// A row that says no more than its label.
    pub(super) fn named(label: String, kind: CompletionKind) -> Self {
        Self { label, kind, detail: None, has_params: false, is_common: false, lambda: None, import: None, written: None }
    }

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
    /// What the text before the caret stands for as an Emmet abbreviation: the
    /// first row, whatever the others are filtered by.
    abbreviation: Option<CompletionItem>,
    /// The words the text has as the name of a value, which a method of that
    /// name does not stand for.
    values: HashSet<String>,
    /// The word `names` was looked up for; `None` for a popup that is not a
    /// word's.
    names_of: Option<String>,
    /// Whether the word is the name of a new declaration, which the buffer's
    /// words fit only as they are typed: not `Order` for `Order order`.
    declares: bool,
    /// The popup a thread makes of a long file's names (`open_for_later`), which
    /// this one stands in for until it is there.
    gathering: Option<Receiver<CompletionState>>,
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
    /// Whether that is an extension's answer, which waits for no server.
    asks_extension: bool,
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
            abbreviation: None,
            values: HashSet::new(),
            names_of: None,
            declares: false,
            gathering: None,
            lsp: Vec::new(),
            lsp_incomplete: false,
            selected: 0,
            pending_lsp: None,
            asks_extension: false,
            pending_at: anchor_byte,
            asked_of: None,
            language: None,
            lsp_asked_at: anchor_byte,
        }
    }

    /// Whether it was opened for a word, not after a `.` or for a path.
    pub(super) fn is_of_a_word(&self) -> bool {
        self.names_of.is_some()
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

    /// A popup for a word, empty until the one that `gather` makes on a thread is
    /// there, of which `wake` tells.
    pub(super) fn open_for_later(
        anchor_byte: usize,
        gather: impl FnOnce() -> CompletionState + Send + 'static,
        wake: impl FnOnce() + Send + 'static,
    ) -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            // Nobody waits for that of a word that has ended.
            if tx.send(gather()).is_ok() {
                wake();
            }
        });
        Self { gathering: Some(rx), ..Self::open_for_a_word(anchor_byte, Vec::new()) }
    }

    /// Whether a thread is still making its list.
    pub(super) fn is_gathering(&self) -> bool {
        self.gathering.is_some()
    }

    /// Takes over the list a thread has made, if it is there.
    pub(super) fn poll_gathered(&mut self) {
        let Some(rx) = &self.gathering else { return };
        match rx.try_recv() {
            Ok(found) => {
                self.gathering = None;
                (self.local, self.names, self.members, self.values) = (found.local, found.names, found.members, found.values);
                (self.members_of, self.names_of, self.declares) = (found.members_of, found.names_of, found.declares);
                if self.lsp.is_empty() {
                    self.candidates = found.candidates;
                } else {
                    self.gather_candidates();
                }
            }
            Err(TryRecvError::Disconnected) => self.gathering = None,
            Err(TryRecvError::Empty) => {}
        }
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
    /// not ready is asked by `follow_server` once it is. Where there is none, an
    /// extension may have completions of its own.
    pub(super) fn ask_server(&mut self, doc: &mut Document, lsp: &mut LspState, cursor_byte: usize, trigger: CompletionTrigger) {
        self.asked_of = Some(lsp.completion_server(doc));
        self.language = doc.language;
        self.pending_at = cursor_byte;
        self.pending_lsp = lsp.request_completion(doc, cursor_byte, trigger);
        self.asks_extension = false;
        if self.pending_lsp.is_none() && self.asked_of == Some(CompletionServer::Absent) {
            self.pending_lsp = extension_items::ask(doc, cursor_byte, lsp.waker());
            self.asks_extension = self.pending_lsp.is_some();
        }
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
        if server < CompletionServer::Importing && !self.asks_extension {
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
        if self.is_gathering() {
            return word.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-');
        }
        self.asked_of.is_some_and(|asked_of| {
            server.is_on_its_way() || server > asked_of || (server > CompletionServer::Absent && self.wants_lsp_refresh(cursor_byte))
        }) && word.chars().all(|c| c.is_alphanumeric() || c == '_')
    }

    /// Whether the popup only waits for its server to be ready, showing
    /// nothing for the word before `cursor_byte`: another may take its place.
    pub(super) fn is_only_waiting(&self, text: &str, cursor_byte: usize) -> bool {
        self.pending_lsp.is_none() && !self.is_gathering() && self.visible(text, cursor_byte).is_empty()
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

    /// Lists `items` beside what the server answers.
    pub(super) fn add_known(&mut self, items: impl Iterator<Item = CompletionItem>) {
        self.local.extend(items);
        self.gather_candidates();
    }

    /// Shows `item`, an abbreviation that starts at the anchor, or none.
    pub(super) fn set_abbreviation(&mut self, item: Option<CompletionItem>) {
        self.abbreviation = item;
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
        // One that was typed on since is another one, or none.
        visible.splice(0..0, self.abbreviation.iter().filter(|item| item.label == prefix));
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
}

#[cfg(test)]
#[path = "completion_test.rs"]
mod completion_test;
