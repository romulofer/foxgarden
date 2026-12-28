//! Marks the imports that cannot be: of a member that is not static, of a type as
//! if it were a member or the other way round, and of what is nowhere. The last
//! only where all that could have it is known. Better one too few than one too
//! many.

use std::collections::HashSet;
use std::path::Path;

use fg_core::{Diagnostic, Language, OfferedFix, Severity};
use fg_i18n::msg;
use syntax::{ImportKind, WrittenImport, split_name};

use super::background_marks::Found;
use super::missing_imports::AllNames;
use super::widget::{StaticMember, TypesByName};

/// What is wrong with an import, and whether `WrittenImport::switch` mends it.
type Wrong = (String, bool);

pub(super) fn wrong_imports(types: &TypesByName, path: &Path, names: &AllNames) -> Found {
    let edited = types.edited();
    let imports = syntax::written_imports(&edited.tree, &edited.source, edited.language);
    let mut found = Found::default();
    if imports.is_empty() {
        return found;
    }
    let known = Known::new(types, path, names);
    for import in imports {
        let Some((message, is_switched)) = known.wrong(&import) else { continue };
        if let Some(switch) = import.switch.filter(|_| is_switched) {
            let title = if import.kind == ImportKind::StaticMember { msg::import_without_static() } else { msg::import_with_static() };
            found.fixes.push(OfferedFix { at: import.range.clone(), title, edits: vec![switch], is_automatic: false });
        }
        found.marks.push(Diagnostic { range: import.range, severity: Severity::Error, message, server: None });
    }
    found
}

struct Known<'a> {
    types: &'a TypesByName<'a>,
    language: Language,
    path: &'a Path,
    names: &'a AllNames,
    /// The project's types by their names in full, the edited file's as they are
    /// in the buffer.
    of_project: HashSet<String>,
    /// What the project declares outside of any type.
    functions: HashSet<&'a str>,
    packages: HashSet<String>,
}

impl<'a> Known<'a> {
    fn new(types: &'a TypesByName<'a>, path: &'a Path, names: &'a AllNames) -> Self {
        let edited = types.edited();
        let language = edited.language;
        let own = syntax::declared_types(path, &edited.source, language);
        let others = names.free_members.types_seen_from(language).filter(|(of, ..)| *of != path).map(|(.., free)| free);
        let own = own.iter().filter(|free| free.holder.is_none());
        let of_project: HashSet<String> = own.chain(others).map(|free| free.qualified_name.clone()).collect();
        let functions: HashSet<&str> = names.free_members.of(language).map(|(_, free)| free.qualified_name.as_str()).collect();
        let packages = of_project.iter().map(String::as_str).chain(functions.iter().copied()).map(|name| split_name(name).0.to_string()).collect();
        Self { types, language, path, names, of_project, functions, packages }
    }

    fn wrong(&self, import: &WrittenImport) -> Option<Wrong> {
        let path = import.path.as_str();
        let (owner, name) = split_name(path);
        // One letter is what Android generates, its `R`.
        if owner.is_empty() || name.len() == 1 {
            return None;
        }
        if import.is_whole {
            return match import.kind {
                _ if self.is_type(path) => None,
                ImportKind::StaticMember if self.is_package(path) => Some((msg::import_is_a_package(path), true)),
                _ if self.is_package(path) => None,
                _ => self.not_found(import),
            };
        }
        let of_type = split_name(owner).1;
        match import.kind {
            ImportKind::StaticMember if self.is_type(owner) => {
                // A type declared in it is static, or is not to be imported so.
                if self.is_type(path) {
                    return None;
                }
                match self.types.member_of(owner, name) {
                    StaticMember::OfValues => Some((msg::import_is_not_static(name, of_type), false)),
                    StaticMember::Missing => Some((msg::import_has_no_member(name, of_type), false)),
                    StaticMember::Static | StaticMember::Unknown => None,
                }
            }
            ImportKind::StaticMember if self.is_type(path) => Some((msg::import_is_a_type(name), true)),
            ImportKind::Type if self.is_type(path) => None,
            ImportKind::Type if self.is_type(owner) && self.types.member_of(owner, name) == StaticMember::Static => {
                Some((msg::import_is_a_static_member(name, of_type), true))
            }
            _ => self.not_found(import),
        }
    }

    /// Marks `import`, which is of no type, unless it is of something else or may
    /// be.
    fn not_found(&self, import: &WrittenImport) -> Option<Wrong> {
        let path = import.path.as_str();
        let owner = split_name(path).0;
        let is_known = self.names.has_all_libraries || self.names.library.has_all_of(owner);
        if !is_known || self.is_type(path) || self.functions.contains(path) {
            return None;
        }
        if import.kind == ImportKind::Any && (import.is_whole || !self.is_package(owner)) {
            return None;
        }
        if import.kind == ImportKind::Any && self.names.library.has_function(self.language.id(), path) {
            return None;
        }
        // What the build makes may be the type that this is in.
        let mut around = std::iter::successors(Some(path), |path| Some(split_name(path).0).filter(|owner| !owner.is_empty()));
        let is_made = around.any(|name| syntax::is_made_by_the_build(self.path, self.language, name));
        (!is_made).then(|| (msg::import_not_found(path), false))
    }

    fn is_type(&self, name: &str) -> bool {
        self.of_project.contains(name) || self.names.library.has_type_name(name)
    }

    fn is_package(&self, name: &str) -> bool {
        self.packages.contains(name) || self.names.library.has_package(name)
    }
}

#[cfg(test)]
#[path = "wrong_imports_test.rs"]
mod wrong_imports_test;
