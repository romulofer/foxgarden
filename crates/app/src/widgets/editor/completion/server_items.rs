//! Completion items out of a language server's reply.

use fg_core::Language;

use super::{CompletionItem, CompletionKind};
use crate::widgets::editor::server_insertion;
use crate::widgets::editor::server_insertion::ServerInsertion;

/// One item from a server's completion reply: the popup row, plus the
/// edits the server wants applied elsewhere in the file when it is
/// accepted (`CompletionItem::additional_text_edits`; the `import` a type
/// from another package needs, typically).
#[derive(Debug, Clone)]
pub(in crate::widgets::editor) struct LspCandidate {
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
pub(in crate::widgets::editor) struct LspReply {
    pub(super) items: Vec<LspCandidate>,
    pub(super) incomplete: bool,
}

/// Decodes a raw `textDocument/completion` response (`PLAN.md` Track 20
/// Phase 5) into this popup's own `CompletionItem`s. `None`/a parse
/// failure (a malformed or absent response) is just an empty `Vec` — one
/// missing/broken source is never a reason to fail the whole popup, same
/// spirit as every other LSP source in this app degrading silently.
pub(super) fn from_lsp_response(value: serde_json::Value) -> LspReply {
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
        Some(
            lsp_types::CompletionItemKind::CLASS
            | lsp_types::CompletionItemKind::INTERFACE
            | lsp_types::CompletionItemKind::ENUM
            | lsp_types::CompletionItemKind::STRUCT,
        ) => CompletionKind::Type,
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
pub(super) fn tell_what_it_takes(item: &mut CompletionItem, language: Language) {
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
pub(super) fn bare_label_and_has_params(raw: &str) -> (String, bool) {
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
