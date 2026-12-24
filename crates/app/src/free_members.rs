//! The functions, properties and types the files of the open project declare
//! outside of any type (`syntax::FreeMember`): dot-completion lists the first two
//! with the values of the type they extend, word completion offers those that
//! extend none (`name_completion`). Nothing but reading the files tells where they are,
//! so that is done on a thread at the first edit, and again, for the files that
//! changed, at the first edit after one did.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::SystemTime;

use fg_core::{FileKind, FileNode, Language, Project};
use syntax::{FreeMember, IncrementalParser};

/// What tells a changed file from the one read: its time and size.
type Stamp = (Option<SystemTime>, u64);

/// One file that was read, be it without any.
#[derive(Debug, Clone)]
struct ReadFile {
    path: PathBuf,
    stamp: Stamp,
    /// Functions and properties.
    members: Arc<Vec<FreeMember>>,
    types: Arc<Vec<FreeMember>>,
}

/// Those of a project, as its files were on disk when they were last read.
#[derive(Debug, Default)]
pub struct FreeMembers {
    files: HashMap<&'static str, Vec<ReadFile>>,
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

    /// The types `name` that a file in `language` may use, each with the file
    /// that declares it and that one's language.
    pub fn types_named(&self, language: Language, name: &str) -> impl Iterator<Item = (&Path, Language, &FreeMember)> {
        let languages = std::iter::once(language).chain(syntax::languages_read_by(language));
        let types = languages.flat_map(|language| self.types_of(language).map(move |(path, free)| (path, language, free)));
        types.filter(move |(.., free)| free.member.name == name)
    }

    /// Reads the files of `project` in `language` and those it reads, at once.
    #[cfg(test)]
    pub fn of_project(language: Language, project: &Project) -> Self {
        let languages = std::iter::once(language).chain(syntax::languages_read_by(language));
        let read = |language: Language| (language.id(), read_files(language, source_files(language, project), &[]));
        Self { files: languages.map(read).collect() }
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
}

impl FreeMembersState {
    /// Told of the open project, once a frame.
    pub fn observe(&mut self, project_root: Option<&Path>) {
        if self.root.as_deref() != project_root {
            *self = Self { root: project_root.map(Path::to_path_buf), ..Self::default() };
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

    /// Reads the files of `project` in `language`, one of which was just edited,
    /// unless none changed since they were last read. `with_types` when no
    /// language server tells of the project's types yet: then those in the
    /// languages it reads too.
    pub fn refresh(&mut self, language: Language, project: &Project, with_types: bool) {
        self.poll();
        if self.reading.is_some() {
            return;
        }
        let mut languages = vec![language];
        if with_types {
            languages.extend(syntax::languages_read_by(language));
        }
        languages.retain(|language| {
            let is_wanted = syntax::has_free_members(*language) || (with_types && syntax::has_declared_types(*language));
            is_wanted && self.read.insert(*language)
        });
        if languages.is_empty() {
            return;
        }
        let paths: Vec<_> = languages.into_iter().map(|language| (language, source_files(language, project))).collect();
        let found = self.found.clone();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let read = paths.into_iter().map(|(language, paths)| {
                let known = found.files.get(language.id()).map_or(&[][..], Vec::as_slice);
                (language, read_files(language, paths, known))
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
                self.found = Arc::new(FreeMembers { files });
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

fn source_files(language: Language, project: &Project) -> Vec<PathBuf> {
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

/// The files at `paths`, those that are in `known` as they were not read again.
fn read_files(language: Language, paths: Vec<PathBuf>, known: &[ReadFile]) -> Vec<ReadFile> {
    let known: HashMap<&Path, &ReadFile> = known.iter().map(|file| (file.path.as_path(), file)).collect();
    let Some(mut parser) = IncrementalParser::new(language) else { return Vec::new() };
    let read = |path: PathBuf| {
        let metadata = std::fs::metadata(&path).ok()?;
        let stamp = (metadata.modified().ok(), metadata.len());
        if let Some(file) = known.get(path.as_path()).filter(|file| file.stamp == stamp) {
            return Some((*file).clone());
        }
        let source = std::fs::read_to_string(&path).ok()?;
        let members = if syntax::may_have_free_members(&source, language) {
            syntax::free_members(&path, parser.parse(&source), &source, language)
        } else {
            Vec::new()
        };
        let types = syntax::declared_types(&path, &source, language);
        Some(ReadFile { path, stamp, members: Arc::new(members), types: Arc::new(types) })
    };
    paths.into_iter().filter_map(read).collect()
}

#[cfg(test)]
#[path = "free_members_test.rs"]
mod free_members_test;
