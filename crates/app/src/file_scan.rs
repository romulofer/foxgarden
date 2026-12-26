//! Reads something out of every file of a project that has it, on as many
//! threads as there are cores, and keeps it for the next time: a file is parsed
//! again only once it changed on disk.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use fg_core::{FileKind, FileNode, Language};
use fg_extension::Registry;
use syntax::{IncrementalParser, Tree};

/// What was read out of each file, as of its last change.
pub type ScanCache<T> = HashMap<PathBuf, (SystemTime, T)>;

/// The files of the tree under `root` in a language that `is_wanted`.
pub fn files_in(root: &FileNode, languages: &Registry, is_wanted: impl Fn(&str) -> bool) -> Vec<(PathBuf, Language)> {
    let mut files = Vec::new();
    let mut left = vec![root];
    while let Some(node) = left.pop() {
        match node.kind {
            FileKind::Dir => left.extend(node.children.iter().rev()),
            FileKind::File => {
                let registered = languages.language_for_path(&node.path).filter(|language| is_wanted(language.static_id));
                files.extend(registered.map(|language| (node.path.clone(), Language::new(language.static_id))));
            }
        }
    }
    files
}

/// What `read` finds in each of `files`, in their order. The text in `unsaved`
/// goes before that on disk. One that cannot be read is left out, and `cache`
/// forgets those that are no longer among them.
pub fn scan<T: Clone + Send>(
    files: &[(PathBuf, Language)],
    unsaved: &HashMap<PathBuf, String>,
    cache: &mut ScanCache<T>,
    read: impl Fn(&Path, &Tree, &str, Language) -> T + Sync,
) -> Vec<(PathBuf, T)> {
    let mut found: Vec<Option<T>> = Vec::with_capacity(files.len());
    let mut changed_at: Vec<Option<SystemTime>> = Vec::with_capacity(files.len());
    for (path, _) in files {
        let modified = std::fs::metadata(path).ok().and_then(|metadata| metadata.modified().ok());
        let known = cache.get(path).filter(|(at, _)| modified == Some(*at) && !unsaved.contains_key(path));
        found.push(known.map(|(_, known)| known.clone()));
        changed_at.push(modified);
    }
    let missing: Vec<usize> = (0..files.len()).filter(|index| found[*index].is_none()).collect();
    let read_one = |index: usize| {
        let (path, language) = &files[index];
        let source = unsaved.get(path).cloned().or_else(|| std::fs::read_to_string(path).ok())?;
        let mut parser = IncrementalParser::new(*language)?;
        let tree = parser.parse(&source);
        Some(read(path, tree, &source, *language))
    };
    // A thread costs more than the one file most scans after the first read.
    let workers = if missing.len() < 2 { 1 } else { std::thread::available_parallelism().map_or(1, usize::from) };
    let chunk = missing.len().div_ceil(workers).max(1);
    let scanned: Vec<(usize, Option<T>)> = if workers == 1 {
        missing.iter().map(|index| (*index, read_one(*index))).collect()
    } else {
        std::thread::scope(|scope| {
            let read_one = &read_one;
            let read_all = |chunk: &'_ [usize]| {
                let chunk = chunk.to_vec();
                scope.spawn(move || chunk.into_iter().map(|index| (index, read_one(index))).collect::<Vec<_>>())
            };
            let threads: Vec<_> = missing.chunks(chunk).map(read_all).collect();
            threads.into_iter().flat_map(|thread| thread.join().unwrap_or_default()).collect()
        })
    };
    for (index, one) in scanned {
        let path = &files[index].0;
        if let (Some(one), Some(at), false) = (&one, changed_at[index], unsaved.contains_key(path)) {
            cache.insert(path.clone(), (at, one.clone()));
        }
        found[index] = one;
    }
    let listed: HashSet<&PathBuf> = files.iter().map(|(path, _)| path).collect();
    cache.retain(|path, _| listed.contains(path));
    files.iter().zip(found).filter_map(|((path, _), one)| Some((path.clone(), one?))).collect()
}
