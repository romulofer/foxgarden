//! The signatures of the call at the caret without a language server, and the
//! types a file's types inherit from.

use std::collections::HashSet;
use std::path::Path;
use std::rc::Rc;

use fg_core::{Document, Language, Project};
use fg_extension::TypeLibrary;
use syntax::{MemberView, Tree, TypeMember};

use super::type_lookup::{KnownTypes, ParsedFile, TypeLookup, TypePlace, address_of, before_arguments};
use crate::free_members::FreeMembers;
use crate::widgets::editor::parameter_info;
use crate::widgets::editor::parameter_info::ParameterInfoState;

/// Looks up what the call `info` wants to know of may take, in the project's
/// files and the libraries.
pub(super) fn find_signatures(
    info: &mut ParameterInfoState,
    caret: &parameter_info::Caret,
    doc: &Document,
    project: Option<&Project>,
    lsp: &crate::lsp_state::LspState,
    config_properties: &mut crate::panels::config_properties::ConfigPropertiesState,
) {
    let address = |library: &Option<std::sync::Arc<dyn TypeLibrary>>| library.as_ref().map(address_of);
    config_properties.type_library.poll();
    if info.wanted(address(&config_properties.type_library.library())).is_none() {
        return;
    }
    let has_no_server = lsp.completion_server(doc) == crate::lsp_state::CompletionServer::Absent;
    config_properties.type_library.refresh(caret.language, has_no_server);
    let library = config_properties.type_library.library();
    let Some(start) = info.wanted(address(&library)) else { return };
    let free_members = config_properties.free_members.found();
    let known = KnownTypes { project, library: library.as_deref(), free_members: &free_members, path: &doc.path };
    let tree = caret.parser.and_then(|parser| parser.tree());
    let found = tree.map(|tree| called_members(caret.language, tree, caret.text, start, known)).unwrap_or_default();
    let signatures = found.iter().map(|member| parameter_info::Signature::of_member(caret.language, member)).collect();
    info.set_found(signatures, address(&library));
}

/// What the call whose arguments start at `start` may be of: the methods, or
/// what creates a value, of the first type that has any, else the functions
/// declared outside of any type.
pub(super) fn called_members(language: Language, tree: &Tree, source: &str, start: usize, known: KnownTypes) -> Vec<TypeMember> {
    let targets = syntax::call_targets(tree, source, language, start);
    if targets.is_empty() {
        return Vec::new();
    }
    let edited = Rc::new(ParsedFile { language, tree: tree.clone(), source: source.to_string() });
    let types = TypeLookup::new(language, known, edited.clone()).seen_from(start);
    let unqualified = targets.iter().find(|target| target.is_unqualified).map(|target| target.name.clone());
    let of_types = targets.into_iter().map(|target| types.overloads(target, &edited)).find(|found| !found.is_empty());
    of_types.or_else(|| unqualified.map(|name| types.free_overloads(&name, &edited))).unwrap_or_default()
}

/// The types that a file has from what its own extend, declared inside of them.
pub(in crate::widgets::editor) struct TypesInherited<'a> {
    /// By their own names. Constants too, which read the same.
    names: HashSet<String>,
    /// What of the library is extended, by its names in full.
    of_library: Vec<String>,
    library: &'a dyn TypeLibrary,
}

impl TypesInherited<'_> {
    pub fn has(&self, name: &str) -> bool {
        self.names.contains(name) || self.of_library.iter().any(|holder| self.library.has_type(&format!("{holder}.{name}")))
    }
}

/// Those of the file at `path`, whose text is `source`. `None` when something it
/// extends is not found.
pub(in crate::widgets::editor) fn types_inherited<'a>(
    language: Language,
    tree: &Tree,
    source: &str,
    library: &'a dyn TypeLibrary,
    free_members: &FreeMembers,
    path: &Path,
) -> Option<TypesInherited<'a>> {
    let edited = Rc::new(ParsedFile { language, tree: tree.clone(), source: source.to_string() });
    let types = TypeLookup::new(language, KnownTypes { project: None, library: Some(library), free_members, path }, edited);
    let mut inherited = TypesInherited { names: HashSet::new(), of_library: Vec::new(), library };
    for place in types.ancestors()? {
        inherited.names.extend(types.members(&place, MemberView::StaticInside).into_iter().map(|member| member.name));
        if let TypePlace::Library { type_name, .. } = &place {
            let all = library.type_and_supertypes(language.id(), type_name);
            inherited.of_library.extend(all.iter().map(|name| before_arguments(name)));
        }
    }
    Some(inherited)
}
