//! Renaming a type in the whole project, with what is named after it
//! (`Extension::rename_type`): reading the files and asking the extensions, on a
//! thread, and what comes of each file. `panels::type_rename` asks the user which
//! variables follow, `app::renaming` changes the files.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use fg_core::{EditorState, FileKind, FileNode};
use fg_extension::{ProjectSource, SaveEdit, TypeRename, TypeRenameError, TypeRenameRequest};
use fg_i18n::{msg, t};

use crate::workspace_edit::{Change, read_closed};

/// A file of no language that is longer is data.
const LONGEST_OTHER: u64 = 1 << 20;

/// What was asked for: the name at a place of a tab, and the new one.
#[derive(Debug, Clone)]
pub struct Asked {
    pub path: PathBuf,
    pub char_offset: usize,
    pub new_name: String,
}

/// What the new name changes, before the user agreed.
pub struct Planned {
    pub rename: TypeRename,
    pub new_name: String,
    /// The texts of the files, as the edits are for them.
    texts: BTreeMap<PathBuf, String>,
}

pub enum Answer {
    Planned(Box<Planned>),
    /// No extension knows a type of the project there: for the language server.
    NoType(Asked),
    Failed(String),
}

#[derive(Default)]
pub struct TypeRenameState {
    asked: Option<(Asked, Receiver<Answer>)>,
}

impl TypeRenameState {
    /// Looks at the name of `asked`, which is `old_name`. Asks for another frame
    /// of `ctx` once it is known.
    pub fn request(&mut self, ctx: &egui::Context, state: &EditorState, asked: Asked, old_name: &str) {
        let (sender, receiver) = channel();
        let files: Vec<File> = state.project.as_ref().map(|project| files_of(&project.tree, state)).unwrap_or_default();
        let (question, old_name, ctx) = (asked.clone(), old_name.to_string(), ctx.clone());
        std::thread::spawn(move || {
            let _ = sender.send(answer(files, question, &old_name));
            ctx.request_repaint();
        });
        self.asked = Some((asked, receiver));
    }

    pub fn poll(&mut self) -> Option<Answer> {
        let (asked, receiver) = self.asked.as_ref()?;
        let answer = match receiver.try_recv() {
            Ok(answer) => answer,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Answer::NoType(asked.clone()),
        };
        self.asked = None;
        Some(answer)
    }
}

/// A file of the project, with the text of its tab if it has one.
struct File {
    path: PathBuf,
    language: Option<&'static str>,
    open: Option<ropey::Rope>,
}

fn files_of(root: &FileNode, state: &EditorState) -> Vec<File> {
    let mut files = Vec::new();
    let mut left = vec![root];
    while let Some(node) = left.pop() {
        match node.kind {
            FileKind::Dir => left.extend(node.children.iter().rev()),
            FileKind::File => files.push(File {
                path: node.path.clone(),
                language: state.languages.language_for_path(&node.path).map(|language| language.static_id),
                open: state.find_tab(&node.path).map(|tab| state.open_tabs[tab].buffer.rope().clone()),
            }),
        }
    }
    files
}

fn answer(files: Vec<File>, asked: Asked, old_name: &str) -> Answer {
    let mut sources = Vec::new();
    for file in files {
        match read(file, old_name, &asked.new_name) {
            Ok(source) => sources.extend(source),
            Err(failure) => return Answer::Failed(failure),
        }
    }
    let Some(file) = sources.iter().position(|source| source.path == asked.path) else { return Answer::NoType(asked) };
    let byte = sources[file].text.char_indices().nth(asked.char_offset).map_or(sources[file].text.len(), |(byte, _)| byte);
    let request = TypeRenameRequest { files: &sources, file, byte, new_name: &asked.new_name };
    match syntax::rename_type(request) {
        None => Answer::NoType(asked),
        Some(Err(error)) => Answer::Failed(told(&error, &asked.new_name)),
        Some(Ok(rename)) => {
            let texts = sources.into_iter().map(|source| (source.path, source.text)).collect();
            Answer::Planned(Box::new(Planned { rename, new_name: asked.new_name, texts }))
        }
    }
}

/// The file, if it may have something to do with the name.
fn read(file: File, old_name: &str, new_name: &str) -> Result<Option<ProjectSource>, String> {
    let File { path, language, open } = file;
    let is_named_so = path.file_name().is_some_and(|name| name.to_string_lossy().contains(old_name));
    let is_too_long = || std::fs::metadata(&path).is_ok_and(|metadata| metadata.len() > LONGEST_OTHER);
    if language.is_none() && open.is_none() && is_too_long() {
        return Ok(None);
    }
    let text = match open.map(|rope| Ok(rope.to_string())).unwrap_or_else(|| read_closed(&path).map(|(text, _)| text)) {
        Ok(text) => text,
        // Not in UTF-8, so that what it names cannot be changed.
        Err(err) if language.is_some() && std::fs::read(&path).is_ok_and(|bytes| holds(&bytes, old_name)) => {
            return Err(format!("{}: {err}", path.display()));
        }
        Err(_) => return Ok(None),
    };
    let is_concerned = is_named_so || holds(text.as_bytes(), old_name) || text.contains(new_name);
    Ok(is_concerned.then_some(ProjectSource { path, language_id: language, text }))
}

/// Whether `text` has `name` in some case: `someClass` and `SOME_CLASS` for
/// `SomeClass`. The end of a longer one is left out, which a plural may change.
fn holds(text: &[u8], name: &str) -> bool {
    let name = name.as_bytes();
    let name = if name.len() > 3 { &name[..name.len() - 1] } else { name };
    let Some((first, rest)) = name.split_first() else { return false };
    let is_at = |start: usize| {
        let mut letters = text[start + 1..].iter().filter(|letter| **letter != b'_');
        rest.iter().filter(|letter| **letter != b'_').all(|letter| letters.next().is_some_and(|found| found.eq_ignore_ascii_case(letter)))
    };
    memchr::memchr2_iter(first.to_ascii_lowercase(), first.to_ascii_uppercase(), text).any(is_at)
}

fn told(error: &TypeRenameError, new_name: &str) -> String {
    match error {
        TypeRenameError::NotAName => msg::invalid_path_name(new_name),
        TypeRenameError::Exists => msg::type_exists(new_name),
        TypeRenameError::TakenIn(path) => msg::type_name_taken(new_name, &path.display().to_string()),
    }
}

impl Planned {
    /// What becomes of the files where only the variables called one of
    /// `renamed` follow.
    pub fn changes(&self, renamed: &BTreeSet<String>) -> Result<Vec<Change>, String> {
        let variables = self.rename.variables.iter().filter(|variables| renamed.contains(&variables.old_name));
        let mut edits: BTreeMap<&Path, Vec<SaveEdit>> = BTreeMap::new();
        for (path, of_file) in self.rename.edits.iter().chain(variables.flat_map(|variables| &variables.edits)) {
            edits.entry(path).or_default().extend(of_file.iter().cloned());
        }
        let change = |(path, edits): (&Path, Vec<SaveEdit>)| {
            let old = self.texts.get(path).cloned().unwrap_or_default();
            let new = fg_extension::apply_save_edits(&old, &edits).ok_or_else(|| t().errors.rename_text_changed.to_string())?;
            Ok(Change { path: path.to_path_buf(), old, new })
        };
        edits.into_iter().map(change).collect()
    }
}

#[cfg(test)]
#[path = "type_rename_test.rs"]
mod type_rename_test;
