//! What a debug adapter is told about the files it does not read itself
//! (`DebugAdapterContribution::also_debugs`: Kotlin's, for java-debug). It gets
//! a file it can read to set the breakpoints of one in
//! (`Extension::debug_stand_in`), and a folder with every name it may look for
//! such a file by, so that it can say which one the program paused in. Both are
//! translated here, and nothing else in the app knows of them.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use fg_core::Language;

struct Source {
    language: Language,
    /// What the adapter calls it.
    stand_in: PathBuf,
    lines: usize,
}

/// Those of one debug session, in a folder that goes with it.
#[derive(Default)]
pub struct StandIns {
    folder: Option<PathBuf>,
    /// The folders in it that are like source folders: files of several modules
    /// may have the same name.
    roots: Vec<PathBuf>,
    sources: HashMap<PathBuf, Source>,
    /// The file each path under `roots` is for.
    real: HashMap<PathBuf, PathBuf>,
    /// The files with each name that the adapter may look for: more than one where
    /// several modules have it.
    by_name: HashMap<PathBuf, Vec<PathBuf>>,
    /// The file with each class, by its name alone; `None` when several have it.
    by_class: HashMap<String, Option<PathBuf>>,
}

/// Where a frame is, as far as it is in one of the files.
#[derive(Debug, PartialEq, Eq)]
pub struct Found {
    pub path: PathBuf,
    pub language: Language,
    /// The line is not one of the file's: it is that of a library's function
    /// whose code the compiler put there.
    pub is_inlined: bool,
}

impl StandIns {
    /// Those of `files`, which are all read: not for the UI thread.
    pub fn of(files: Vec<(PathBuf, Language)>) -> io::Result<Self> {
        let mut found = Self::default();
        if files.is_empty() {
            return Ok(found);
        }
        let folder = new_folder()?;
        found.folder = Some(folder.clone());
        let mut read = Vec::new();
        for (path, language) in files {
            let Ok(source) = std::fs::read_to_string(&path) else { continue };
            let names = syntax::debug_source_names(&path, &source, language);
            read.push((path, language, source, names));
        }
        let mut called: HashMap<String, Vec<PathBuf>> = HashMap::new();
        for (path, _, _, names) in &read {
            called.entry(names.first().cloned().unwrap_or_default()).or_default().push(path.clone());
        }
        for (path, language, source, names) in read {
            let is_copy = names.first().is_some_and(|name| {
                path.ends_with(name) && called[name].iter().any(|other| is_the_source_of(other, &path))
            });
            if is_copy {
                continue;
            }
            for (index, name) in names.iter().enumerate() {
                let stand_in = found.add_name(&folder, name, &path)?;
                if index == 0 {
                    let source = Source { language, stand_in, lines: source.lines().count() };
                    found.sources.insert(path.clone(), source);
                } else if let Some(class) = name.rsplit('/').next().filter(|class| !class.contains('$')) {
                    let known = found.by_class.entry(class.to_string());
                    known.and_modify(|file| *file = file.take().filter(|file| *file == path)).or_insert(Some(path.clone()));
                }
            }
        }
        Ok(found)
    }

    /// Makes an empty file called `name` for the one at `path`, in the first
    /// root that has none.
    fn add_name(&mut self, folder: &Path, name: &str, path: &Path) -> io::Result<PathBuf> {
        for index in 0.. {
            if index == self.roots.len() {
                self.roots.push(folder.join(index.to_string()));
            }
            let stand_in = self.roots[index].join(name);
            match self.real.entry(stand_in.clone()) {
                Entry::Occupied(taken) if taken.get() == path => return Ok(stand_in),
                Entry::Occupied(_) => {}
                Entry::Vacant(free) => {
                    std::fs::create_dir_all(stand_in.parent().unwrap_or(folder))?;
                    std::fs::write(&stand_in, "")?;
                    free.insert(path.to_path_buf());
                    self.by_name.entry(PathBuf::from(name)).or_default().push(path.to_path_buf());
                    return Ok(stand_in);
                }
            }
        }
        unreachable!("there is always another root")
    }

    /// The folders the adapter is to look for sources in.
    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    /// What the adapter is to be told of instead of `path`, to set breakpoints
    /// in: `path` itself when it is not one of the files.
    pub fn to_send(&self, path: &Path) -> PathBuf {
        let Some(source) = self.sources.get(path) else { return path.to_path_buf() };
        let text = std::fs::read_to_string(path).ok();
        let text = text.and_then(|text| syntax::debug_stand_in(path, &text, source.language));
        if let Err(error) = std::fs::write(&source.stand_in, text.unwrap_or_default()) {
            eprintln!("no breakpoints in {}: {error}", path.display());
        }
        source.stand_in.clone()
    }

    /// The file that a frame called `name` (`Shop.total(int)`) is in, at the
    /// 0-indexed `line` of what the adapter says is `path`. Without a `path`, as
    /// for a function in a function, its class tells, if no other file has one
    /// of that name.
    pub fn find(&self, name: &str, path: Option<&Path>, line: usize) -> Option<Found> {
        let path = match path {
            Some(path) if self.sources.contains_key(path) => path,
            Some(path) => self.real.get(path).map(PathBuf::as_path).or_else(|| self.copied_from(path))?,
            None => {
                let (class, _) = name.split('(').next()?.rsplit_once('.')?;
                self.by_class.get(class.split_once('$')?.0)?.as_deref()?
            }
        };
        let source = self.sources.get(path)?;
        Some(Found { path: path.to_path_buf(), language: source.language, is_inlined: line >= source.lines })
    }

    /// The file that `path` is a copy of. An adapter may come upon one before our
    /// own files: jdt.ls copies what it does not compile to its output folder, and
    /// the history has folders called like the files.
    fn copied_from(&self, path: &Path) -> Option<&Path> {
        let parts: Vec<_> = path.components().collect();
        let files = (1..parts.len()).find_map(|from| self.by_name.get(&parts[from..].iter().collect::<PathBuf>()))?;
        let in_common = |file: &&PathBuf| {
            let same = |(one, other): &(_, _)| one == other;
            let from_the_start = file.components().zip(path.components()).take_while(same).count();
            from_the_start + file.components().rev().zip(path.components().rev()).take_while(same).count()
        };
        files.iter().filter(|file| file.extension() == path.extension()).max_by_key(in_common).map(PathBuf::as_path)
    }
}

impl StandIns {
    /// Removes the folder without making the caller wait: a large project's takes
    /// longer than a frame.
    pub fn remove_in_background(self) {
        if self.folder.is_some() {
            std::thread::spawn(move || drop(self));
        }
    }
}

impl Drop for StandIns {
    fn drop(&mut self) {
        if let Some(folder) = &self.folder {
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}

/// Whether `other`, a file of the same name, is in a source folder (`src/main/kotlin`)
/// and `path` is not, as what jdt.ls copies to `bin` is. The folders both are in
/// tell nothing: the project itself may be in one called `kotlin`.
fn is_the_source_of(other: &Path, path: &Path) -> bool {
    let shared = other.components().zip(path.components()).take_while(|(one, other)| one == other).count();
    let in_source_folder = |file: &Path| {
        file.components().skip(shared).any(|part| part.as_os_str().to_str().is_some_and(syntax::is_source_root_dir))
    };
    in_source_folder(other) && !in_source_folder(path)
}

/// A folder of this user's alone that did not exist.
fn new_folder() -> io::Result<PathBuf> {
    static MADE: AtomicUsize = AtomicUsize::new(0);
    // The adapter answers with the path it is given, links and all.
    let temp = fg_extension::real_path(&std::env::temp_dir())?;
    let nanos = std::time::UNIX_EPOCH.elapsed().map_or(0, |since| since.as_nanos());
    let number = MADE.fetch_add(1, Ordering::Relaxed);
    let folder = temp.join(format!("foxgarden-debug-{}-{nanos}-{number}", std::process::id()));
    create_private(&folder)?;
    Ok(folder)
}

#[cfg(unix)]
fn create_private(folder: &std::path::Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().mode(0o700).create(folder)
}

/// A user's temporary folder on Windows is theirs alone already.
#[cfg(not(unix))]
fn create_private(folder: &std::path::Path) -> io::Result<()> {
    std::fs::create_dir(folder)
}

#[cfg(test)]
#[path = "debug_stand_ins_test.rs"]
mod debug_stand_ins_test;
