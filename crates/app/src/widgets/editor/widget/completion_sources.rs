//! Where the items of the completion popup come from without a language server.

use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use fg_core::{Document, Language, Project};
use fg_extension::TypeLibrary;
use syntax::{IncrementalParser, MemberView, Tree};

use super::import_path;
use super::type_lookup::{KnownTypes, ParsedFile, TypeLookup, address_of};
use crate::free_members::FreeMembers;
use crate::widgets::editor::completion::{CompletionItem, CompletionKind, CompletionState, filter_and_rank};
use crate::widgets::editor::name_completion::Names;
use crate::widgets::editor::templates;
use crate::widgets::editor::templates::{UserTemplates, word_before_cursor};
use crate::widgets::editor::text_offset::{byte_to_char, char_to_byte};

/// The active language's live templates (from its extension) and any
/// user-defined overrides for it (`custom_templates.for_language`) — the
/// pairing both the Tab-trigger interception and the completion popup's
/// `Template` candidate sourcing/acceptance need, factored out once a second
/// and third call site wanted it.
pub(super) fn language_template_tables(
    language: Option<Language>,
    custom_templates: &UserTemplates,
) -> (Vec<templates::Template>, &[templates::UserTemplate]) {
    match language {
        Some(language) => (
            syntax::language_snippets(language),
            custom_templates.for_language(language.id()),
        ),
        None => (Vec::new(), &[]),
    }
}

/// The popup for the word `current_run`, which starts at `anchor_byte`. Where
/// it names something new, the names its type suggests come first and no
/// template fits. `site` is what the language's extension says of the place,
/// where names may be spelled with `-`.
fn word_popup(
    text: &str,
    site: Option<fg_extension::CompletionSite>,
    anchor_byte: usize,
    current_run: &str,
    language: Option<Language>,
    tree: Option<&Tree>,
    custom_templates: &UserTemplates,
) -> CompletionState {
    let mut candidates = word_completion_candidates(text, current_run, language, custom_templates);
    let dashed_names = site.map(|_| templates::dashed_names_in(text)).unwrap_or_default();
    candidates.extend(dashed_names.into_iter().filter(|name| name != current_run).map(|label| CompletionItem::named(label, CompletionKind::Word)));
    let new_names = tree.zip(language).and_then(|(tree, language)| syntax::declared_names(tree, text, language, anchor_byte));
    let Some(new_names) = new_names else { return CompletionState::open_for_a_word(anchor_byte, candidates) };
    candidates.retain(|item| item.kind != CompletionKind::Template && !new_names.contains(&item.label));
    candidates.extend(new_names.into_iter().map(|label| CompletionItem::named(label, CompletionKind::NewName)));
    CompletionState::open_for_a_new_name(anchor_byte, candidates)
}

/// Word-completion's real candidate source, fed into
/// `CompletionState::open` by both the `Ctrl+Space` and just-typed-character
/// triggers above: every distinct identifier-shaped token already in `text`
/// (`templates::identifiers_in`, excluding `current_run` — the word
/// currently being typed itself), the active language's live-template
/// triggers (built-in + user-defined, plus the always-on global group) as
/// `Template` candidates, and — Java/Kotlin only — the language's own
/// keyword list as `Keyword` candidates.
pub(super) fn word_completion_candidates(
    text: &str,
    current_run: &str,
    language: Option<Language>,
    custom_templates: &UserTemplates,
) -> Vec<CompletionItem> {
    let keywords = language.map(syntax::language_keywords).unwrap_or_default();
    // A keyword the text has is listed once, as one.
    let known: HashSet<&str> = keywords.iter().map(String::as_str).chain([current_run]).collect();
    let mut candidates: Vec<CompletionItem> = templates::identifiers_in(text)
        .into_iter()
        .filter(|word| !known.contains(word.as_str()))
        .map(|label| CompletionItem::named(label, CompletionKind::Word))
        .collect();

    let (language_templates, language_custom) = language_template_tables(language, custom_templates);
    let template_labels = language_templates
        .into_iter()
        .map(|t| t.trigger)
        .chain(language_custom.iter().map(|t| t.trigger.clone()))
        .chain(templates::global_templates().into_iter().map(|t| t.trigger))
        .chain(custom_templates.global.iter().map(|t| t.trigger.clone()));
    candidates.extend(template_labels.map(|label| CompletionItem::named(label, CompletionKind::Template)));

    candidates.extend(keywords.into_iter().map(|label| CompletionItem::named(label, CompletionKind::Keyword)));

    candidates
}

/// How long a file is, in bytes, whose words and members take longer to gather
/// than a frame may: some 9,000 lines.
const LONG_FILE: usize = 256 * 1024;

/// The popup for the word before `cursor_byte`, which starts at `anchor_byte`,
/// with all that it may name. In a long file it is empty until a thread has
/// gathered that, so that typing does not wait for it.
#[expect(clippy::too_many_arguments, reason = "all of it is `show`'s own state, asked when a popup opens")]
pub(super) fn open_word_popup(
    ctx: &egui::Context,
    doc: &Document,
    parser: &Option<IncrementalParser>,
    project: Option<&Project>,
    lsp: &crate::lsp_state::LspState,
    config_properties: &crate::panels::config_properties::ConfigPropertiesState,
    text: &str,
    site: Option<fg_extension::CompletionSite>,
    anchor_byte: usize,
    cursor_byte: usize,
    custom_templates: &UserTemplates,
) -> CompletionState {
    let tree = parser.as_ref().and_then(|parser| parser.tree());
    if let Some((language, sources)) = doc.language.zip(NameSources::of(doc, lsp, config_properties)) {
        let known = KnownTypes { project, library: sources.library.as_deref(), free_members: &sources.free_members, path: &doc.path };
        let path = tree.and_then(|tree| import_candidates(language, tree, text, cursor_byte, known));
        if let Some(path) = path.filter(|path| !filter_and_rank(path, &text[anchor_byte..cursor_byte]).is_empty()) {
            return CompletionState::open(anchor_byte, path);
        }
    }
    if text.len() < LONG_FILE {
        let mut state = word_popup(text, site, anchor_byte, &text[anchor_byte..cursor_byte], doc.language, tree, custom_templates);
        follow_names(&mut state, doc, parser, project, lsp, config_properties, text, cursor_byte);
        return state;
    }
    let sources = NameSources::of(doc, lsp, config_properties);
    let (project, tree) = (project.cloned(), tree.cloned());
    let (language, text, custom_templates, ctx) = (doc.language, text.to_string(), custom_templates.clone(), ctx.clone());
    CompletionState::open_for_later(anchor_byte, move || {
        let word = &text[anchor_byte..cursor_byte];
        let mut state = word_popup(&text, site, anchor_byte, word, language, tree.as_ref(), &custom_templates);
        if let (Some(sources), Some(tree)) = (sources, &tree) {
            sources.add_to(&mut state, project.as_ref(), tree, &text, cursor_byte);
        }
        state
    }, move || ctx.request_repaint())
}

/// Has `state`, the popup of a word, show the members it may name and what
/// other files declare that starts like it, unless a language server tells of
/// them.
#[expect(clippy::too_many_arguments, reason = "all of it is `show`'s own state, asked while a popup is open")]
pub(super) fn follow_names(
    state: &mut CompletionState,
    doc: &Document,
    parser: &Option<IncrementalParser>,
    project: Option<&Project>,
    lsp: &crate::lsp_state::LspState,
    config_properties: &crate::panels::config_properties::ConfigPropertiesState,
    text: &str,
    cursor_byte: usize,
) {
    if state.is_gathering() {
        return;
    }
    let Some(tree) = parser.as_ref().and_then(|parser| parser.tree()) else { return };
    let Some(sources) = NameSources::of(doc, lsp, config_properties) else { return };
    sources.add_to(state, project, tree, text, cursor_byte);
}

/// Where the names a word may stand for come from while no server knows them.
struct NameSources {
    language: Language,
    path: PathBuf,
    library: Option<Arc<dyn TypeLibrary>>,
    free_members: Arc<FreeMembers>,
}

impl NameSources {
    /// Those of `doc`. `None` where its server tells of them.
    fn of(
        doc: &Document,
        lsp: &crate::lsp_state::LspState,
        config_properties: &crate::panels::config_properties::ConfigPropertiesState,
    ) -> Option<Self> {
        let language = doc.language.filter(|_| !lsp.completion_server(doc).knows_the_project())?;
        let (library, free_members) = (config_properties.type_library.library(), config_properties.free_members.found());
        Some(Self { language, path: doc.path.clone(), library, free_members })
    }

    /// Has `state` follow the word before `cursor_byte` of `text`, whose tree is
    /// `tree`.
    fn add_to(&self, state: &mut CompletionState, project: Option<&Project>, tree: &Tree, text: &str, cursor_byte: usize) {
        let library = self.library.as_deref();
        state.follow_members(text, self.library.as_ref().map(address_of), |byte| {
            let known = KnownTypes { project, library, free_members: &self.free_members, path: &self.path };
            implicit_members(self.language, tree, text, byte, known)
        });
        state.follow_names(text, cursor_byte, |word, byte| {
            let names = Names { free_members: &self.free_members, library, path: &self.path };
            names.fitting(word, tree, text, self.language, byte)
        });
    }
}

/// How the language's extension wants completion to work at `byte`, if the
/// plain word rule does not fit there.
pub(super) fn completion_site_at(
    language: Option<Language>,
    parser: &Option<IncrementalParser>,
    text: &str,
    byte: usize,
) -> Option<fg_extension::CompletionSite> {
    syntax::completion_site(parser.as_ref()?.tree()?, text, language?, byte)
}

/// The byte the word being typed at `cursor_char` starts at: the extension's
/// answer, else the run of identifier characters before it.
pub(super) fn completion_word_start(site: Option<fg_extension::CompletionSite>, text: &str, cursor_char: usize) -> usize {
    match site {
        Some(site) => site.word_start,
        None => char_to_byte(text, word_before_cursor(text, cursor_char).start),
    }
}

/// A popup holding only the language server's answer, empty until it lands.
/// `None` when no server is running for the document.
fn server_popup(
    doc: &mut Document,
    lsp: &mut crate::lsp_state::LspState,
    anchor_byte: usize,
    cursor_byte: usize,
) -> Option<CompletionState> {
    let mut state = CompletionState::open(anchor_byte, Vec::new());
    state.ask_server(doc, lsp, cursor_byte, crate::lsp_state::CompletionTrigger::Typing);
    state.has_pending_lsp().then_some(state)
}

/// The popup of a tag, an attribute, its value or an entity: the server's
/// answer, and the names that are known without one where it runs not or does
/// not know them. `None` when there is neither.
pub(super) fn markup_popup(
    doc: &mut Document,
    lsp: &mut crate::lsp_state::LspState,
    parser: &Option<IncrementalParser>,
    text: &str,
    anchor_byte: usize,
    cursor_byte: usize,
) -> Option<CompletionState> {
    let mut asked = server_popup(doc, lsp, anchor_byte, cursor_byte);
    let tree = parser.as_ref().and_then(|parser| parser.tree());
    let known = tree.zip(doc.language).and_then(|(tree, language)| syntax::markup_names(tree, text, language, cursor_byte));
    let Some(known) = known.filter(|known| !known.names.is_empty() && (known.beside_server || asked.is_none())) else {
        return asked;
    };
    let items = known.names.into_iter().map(|name| CompletionItem {
        detail: name.detail,
        // The value that is there already stays.
        written: name.written.filter(|_| !text[cursor_byte..].starts_with('=')),
        ..CompletionItem::named(name.label, CompletionKind::Markup)
    });
    match &mut asked {
        Some(state) => state.add_known(items),
        None => asked = Some(CompletionState::open(anchor_byte, items.collect())),
    }
    asked
}

/// `text` as it will be once the member after the `.` ending at `byte` has a
/// name, and its tree. A `.` with nothing after it can break the parse of the
/// whole class around it (`this.` right before the method's `}`), which would
/// then have no members to offer. `text` must be what `parser` last parsed.
pub(super) fn with_a_member_named(parser: &mut IncrementalParser, text: &str, byte: usize) -> (Tree, String) {
    let mut completed = text.to_string();
    if !text[byte..].starts_with(|c: char| c.is_alphanumeric() || c == '_') {
        completed.insert(byte, 'x');
    }
    let tree = parser.parse_aside(&completed, syntax::diff_edit(text, &completed));
    (tree, completed)
}

/// Whether a `.` typed after `before` asks for the members of what is there: a
/// name, a call, a string or an indexed value, or one of these followed by `?`
/// or `!` (`foo?.`, `foo!!.`). It may be on a line of its own, below them.
pub(super) fn ends_a_receiver(before: &str) -> bool {
    let trimmed = before.trim_end();
    let blanks = &before[trimmed.len()..];
    (blanks.is_empty() || blanks.contains('\n'))
        && trimmed.ends_with(|c: char| {
            c.is_alphanumeric() || matches!(c, '_' | ')' | ']' | '}' | '"' | '\'' | '`' | '?' | '!')
        })
}

/// Dot-completion's candidates — the one entry point the trigger above
/// calls. What is written before the `.`, of which `receiver` is the last
/// word, is resolved by whichever extension models `language`
/// (`syntax::receiver_type`): the type the cursor sits in for `this`, its
/// supertype for `super`, a variable's declared type, or a type named itself
/// (its static members), then the type of each member that follows. The last
/// type's members come from this file, from the project file named after the
/// type (`codegen::find_type_source_of_any`), be it in another language that
/// `language` reads, or from the library, plus, for a value, the
/// inherited ones found the same way and the functions of the project and its
/// libraries that extend one of those types (`syntax::FreeMember`). Anything
/// unresolvable, or without members, is
/// `None`: don't open the popup, not an error. A language no extension models
/// never resolves at all.
pub(super) fn dot_completion_candidates(
    language: Language,
    tree: &Tree,
    source: &str,
    cursor_byte: usize,
    receiver: &str,
    known: KnownTypes,
) -> Option<Vec<CompletionItem>> {
    let found = syntax::receiver_type(tree, source, language, cursor_byte, receiver)?;
    let edited = Rc::new(ParsedFile {
        language,
        tree: tree.clone(),
        source: source.to_string(),
    });
    let types = TypeLookup::new(language, known, edited.clone()).seen_from(cursor_byte);
    Some(types.offered(found, &edited)?).filter(|items| !items.is_empty())
}

/// How many types of one name have their members listed together.
const MAX_TYPES_TO_IMPORT: usize = 3;

/// What [`dot_completion_candidates`] would give behind the `.` at
/// `receiver_end` of `text` if the file imported the type that `receiver`, the
/// word before it, names. Each item brings that import. Where several types have
/// the name, the package of its own is said with each. `named` is `text` with a
/// member named there, and its tree.
fn candidates_by_import(
    language: Language,
    parser: &mut IncrementalParser,
    text: &str,
    (tree, completed): (&Tree, &str),
    receiver_end: usize,
    receiver: &str,
    known: KnownTypes,
) -> Option<Vec<CompletionItem>> {
    let start = receiver_end.checked_sub(receiver.len()).filter(|_| !receiver.is_empty() && completed[..receiver_end].ends_with(receiver))?;
    let names = Names { free_members: known.free_members, library: known.library, path: known.path };
    let mut types = names.types_called(receiver, tree, completed, language, start);
    types.truncate(MAX_TYPES_TO_IMPORT);
    let mut offered = Vec::new();
    for qualified_name in &types {
        let Some(edit) = syntax::import_edit(tree, completed, language, qualified_name).filter(|edit| edit.byte <= start) else { continue };
        let mut imported = completed.to_string();
        imported.insert_str(edit.byte, &edit.text);
        let tree = parser.parse_aside(&imported, syntax::diff_edit(text, &imported));
        let end = receiver_end + edit.text.len();
        for mut item in dot_completion_candidates(language, &tree, &imported, end, receiver, known).unwrap_or_default() {
            item.import = Some(qualified_name.clone());
            if types.len() > 1 {
                let package = syntax::split_name(qualified_name).0;
                item.detail = Some(item.detail.map_or_else(|| package.to_string(), |detail| format!("{detail} · {package}")));
            }
            offered.push(item);
        }
    }
    Some(offered).filter(|items| !items.is_empty())
}

/// What the path of the `import` that `cursor_byte` is in may go on with. `None`
/// where there is no such path, or nothing is known for it.
fn import_candidates(language: Language, tree: &Tree, text: &str, cursor_byte: usize, known: KnownTypes) -> Option<Vec<CompletionItem>> {
    let site = syntax::import_site(tree, text, language, cursor_byte)?;
    let found = import_path::candidates(language, &site, text, cursor_byte, &known, |type_| {
        let edited = Rc::new(ParsedFile { language, tree: tree.clone(), source: text.to_string() });
        TypeLookup::new(language, known, edited.clone()).offered(type_, &edited).unwrap_or_default()
    });
    Some(found).filter(|found| !found.is_empty())
}

/// The members of what ends at the `.` before `anchor_byte` of `text`, which is
/// what `parser` last parsed: in an `import`, what its path may go on with; with
/// the import that a type named there lacks,
/// else by what the file knows. The import goes first, as an extension may tell
/// of `List` without one. `None` where nothing is found.
pub(super) fn members_behind_the_dot(
    language: Language,
    parser: &mut IncrementalParser,
    text: &str,
    anchor_byte: usize,
    known: KnownTypes,
) -> Option<Vec<CompletionItem>> {
    let receiver_end = anchor_byte.checked_sub(1)?;
    let is_import = parser.tree().is_some_and(|tree| syntax::import_site(tree, text, language, anchor_byte).is_some());
    if is_import {
        return import_candidates(language, parser.tree()?, text, anchor_byte, known);
    }
    let word = word_before_cursor(text, byte_to_char(text, receiver_end));
    let receiver = &text[char_to_byte(text, word.start)..receiver_end];
    let (tree, completed) = with_a_member_named(parser, text, anchor_byte);
    candidates_by_import(language, parser, text, (&tree, &completed), receiver_end, receiver, known)
        .or_else(|| dot_completion_candidates(language, &tree, &completed, receiver_end, receiver, known))
}

/// What the word that starts at `byte` may name without a receiver: the members
/// of what `this` is there and around it (`syntax::implicit_receivers`). A
/// nearer one hides those of its name, and what every value has is left out:
/// nobody looks for `equals` there.
pub(super) fn implicit_members(language: Language, tree: &Tree, source: &str, byte: usize, known: KnownTypes) -> Vec<CompletionItem> {
    let receivers = syntax::implicit_receivers(tree, source, language, byte);
    if receivers.is_empty() {
        return Vec::new();
    }
    let edited = Rc::new(ParsedFile { language, tree: tree.clone(), source: source.to_string() });
    let types = TypeLookup::new(language, known, edited.clone()).seen_from(byte);
    let mut offered: Vec<CompletionItem> = Vec::new();
    for receiver in receivers {
        let nearer: HashSet<(String, bool)> =
            offered.iter().map(|item| (item.label.clone(), item.kind == CompletionKind::Method)).collect();
        let mut items = types.offered(receiver.clone(), &edited).unwrap_or_default();
        // Without it there is no such `this`. One import at a time: its own is
        // the one that is missed first.
        if let Some(import) = types.import_of_this(&receiver) {
            items.iter_mut().filter(|item| item.import.is_none()).for_each(|item| item.import = Some(import.clone()));
        }
        offered.extend(items.into_iter().filter(|item| !item.is_common && !nearer.contains(&(item.label.clone(), item.kind == CompletionKind::Method))));
    }
    offered
}

/// What a type seen as `view` has of those it extends.
pub(super) fn inherited_view(view: MemberView) -> Option<MemberView> {
    match view {
        MemberView::Inside | MemberView::Inherited => Some(MemberView::Inherited),
        MemberView::Outside => Some(MemberView::Outside),
        MemberView::StaticWithInherited | MemberView::StaticInside | MemberView::InheritedStatic => Some(MemberView::InheritedStatic),
        MemberView::Static | MemberView::Constructors | MemberView::Overridable => None,
    }
}
