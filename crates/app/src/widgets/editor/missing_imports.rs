//! Marks the types a file uses without having them, while no language server
//! does: those that neither the file declares or imports nor its package or
//! what it extends has, and that the project or its libraries have somewhere
//! else, for Alt+Enter to import. Looked for on a thread, once the file was left
//! alone for a moment.
//!
//! A name is only marked when everything that could bring it is known. One
//! whole package that is imported and not found, or a supertype, leaves the
//! names they may have unmarked.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use fg_core::{Diagnostic, Document, Language, Project, Severity};
use fg_extension::TypeLibrary;
use fg_i18n::msg;
use syntax::{IncrementalParser, InputEdit, NameSite, Tree};

use super::name_completion::Names;
use super::widget::types_inherited;
use crate::free_members::FreeMembers;
use crate::lsp_state::{CompletionServer, LspState};
use crate::panels::config_properties::ConfigPropertiesState;

/// The `Document::analyzer_diagnostics` key of the marks.
const MARKS: &str = "missing-imports";

/// How long a file is left alone before it is looked at.
const PAUSE: Duration = Duration::from_millis(600);

/// What tells of all that a file may name.
#[derive(Clone)]
pub(super) struct AllNames {
    pub library: Arc<dyn TypeLibrary>,
    pub free_members: Arc<FreeMembers>,
}

/// The buffer's revision, then where the two of `AllNames` are in memory.
type Stamp = (u64, usize, usize);

struct Looked {
    stamp: Stamp,
    /// When the file last had another one.
    since: Instant,
    looking: Option<Receiver<Vec<Diagnostic>>>,
    is_done: bool,
}

/// By the file's path: two may be on screen.
#[derive(Default)]
pub struct MissingImports {
    files: HashMap<PathBuf, Looked>,
}

impl MissingImports {
    /// Called for the document on screen, once a frame. `names` is `None` while
    /// not all are known, which leaves the marks there are.
    pub(super) fn update(&mut self, ctx: &egui::Context, doc: &mut Document, tree: Option<&Tree>, text: &str, names: Option<AllNames>) {
        let (Some(names), Some(tree), Some(language)) = (names, tree, doc.language) else { return };
        let address = |of: *const ()| of as usize;
        let stamp = (doc.buffer.revision(), address(Arc::as_ptr(&names.library).cast()), address(Arc::as_ptr(&names.free_members).cast()));
        if self.files.get(&doc.path).is_none_or(|looked| looked.stamp != stamp) {
            self.files.insert(doc.path.clone(), Looked { stamp, since: Instant::now(), looking: None, is_done: false });
        }
        let Some(looked) = self.files.get_mut(&doc.path).filter(|looked| !looked.is_done) else { return };
        let Some(looking) = &looked.looking else {
            let left = PAUSE.saturating_sub(looked.since.elapsed());
            if left > Duration::ZERO {
                ctx.request_repaint_after(left);
                return;
            }
            let (tx, rx) = channel();
            let (tree, text, path, ctx) = (tree.clone(), text.to_string(), doc.path.clone(), ctx.clone());
            std::thread::spawn(move || {
                let _ = tx.send(missing(&tree, &text, language, &path, &names));
                ctx.request_repaint();
            });
            looked.looking = Some(rx);
            return;
        };
        let found = match looking.try_recv() {
            Ok(found) => found,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Vec::new(),
        };
        (looked.looking, looked.is_done) = (None, true);
        if found.is_empty() {
            clear(doc);
        } else {
            doc.analyzer_diagnostics.insert(MARKS.to_string(), found);
        }
    }

    /// Takes the marks off `doc`, which a language server tells of now.
    pub(super) fn forget(&mut self, doc: &mut Document) {
        if !self.files.is_empty() {
            self.files.remove(&doc.path);
        }
        clear(doc);
    }
}

fn clear(doc: &mut Document) {
    doc.analyzer_diagnostics.remove(MARKS);
}

/// Marks what `doc`, on screen, uses without an import, unless a language server
/// tells. Nothing is opened for that: only an edit does.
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
    if doc.read_only || !known.type_library.is_complete() {
        return;
    }
    if let Some(project) = project {
        known.free_members.refresh(language, project, true);
    }
    let library = known.type_library.library().filter(|_| known.free_members.has_types_of(language));
    let names = library.map(|library| AllNames { library, free_members: known.free_members.found() });
    known.missing_imports.update(ctx, doc, parser.and_then(|parser| parser.tree()), text, names);
}

/// Keeps the marks of `doc` on their names through `edit`. One of a name that
/// was changed goes.
pub(super) fn move_marks(doc: &mut Document, edit: &InputEdit) {
    let Some(marks) = doc.analyzer_diagnostics.get_mut(MARKS) else { return };
    marks.retain(|mark| mark.range.end < edit.start_byte || mark.range.start >= edit.old_end_byte);
    for mark in marks.iter_mut().filter(|mark| mark.range.start >= edit.old_end_byte) {
        let moved = |byte: usize| byte - edit.old_end_byte + edit.new_end_byte;
        mark.range = moved(mark.range.start)..moved(mark.range.end);
    }
}

/// The marks of the file at `path`, whose text is `text`.
fn missing(tree: &Tree, text: &str, language: Language, path: &Path, names: &AllNames) -> Vec<Diagnostic> {
    let used = syntax::types_in_use(tree, text, language);
    let Some(mut site) = used.iter().find_map(|used| syntax::name_site(tree, text, language, used.range.start)) else { return Vec::new() };
    // A function of the name may be what is meant.
    site.types_only = false;
    let AllNames { library, free_members } = names;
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
