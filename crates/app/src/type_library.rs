//! The library types of the open project (`fg_extension::TypeLibrary`), which
//! dot-completion lists the members of when no language server does. Opened on
//! a thread at the first edit of a file: the language's own types take
//! milliseconds, those of the project's dependencies as long as the build tool
//! takes to name them, so they come second.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::SystemTime;

use fg_core::{BuildToolHandle, ExtensionHandle, Language};
use fg_extension::{LanguageId, Registry, TypeLibrary};

/// What `TypeLibraryState` needs from the registry, taken by `observe`.
struct Sources {
    extensions: Vec<ExtensionHandle>,
    build_tool: Option<BuildToolHandle>,
    /// The languages with library types.
    languages: Vec<LanguageId>,
    /// The files that say which libraries the project has.
    files: Vec<PathBuf>,
    /// The names of those that count in any folder.
    names: Vec<String>,
}

/// What the thread has to say.
pub enum Opened {
    Library(Arc<dyn TypeLibrary>),
    /// Whether the last one has all of the project's dependencies.
    HasAll(bool),
    Problem(String),
}

/// When each of `Sources::files` was last changed.
type Stamp = Vec<Option<SystemTime>>;

pub struct TypeLibraryState {
    /// Whether to open libraries at all. Not in tests: what they would find is
    /// this machine's.
    is_enabled: bool,
    /// Whether the build tool is kept from running (`project_trust`), and
    /// whether it was wanted.
    is_held_back: bool,
    was_held_back: bool,
    root: Option<PathBuf>,
    sources: Option<Sources>,
    library: Option<Arc<dyn TypeLibrary>>,
    has_all: bool,
    loading: Option<Receiver<Opened>>,
    /// Why the project's libraries are missing, until it was told.
    problem: Option<String>,
    /// The files as they were when a library was last asked for.
    own_types: Option<Stamp>,
    /// The same, for one with the dependencies.
    dependencies: Option<Stamp>,
}

impl Default for TypeLibraryState {
    fn default() -> Self {
        Self {
            is_enabled: !cfg!(test),
            is_held_back: false,
            was_held_back: false,
            root: None,
            sources: None,
            library: None,
            has_all: false,
            loading: None,
            problem: None,
            own_types: None,
            dependencies: None,
        }
    }
}

impl TypeLibraryState {
    /// Told of the open project, once a frame. Another one than before takes
    /// the library with it.
    pub fn observe(&mut self, languages: &Registry, project_root: Option<&Path>) {
        if self.root.as_deref() == project_root {
            return;
        }
        *self = Self {
            is_enabled: self.is_enabled,
            is_held_back: self.is_held_back,
            root: project_root.map(Path::to_path_buf),
            sources: project_root.map(|root| {
                let files = [fg_extension::PROJECT_CONFIG_FILE].into_iter().chain(languages.build_tool_marker_files());
                let files = files.chain(languages.type_library_files().iter().map(String::as_str));
                let ids = languages.languages().map(|registered| registered.language.id.clone());
                let with_types = ids.filter(|id| languages.has_type_library(id));
                Sources {
                    extensions: languages.handles(),
                    build_tool: languages.detect_build_tool(root),
                    languages: with_types.collect(),
                    files: files.map(|file| root.join(file)).collect(),
                    names: languages.type_library_files().to_vec(),
                }
            }),
            ..Self::default()
        };
    }

    /// Told of files that changed on disk.
    pub fn files_changed<'a>(&mut self, mut paths: impl Iterator<Item = &'a PathBuf>) {
        let Some(sources) = &self.sources else { return };
        if paths.any(|path| sources.names.iter().any(|name| path.file_name().is_some_and(|file| file == name.as_str()))) {
            (self.own_types, self.dependencies) = (None, None);
        }
    }

    /// The library as far as it is known.
    pub fn library(&self) -> Option<Arc<dyn TypeLibrary>> {
        self.library.clone()
    }

    /// Whether that is all of it, the project's dependencies included.
    pub fn is_complete(&self) -> bool {
        self.library.is_some() && self.dependencies.is_some() && !self.loading()
    }

    /// Whether it is the language's own types alone, as before the first edit, or in
    /// a project that is not trusted.
    pub fn has_own_types_only(&self) -> bool {
        self.library.is_some() && self.dependencies.is_none() && !self.loading()
    }

    /// Whether a type that it does not have is in no library of the project. Not
    /// where the build tool could not name them all, or there is none.
    pub fn has_all_libraries(&self) -> bool {
        self.is_complete() && self.has_all
    }

    /// Whether it is being opened.
    pub fn loading(&self) -> bool {
        self.loading.is_some()
    }

    /// Opens the library if it was not yet, for a file in `language` just edited.
    /// `with_dependencies` when no language server will tell of them: asking
    /// the build tool is too much for nothing.
    pub fn ensure_opened(&mut self, language: Language, with_dependencies: bool) {
        self.poll();
        self.was_held_back |= with_dependencies && self.is_held_back && self.has_types_of(language);
        let with_dependencies = with_dependencies && !self.is_held_back;
        if !self.has_types_of(language) {
            return;
        }
        if self.own_types.is_none() || (with_dependencies && self.dependencies.is_none()) {
            self.open(with_dependencies);
        }
    }

    /// `ensure_opened`, and again if the project's libraries may have changed
    /// since. Reads the time of a few files.
    pub fn refresh(&mut self, language: Language, with_dependencies: bool) {
        self.ensure_opened(language, with_dependencies);
        let with_dependencies = with_dependencies && !self.is_held_back;
        let opened = if with_dependencies { &self.dependencies } else { &self.own_types };
        if opened.is_some() && *opened != self.stamp() {
            self.open(with_dependencies);
        }
    }

    pub fn has_types_of(&self, language: Language) -> bool {
        self.sources.as_ref().is_some_and(|sources| sources.languages.iter().any(|id| id == language.id()))
    }

    /// Keeps the build tool from running, or no longer. Says whether it was
    /// wanted meanwhile.
    pub fn hold_back(&mut self, is_held_back: bool) -> bool {
        self.is_held_back = is_held_back;
        self.was_held_back &= is_held_back;
        self.was_held_back
    }

    /// Why the project's libraries are missing, once.
    pub fn take_problem(&mut self) -> Option<String> {
        self.problem.take()
    }

    fn stamp(&self) -> Option<Stamp> {
        let changed = |file: &PathBuf| std::fs::metadata(file).and_then(|metadata| metadata.modified()).ok();
        self.sources.as_ref().map(|sources| sources.files.iter().map(changed).collect())
    }

    fn open(&mut self, with_dependencies: bool) {
        let (Some(root), Some(sources)) = (self.root.clone(), self.sources.as_ref()) else { return };
        if !self.is_enabled || self.loading.is_some() {
            return;
        }
        let extensions = sources.extensions.clone();
        let build_tool = sources.build_tool.clone().filter(|_| with_dependencies);
        let is_first = self.library.is_none();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let open = |classpath: &[PathBuf]| extensions.iter().find_map(|extension| extension.type_library(&root, classpath));
            // Until a changed build file resolves, the last answer is better.
            if (is_first || build_tool.is_none())
                && let Some(library) = open(&[])
            {
                let _ = tx.send(Opened::Library(library));
            }
            let classpath = build_tool.map(|tool| tool.analysis_classpath(&root)).unwrap_or_default();
            if !classpath.entries.is_empty()
                && let Some(library) = open(&classpath.entries)
            {
                let _ = tx.send(Opened::Library(library));
            }
            // None at all may be that nothing could tell.
            let _ = tx.send(Opened::HasAll(classpath.problem.is_none() && !classpath.entries.is_empty()));
            if let Some(problem) = classpath.problem {
                let _ = tx.send(Opened::Problem(problem));
            }
        });
        self.loading = Some(rx);
        self.own_types = self.stamp();
        if with_dependencies {
            self.dependencies = self.stamp();
        }
    }

    /// Takes in what the thread has opened so far.
    pub fn poll(&mut self) {
        while let Some(rx) = &self.loading {
            match rx.try_recv() {
                Ok(Opened::Library(library)) => self.library = Some(library),
                Ok(Opened::HasAll(has_all)) => self.has_all = has_all,
                Ok(Opened::Problem(problem)) => self.problem = Some(problem),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => self.loading = None,
            }
        }
    }

    /// As if `library` had been opened, and nothing else to open.
    #[cfg(test)]
    pub fn set_library(&mut self, library: Arc<dyn TypeLibrary>) {
        self.library = Some(library);
        self.dependencies = self.stamp().or_else(|| Some(Vec::new()));
    }

    /// As if only the language's own types had been opened, which `library` has.
    #[cfg(test)]
    pub fn set_own_types(&mut self, library: Arc<dyn TypeLibrary>) {
        self.library = Some(library);
        self.own_types = self.stamp().or_else(|| Some(Vec::new()));
    }

    /// As if a thread were opening it, which hands over what is sent there.
    #[cfg(test)]
    pub fn set_loading(&mut self) -> std::sync::mpsc::Sender<Opened> {
        let (tx, rx) = channel();
        self.loading = Some(rx);
        tx
    }
}

#[cfg(test)]
#[path = "type_library_test.rs"]
mod type_library_test;
