//! The functions, properties and types the files of the open project declare
//! outside of any type (`syntax::FreeMember`): dot-completion lists the first two
//! with the values of the type they extend, word completion offers those that
//! extend none (`name_completion`). Nothing but reading the files tells where they are,
//! so that is done on a thread at the first edit, and again, for the files that
//! changed, at the first edit after one did. A tab with edits that are not saved
//! counts as it is there.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::SystemTime;

use fg_core::{Document, FileKind, FileNode, Language, Project};
use ropey::Rope;
use syntax::{FreeMember, IncrementalParser, MemberKind, Visibility};

/// What tells a changed file from the one read: its time and size, or only the
/// revision of the buffer it was read from.
type Stamp = (Option<SystemTime>, u64);

/// One file that was read, be it without any.
#[derive(Debug, Clone)]
struct ReadFile {
    path: PathBuf,
    stamp: Stamp,
    /// What the outermost of its types are declared in.
    package: String,
    /// Functions and properties.
    members: Arc<Vec<FreeMember>>,
    types: Arc<Vec<FreeMember>>,
    /// The methods called on one of the types.
    statics: Option<Arc<Vec<FreeMember>>>,
}

/// The buffer of a tab that differs from its file.
#[derive(Debug, Clone)]
struct Unsaved {
    path: PathBuf,
    revision: u64,
    text: Rope,
}

/// Those of a project, as its files were when they were last read.
#[derive(Debug, Default)]
pub struct FreeMembers {
    files: HashMap<&'static str, Vec<ReadFile>>,
    /// The other tabs than the edited one that have edits.
    unsaved: Vec<Unsaved>,
}

impl FreeMembers {
    /// The functions and properties declared in the files in `language`, each
    /// with its file.
    pub fn of(&self, language: Language) -> impl Iterator<Item = (&Path, &FreeMember)> {
        let files = self.files.get(language.id()).into_iter().flatten();
        files.flat_map(|file| file.members.iter().map(|member| (file.path.as_path(), member)))
    }

    /// The types declared in the files in `language`, each with its file.
    pub fn types_of(&self, language: Language) -> impl Iterator<Item = (&Path, &FreeMember)> {
        let files = self.files.get(language.id()).into_iter().flatten();
        files.flat_map(|file| file.types.iter().map(|type_| (file.path.as_path(), type_)))
    }

    /// The methods called on a type that a file in `reader`, one of `package`,
    /// may use, each with the file that declares it.
    pub fn statics_seen_from(&self, reader: Language, package: &str) -> impl Iterator<Item = (&Path, &FreeMember)> {
        let languages = std::iter::once(reader).chain(syntax::languages_read_by(reader));
        let files = languages.flat_map(|language| self.files.get(language.id()).into_iter().flatten());
        let seen = move |file: &ReadFile, free: &FreeMember| free.visibility == Visibility::Everywhere || file.package == package;
        files.flat_map(move |file| file.statics.iter().flat_map(|statics| statics.iter()).filter(move |free| seen(file, free)).map(|free| (file.path.as_path(), free)))
    }

    /// The types that a file in `reader` may use, each with the file that
    /// declares it and that one's language.
    pub fn types_seen_from(&self, reader: Language) -> impl Iterator<Item = (&Path, Language, &FreeMember)> {
        let languages = std::iter::once(reader).chain(syntax::languages_read_by(reader));
        let types = languages.flat_map(|language| self.types_of(language).map(move |(path, free)| (path, language, free)));
        types.filter(move |(_, language, free)| *language != reader || free.visibility != Visibility::OtherLanguages)
    }

    /// Those called `name`.
    pub fn types_named(&self, reader: Language, name: &str) -> impl Iterator<Item = (&Path, Language, &FreeMember)> {
        self.types_seen_from(reader).filter(move |(.., free)| free.member.name == name)
    }

    /// The text of the file at `path`: that of its tab, else the one on disk.
    pub fn text_of(&self, path: &Path) -> Option<String> {
        let unsaved = self.unsaved.iter().find(|tab| tab.path == path);
        unsaved.map(|tab| tab.text.to_string()).or_else(|| std::fs::read_to_string(path).ok())
    }

    #[cfg(test)]
    pub fn paths(&self, language: Language) -> impl Iterator<Item = &Path> {
        self.files.get(language.id()).into_iter().flatten().map(|file| file.path.as_path())
    }

    /// Reads the files of `project` in `language` and those it reads, at once.
    #[cfg(test)]
    pub fn of_project(language: Language, project: &Project) -> Self {
        let languages = std::iter::once(language).chain(syntax::languages_read_by(language));
        let read = |language: Language| (language.id(), read_files(language, source_files(language, project), &Self::default()));
        Self { files: languages.map(read).collect(), unsaved: Vec::new() }
    }
}

type ReadLanguages = Vec<(Language, Vec<ReadFile>)>;

#[derive(Default)]
pub struct FreeMembersState {
    root: Option<PathBuf>,
    found: Arc<FreeMembers>,
    /// The languages whose files have not changed since they were read.
    read: HashSet<Language>,
    reading: Option<Receiver<ReadLanguages>>,
    /// The revision of each tab but the edited one.
    tabs: Vec<u64>,
}

impl FreeMembersState {
    /// Told of the open project, once a frame.
    pub fn observe(&mut self, project_root: Option<&Path>) {
        if self.root.as_deref() != project_root {
            *self = Self { root: project_root.map(Path::to_path_buf), ..Self::default() };
        }
    }

    /// Told of the open `tabs` and which of them is edited, once a frame.
    pub fn observe_tabs(&mut self, tabs: &[Document], edited: Option<usize>) {
        let others = || tabs.iter().enumerate().filter(|(at, _)| Some(*at) != edited).map(|(_, doc)| doc);
        if others().map(|doc| doc.buffer.revision()).eq(self.tabs.iter().copied()) {
            return;
        }
        self.tabs = others().map(|doc| doc.buffer.revision()).collect();
        let unsaved: Vec<Unsaved> = others()
            .filter(|doc| doc.is_dirty())
            .map(|doc| Unsaved { path: doc.path.clone(), revision: doc.buffer.revision(), text: doc.buffer.rope().clone() })
            .collect();
        let known = &self.found.unsaved;
        let is_in = |tab: &Unsaved, tabs: &[Unsaved]| tabs.iter().any(|other| other.revision == tab.revision);
        let changed = unsaved.iter().filter(|tab| !is_in(tab, known)).chain(known.iter().filter(|tab| !is_in(tab, &unsaved)));
        let changed: Vec<PathBuf> = changed.map(|tab| tab.path.clone()).collect();
        if !changed.is_empty() {
            self.files_changed(changed.iter());
            self.found = Arc::new(FreeMembers { files: self.found.files.clone(), unsaved });
        }
    }

    /// Told of files that changed on disk.
    pub fn files_changed<'a>(&mut self, paths: impl Iterator<Item = &'a PathBuf>) {
        if self.read.is_empty() {
            return;
        }
        for path in paths {
            self.read.retain(|language| !is_source_file(path, &syntax::source_file_extensions(*language)));
        }
    }

    /// Told that files were added to the project or taken from it.
    pub fn tree_changed(&mut self) {
        self.read.clear();
    }

    pub fn found(&self) -> Arc<FreeMembers> {
        self.found.clone()
    }

    /// Whether files are being read.
    pub fn reading(&self) -> bool {
        self.reading.is_some()
    }

    /// Whether `found` has the types of `language` and of those it reads as they
    /// are now.
    pub fn has_types_of(&self, language: Language) -> bool {
        let mut languages = std::iter::once(language).chain(syntax::languages_read_by(language));
        self.reading.is_none() && languages.all(|language| self.read.contains(&language) && self.found.files.contains_key(language.id()))
    }

    /// Reads the files of `project` in `language`, one of which was just edited,
    /// unless none changed since they were last read. `with_types` when no
    /// language server tells of the project's types yet: then those in the
    /// languages it reads too.
    pub fn refresh(&mut self, language: Language, project: &Project, with_types: bool) {
        self.read(language, project, with_types, false, |language| {
            syntax::has_free_members(language) || (with_types && syntax::has_declared_types(language))
        });
    }

    /// The same for the types of a language whose files are not read for them
    /// at an edit, as nothing completes them there. With them those of its
    /// libraries, where they are sources (`syntax::library_folders`).
    pub fn refresh_types(&mut self, language: Language, project: &Project) {
        self.read(language, project, true, true, |_| true);
    }

    fn read(&mut self, language: Language, project: &Project, with_types: bool, with_libraries: bool, is_wanted: impl Fn(Language) -> bool) {
        self.poll();
        if self.reading.is_some() {
            return;
        }
        let mut languages = vec![language];
        if with_types {
            languages.extend(syntax::languages_read_by(language));
        }
        languages.retain(|language| is_wanted(*language) && self.read.insert(*language));
        if languages.is_empty() {
            return;
        }
        let paths: Vec<_> = languages.into_iter().map(|language| (language, source_files(language, project))).collect();
        let found = self.found.clone();
        let (tx, rx) = channel();
        let root = project.root.clone();
        std::thread::spawn(move || {
            let read = paths.into_iter().map(|(language, mut paths)| {
                if with_libraries {
                    paths.extend(library_files(language, &root));
                }
                (language, read_files(language, paths, &found))
            });
            let _ = tx.send(read.collect());
        });
        self.reading = Some(rx);
    }

    /// `refresh`, waiting for the thread.
    #[cfg(test)]
    pub fn read_now(&mut self, language: Language, project: &Project) {
        self.refresh(language, project, true);
        while self.reading.is_some() {
            std::thread::sleep(std::time::Duration::from_millis(1));
            self.poll();
        }
    }

    /// Takes in what the thread has read.
    pub fn poll(&mut self) {
        let Some(rx) = &self.reading else { return };
        match rx.try_recv() {
            Ok(read) => {
                let mut files = self.found.files.clone();
                files.extend(read.into_iter().map(|(language, read)| (language.id(), read)));
                self.found = Arc::new(FreeMembers { files, unsaved: self.found.unsaved.clone() });
            }
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {}
        }
        self.reading = None;
    }
}

fn is_source_file(path: &Path, extensions: &[String]) -> bool {
    path.extension().is_some_and(|extension| extensions.iter().any(|known| extension == known.as_str()))
}

pub fn source_files(language: Language, project: &Project) -> Vec<PathBuf> {
    fn visit(node: &FileNode, extensions: &[String], files: &mut Vec<PathBuf>) {
        if node.kind == FileKind::Dir {
            node.children.iter().for_each(|child| visit(child, extensions, files));
        } else if is_source_file(&node.path, extensions) {
            files.push(node.path.clone());
        }
    }
    let mut files = Vec::new();
    visit(&project.tree, &syntax::source_file_extensions(language), &mut files);
    files
}

/// The source files in the folders of the project's libraries, but for their
/// tests: nobody's program meets the classes of those.
fn library_files(language: Language, project_root: &Path) -> Vec<PathBuf> {
    let extensions = syntax::source_file_extensions(language);
    let mut folders = syntax::library_folders(language, project_root);
    let mut seen: HashSet<PathBuf> = folders.iter().cloned().collect();
    let mut files = Vec::new();
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            // A link is not followed: it may lead back up.
            let Ok(kind) = entry.file_type() else { continue };
            let path = entry.path();
            if kind.is_dir() {
                let is_wanted = !matches!(entry.file_name().to_str(), Some("test" | "tests") | None);
                if is_wanted && seen.insert(path.clone()) {
                    folders.push(path);
                }
            } else if is_source_file(&path, &extensions) {
                files.push(path);
            }
        }
    }
    files
}

/// The files at `paths`, those that `found` has as they are not read again.
fn read_files(language: Language, paths: Vec<PathBuf>, found: &FreeMembers) -> Vec<ReadFile> {
    let known: HashMap<&Path, &ReadFile> = found.files.get(language.id()).into_iter().flatten().map(|file| (file.path.as_path(), file)).collect();
    let Some(mut parser) = IncrementalParser::new(language) else { return Vec::new() };
    let read = |path: PathBuf| {
        let stamp = match found.unsaved.iter().find(|tab| tab.path == path) {
            Some(tab) => (None, tab.revision),
            None => {
                let metadata = std::fs::metadata(&path).ok()?;
                (metadata.modified().ok(), metadata.len())
            }
        };
        if let Some(file) = known.get(path.as_path()).filter(|file| file.stamp == stamp) {
            return Some((*file).clone());
        }
        let source = found.text_of(&path)?;
        let members = if syntax::may_have_free_members(&source, language) {
            syntax::free_members(&path, parser.parse(&source), &source, language)
        } else {
            Vec::new()
        };
        let declared = syntax::declared_types(&path, &source, language).into_iter();
        let (types, statics): (Vec<_>, Vec<_>) = declared.partition(|free| free.member.kind == MemberKind::Type);
        let package = types.first().map(|free| syntax::split_name(&free.qualified_name).0.to_string()).unwrap_or_default();
        Some(ReadFile { path, stamp, package, members: Arc::new(members), types: Arc::new(types), statics: (!statics.is_empty()).then(|| Arc::new(statics)) })
    };
    paths.into_iter().filter_map(read).collect()
}

#[cfg(test)]
#[path = "free_members_test.rs"]
mod free_members_test;
