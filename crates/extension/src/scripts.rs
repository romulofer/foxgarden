//! Scripts known by their first line, `#!/usr/bin/env python3`, as a program
//! that is installed under a bare name has no extension to tell its language.

use std::io::Read;
use std::path::Path;

use crate::LanguageId;

/// The programs that run the scripts of a language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptInterpreters {
    pub language_id: LanguageId,
    /// By their names without a version: `python` is `python3.12` too.
    pub names: Vec<String>,
}

impl ScriptInterpreters {
    pub fn new(language_id: &str, names: &[&str]) -> Self {
        Self { language_id: language_id.into(), names: names.iter().map(|name| name.to_string()).collect() }
    }
}

/// The program that `source` names in its first line, without its folder and
/// version. `None` for one that does not start with `#!`.
pub fn script_interpreter(source: &str) -> Option<&str> {
    let line = source.strip_prefix('\u{feff}').unwrap_or(source).strip_prefix("#!")?.lines().next()?;
    let mut words = line.split_whitespace();
    let name = |word: &'_ str| word.rfind(['/', '\\']).map_or(0, |slash| slash + 1);
    let mut program = words.next()?;
    if &program[name(program)..] == "env" {
        // `env -S NAME=value bash -e`: its options and variables come first.
        program = words.find(|word| !word.starts_with('-') && !word.contains('='))?;
    }
    let program = &program[name(program)..];
    let program = program.strip_suffix(".exe").unwrap_or(program);
    let unversioned = program.trim_end_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | '-'));
    (!unversioned.is_empty()).then_some(unversioned)
}

/// The same for the file at `path`, where its name has no extension: one that
/// has is known by that.
pub fn interpreter_of_file(path: &Path) -> Option<String> {
    if path.extension().is_some() {
        return None;
    }
    let mut start = Vec::new();
    std::fs::File::open(path).ok()?.take(256).read_to_end(&mut start).ok()?;
    script_interpreter(&String::from_utf8_lossy(&start)).map(str::to_string)
}

#[cfg(test)]
#[path = "scripts_test.rs"]
mod scripts_test;
