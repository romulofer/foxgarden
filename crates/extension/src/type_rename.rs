//! Renaming a type in all of a project's files (`Extension::rename_type`).

use std::path::PathBuf;

use crate::SaveEdit;

/// A file of the project as it is now, with a tab's edits.
#[derive(Debug, Clone)]
pub struct ProjectSource {
    pub path: PathBuf,
    /// `None` for one in no language: a configuration file may name a type too.
    pub language_id: Option<&'static str>,
    pub text: String,
}

/// The name at `byte` of `files[file]` is to become `new_name`.
#[derive(Debug, Clone, Copy)]
pub struct TypeRenameRequest<'a> {
    /// Those that may name the type or are named after it: all of the project's
    /// that hold its name in some case, and those that hold `new_name`.
    pub files: &'a [ProjectSource],
    pub file: usize,
    pub byte: usize,
    pub new_name: &'a str,
}

/// The changes to some files, each with its edits in the text it was given with.
pub type FileEdits = Vec<(PathBuf, Vec<SaveEdit>)>;

/// What a type's new name changes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TypeRename {
    pub old_name: String,
    pub edits: FileEdits,
    /// What is named after the type, for the user to choose from.
    pub variables: Vec<RenamedVariables>,
    /// The variables that keep their name: other code, or what is outside of the
    /// project, may go by it.
    pub kept: Vec<KeptVariable>,
    /// The files named after the type, with their new paths.
    pub moved: Vec<(PathBuf, PathBuf)>,
}

/// All variables of one name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenamedVariables {
    pub old_name: String,
    pub new_name: String,
    /// How many are declared.
    pub count: usize,
    pub edits: FileEdits,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptVariable {
    pub path: PathBuf,
    pub name: String,
}

/// Why a type cannot have the new name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypeRenameError {
    /// It is no name for a type.
    NotAName,
    /// The package has a type of that name.
    Exists,
    /// This file uses another type of that name.
    TakenIn(PathBuf),
}
