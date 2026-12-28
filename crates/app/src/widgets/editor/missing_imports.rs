//! Marks the types a file uses without having them, while no language server
//! does: those that neither the file declares or imports nor its package or
//! what it extends has, and that the project or its libraries have somewhere
//! else, for Alt+Enter to import. Looked for on a thread, once the file was left
//! alone for a moment, together with the imports that are wrong
//! (`wrong_imports`) and the members of a value named without one
//! (`static_uses`).
//!
//! A name is only marked when everything that could bring it is known. One
//! whole package that is imported and not found, or a supertype, leaves the
//! names they may have unmarked.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use fg_core::{Diagnostic, Document, Language, Project, Severity};
use fg_extension::TypeLibrary;
use fg_i18n::msg;
use syntax::{IncrementalParser, InputEdit, NameSite, Tree};

use super::background_marks::{BackgroundMarks, Found};
use super::name_completion::Names;
use super::static_uses;
use super::widget::{TypesByName, types_inherited};
use super::wrong_imports::wrong_imports;
use crate::free_members::FreeMembers;
use crate::lsp_state::{CompletionServer, LspState};
use crate::panels::config_properties::ConfigPropertiesState;

/// The `Document::analyzer_diagnostics` keys of the marks: those of imports, wrong
/// ones and missing ones, and those of `static_uses`.
const MARKS: &str = "missing-imports";
const STATIC_USES: &str = "static-uses";

/// What tells of all that a file may name.
#[derive(Clone)]
pub(super) struct AllNames {
    pub library: Arc<dyn TypeLibrary>,
    pub free_members: Arc<FreeMembers>,
    /// Whether those are all. The library is else the language's own types alone.
    pub is_complete: bool,
    /// Whether what neither has is nowhere (`TypeLibraryState::has_all_libraries`).
    pub has_all_libraries: bool,
}

/// What is looked at without a language server.
#[derive(Default)]
pub struct MissingImports {
    imports: BackgroundMarks,
    static_uses: BackgroundMarks,
}

impl MissingImports {
    /// Called for the document on screen, once a frame. `names` is `None` while
    /// not all are known, which leaves the marks there are.
    fn update(&mut self, ctx: &egui::Context, doc: &mut Document, tree: Option<&Tree>, text: &str, names: Option<AllNames>) {
        let (Some(names), Some(tree), Some(language)) = (names, tree, doc.language) else { return };
        let stamp = (doc.buffer.revision(), Arc::as_ptr(&names.library).addr(), Arc::as_ptr(&names.free_members).addr(), names.is_complete);
        let path = doc.path.clone();
        let found = self.imports.update(ctx, &path, stamp, || {
            let (tree, text, path) = (tree.clone(), text.to_string(), path.clone());
            move || {
                let types = TypesByName::new(language, &tree, &text, Some(&*names.library), &names.free_members, &path);
                let mut found = wrong_imports(&types, &path, &names);
                if names.is_complete {
                    found.marks.extend(missing(&tree, &text, language, &path, &names));
                }
                found
            }
        });
        if let Some(found) = found {
            put(doc, MARKS, found.marks);
            doc.import_fixes = found.fixes;
        }
    }

    /// The same for `static_uses`, which the file itself mostly tells: with what
    /// is known so far.
    fn update_static_uses(
        &mut self,
        ctx: &egui::Context,
        doc: &mut Document,
        tree: Option<&Tree>,
        text: &str,
        library: Option<Arc<dyn TypeLibrary>>,
        free_members: Arc<FreeMembers>,
    ) {
        let (Some(tree), Some(language)) = (tree, doc.language) else { return };
        let of_library = library.as_ref().map_or(0, |library| Arc::as_ptr(library).addr());
        let stamp = (doc.buffer.revision(), of_library, Arc::as_ptr(&free_members).addr(), false);
        let path = doc.path.clone();
        let found = self.static_uses.update(ctx, &path, stamp, || {
            let (tree, text, path) = (tree.clone(), text.to_string(), path.clone());
            move || {
                let types = TypesByName::new(language, &tree, &text, library.as_deref(), &free_members, &path);
                Found { marks: static_uses::marks(&types), ..Found::default() }
            }
        });
        if let Some(found) = found {
            put(doc, STATIC_USES, found.marks);
        }
    }

    /// Takes the marks off `doc`, which a language server tells of now.
    pub(super) fn forget(&mut self, doc: &mut Document) {
        self.imports.forget(&doc.path);
        self.static_uses.forget(&doc.path);
        for key in [MARKS, STATIC_USES] {
            doc.analyzer_diagnostics.remove(key);
        }
        doc.import_fixes.clear();
    }
}

fn put(doc: &mut Document, key: &str, marks: Vec<Diagnostic>) {
    if marks.is_empty() {
        doc.analyzer_diagnostics.remove(key);
    } else {
        doc.analyzer_diagnostics.insert(key.to_string(), marks);
    }
}

/// Marks what `doc`, on screen, imports wrongly or uses without an import, and
/// what it names of a value where there is none, unless a language server tells.
/// Of the libraries only the language's own is opened for that: the others wait
/// for an edit, and until then only the imports of what that one has are checked.
pub(super) fn mark(
    ctx: &egui::Context,
    doc: &mut Document,
    parser: Option<&IncrementalParser>,
    project: Option<&Project>,
    lsp: &LspState,
    known: &mut ConfigPropertiesState,
    text: &str,
) {
    let Some(language) = doc.language else { return };
    if lsp.completion_server(doc) != CompletionServer::Absent {
        return known.missing_imports.forget(doc);
    }
    known.type_library.poll();
    if doc.read_only || !known.type_library.has_types_of(language) && known.type_library.library().is_none() {
        return;
    }
    let tree = parser.and_then(|parser| parser.tree());
    // The language's own types, which run no build tool: all that a file extends
    // has to be known.
    known.type_library.ensure_opened(language, false);
    let (library, free_members) = (known.type_library.library(), known.free_members.found());
    known.missing_imports.update_static_uses(ctx, doc, tree, text, library, free_members);
    let is_complete = known.type_library.is_complete();
    if !is_complete && !known.type_library.has_own_types_only() {
        return;
    }
    if let Some(project) = project.filter(|_| is_complete) {
        known.free_members.refresh(language, project, true);
    }
    let library = known.type_library.library().filter(|_| !is_complete || known.free_members.has_types_of(language));
    let names = library.map(|library| AllNames {
        library,
        free_members: known.free_members.found(),
        is_complete,
        has_all_libraries: known.type_library.has_all_libraries(),
    });
    known.missing_imports.update(ctx, doc, tree, text, names);
}

/// Keeps the marks of `doc` on their names through `edit`. One of a name that
/// was changed goes.
pub(super) fn move_marks(doc: &mut Document, edit: &InputEdit) {
    for key in [MARKS, STATIC_USES] {
        let Some(marks) = doc.analyzer_diagnostics.get_mut(key) else { continue };
        marks.retain(|mark| mark.range.end < edit.start_byte || mark.range.start >= edit.old_end_byte);
        for mark in marks.iter_mut().filter(|mark| mark.range.start >= edit.old_end_byte) {
            let moved = |byte: usize| byte - edit.old_end_byte + edit.new_end_byte;
            mark.range = moved(mark.range.start)..moved(mark.range.end);
        }
    }
    crate::linting::move_fixes(&mut doc.import_fixes, edit);
}

/// The marks of the file at `path`, whose text is `text`.
fn missing(tree: &Tree, text: &str, language: Language, path: &Path, names: &AllNames) -> Vec<Diagnostic> {
    let used = syntax::types_in_use(tree, text, language);
    let Some(mut site) = used.iter().find_map(|used| syntax::name_site(tree, text, language, used.range.start)) else { return Vec::new() };
    // A function of the name may be what is meant.
    site.types_only = false;
    let AllNames { library, free_members, .. } = names;
    let types = || free_members.types_seen_from(language).map(|(.., free)| free.qualified_name.as_str());
    let functions = free_members.of(language).map(|(_, free)| free.qualified_name.as_str());
    let packages = types().chain(functions).map(|name| syntax::split_name(name).0).collect();
    let project = OfProject { types: types().collect(), packages };
    let whole: Vec<&str> = site.known.iter().filter_map(|known| known.strip_suffix(".*")).collect();
    let is_known = |package: &str| project.packages.contains(package) || project.types.contains(package) || library.has_package(package) || library.has_type(package);
    if !whole.iter().all(|package| is_known(package)) {
        return Vec::new();
    }

    let names = Names { free_members, library: Some(&**library), path };
    let mut inherited = None;
    // Whether each is missing, then whether a function is called that.
    let mut told: HashMap<&str, (bool, bool)> = HashMap::new();
    let mut marks = Vec::new();
    for used in used {
        let name = &text[used.range.clone()];
        let (is_missing, is_a_function) = *told.entry(name).or_insert_with(|| {
            let is_known = site.has(name) || is_in_reach(name, &site, &whole, &project, &**library);
            if is_known {
                return (false, false);
            }
            let (is_missing, is_a_function) = names.types_to_import(name, language, &site);
            let of_package = || if site.package.is_empty() { name.to_string() } else { format!("{}.{name}", site.package) };
            (is_missing && !syntax::is_made_by_the_build(path, language, &of_package()), is_a_function)
        });
        if !is_missing || (used.is_called && is_a_function) {
            continue;
        }
        if used.is_in_a_body {
            let inherited = inherited.get_or_insert_with(|| types_inherited(language, tree, text, &**library, free_members, path));
            if inherited.as_ref().is_none_or(|inherited| inherited.has(name)) {
                continue;
            }
        }
        marks.push(Diagnostic { range: used.range, severity: Severity::Error, message: msg::name_without_import(name), server: None });
    }
    marks
}

/// The project's types by their names in full, and what it declares anything in.
struct OfProject<'a> {
    types: HashSet<&'a str>,
    packages: HashSet<&'a str>,
}

/// Whether the package of the file or one of the `whole` ones it imports has a
/// type called `name`.
fn is_in_reach(name: &str, site: &NameSite, whole: &[&str], project: &OfProject, library: &dyn TypeLibrary) -> bool {
    let in_full = |package: &str| if package.is_empty() { name.to_string() } else { format!("{package}.{name}") };
    let mut all = whole.iter().copied().chain([site.package.as_str()]).map(in_full);
    all.any(|name| project.types.contains(name.as_str()) || library.has_type_name(&name))
}

#[cfg(test)]
#[path = "missing_imports_test.rs"]
mod missing_imports_test;
