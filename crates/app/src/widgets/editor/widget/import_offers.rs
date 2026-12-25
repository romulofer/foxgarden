//! The imports Alt+Enter offers for the names on a line.

use std::rc::Rc;

use fg_core::{Document, Language};
use fg_extension::CallTarget;
use syntax::{IncrementalParser, Tree};

use super::type_lookup::{KnownTypes, ParsedFile, TypeLookup};
use crate::widgets::editor::code_action::CodeActionGutter;
use crate::widgets::editor::completion::CompletionKind;
use crate::widgets::editor::name_completion::Names;
use crate::widgets::editor::text_offset::char_to_byte;

/// Has `gutter` offer the imports of the `name` (in chars) in `text`, as far as
/// what the project and its libraries declare has been read by now.
#[expect(clippy::too_many_arguments, reason = "all of it is `show`'s own state, asked once per Alt+Enter")]
pub(super) fn find_imports(
    gutter: &mut CodeActionGutter,
    doc: &Document,
    parser: &Option<IncrementalParser>,
    project: Option<&fg_core::Project>,
    lsp: &crate::lsp_state::LspState,
    config_properties: &mut crate::panels::config_properties::ConfigPropertiesState,
    text: &str,
    name: std::ops::Range<usize>,
) {
    let has_no_server = lsp.completion_server(doc) == crate::lsp_state::CompletionServer::Absent;
    let tree = parser.as_ref().and_then(|parser| parser.tree());
    let Some((language, tree)) = doc.language.zip(tree) else { return gutter.set_imports(doc, Vec::new(), true) };
    config_properties.type_library.ensure_opened(language, has_no_server);
    if let Some(project) = project {
        config_properties.free_members.refresh(language, project, true);
    }
    let library = config_properties.type_library.library();
    let free_members = config_properties.free_members.found();
    let names = Names { free_members: &free_members, library: library.as_deref(), path: &doc.path };
    let range = char_to_byte(text, name.start)..char_to_byte(text, name.end);
    let mut imports = names.imports_of(&text[range.clone()], tree, text, language, range.start);
    let known = KnownTypes { project, library: library.as_deref(), free_members: &free_members, path: &doc.path };
    imports.extend(extension_imports(language, tree, text, range.start, known));
    let is_all = !config_properties.type_library.loading() && !config_properties.free_members.reading();
    gutter.set_imports(doc, imports, is_all);
}

/// What the file may import of what extends the type of the value that the word
/// at `byte` is called on, or of a `this` around it (`syntax::extension_targets`),
/// each in full: those of the nearest that has the function.
pub(super) fn extension_imports(language: Language, tree: &Tree, source: &str, byte: usize, known: KnownTypes) -> Vec<String> {
    let targets = syntax::extension_targets(tree, source, language, byte);
    if targets.is_empty() {
        return Vec::new();
    }
    let edited = Rc::new(ParsedFile { language, tree: tree.clone(), source: source.to_string() });
    let types = TypeLookup::new(language, known, edited.clone()).seen_from(byte);
    targets.into_iter().flat_map(|alternatives| imports_of_any(alternatives, &types, &edited)).collect()
}

/// The imports of the first of `targets` there is something of, none when
/// `edited` has it.
fn imports_of_any(targets: Vec<CallTarget>, types: &TypeLookup, edited: &Rc<ParsedFile>) -> Vec<String> {
    for CallTarget { owner, name, .. } in targets {
        let mut items = types.offered(owner, edited).unwrap_or_default();
        items.retain(|item| item.label == name);
        // A function is the one called, where a property may have a value to call.
        let is_told = items.iter().any(|item| item.kind == CompletionKind::Method);
        let mut imports: Vec<String> = Vec::new();
        for import in items.into_iter().filter_map(|item| item.import) {
            // Overloads read the same.
            if !imports.contains(&import) {
                imports.push(import);
            }
        }
        if is_told || !imports.is_empty() {
            return imports;
        }
    }
    Vec::new()
}
