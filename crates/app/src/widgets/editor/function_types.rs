//! What tells which function a call is given last when only the declaration of
//! its parameter's type does (`TakenLambda::told_by`): Kotlin's `typealias` and
//! `fun interface`, and an interface of Java's with one method.

use std::path::Path;
use std::rc::Rc;

use fg_core::Language;
use syntax::{TypeMember, Visibility};

use super::widget::ParsedFile;
use crate::free_members::FreeMembers;

/// How many types are looked at for one list. Each may be in a file to read.
const MAX_TYPES: usize = 16;

/// Where such types are looked for.
pub(super) struct FunctionTypes<'a> {
    pub free_members: &'a FreeMembers,
    /// The language of the file being edited.
    pub reader: Language,
    /// That file, whose types are told by its text.
    pub path: &'a Path,
}

impl FunctionTypes<'_> {
    /// Gives each of `members` the function its type tells, none where none can
    /// be given. `edited` is what is being edited, and `read` the parse of
    /// another file.
    pub fn tell(&self, members: &mut [TypeMember], edited: &ParsedFile, read: &dyn Fn(&Path, Language) -> Option<Rc<ParsedFile>>) {
        let is_open = |member: &TypeMember| member.lambda.as_ref().is_some_and(|lambda| !lambda.told_by.is_empty());
        if !members.iter().any(is_open) {
            return;
        }
        let own = syntax::declared_types(self.path, &edited.source, edited.language);
        // Those looked at, with the files that may declare them.
        let mut types: Vec<(String, Vec<Rc<ParsedFile>>)> = Vec::new();
        for member in members.iter_mut().filter(|member| is_open(member)) {
            let name = member.lambda.as_ref().map(|lambda| lambda.told_by.clone()).unwrap_or_default();
            if !types.iter().any(|(known, _)| *known == name) {
                let is_function = own.iter().any(|free| free.member.name == name && free.member.lambda.is_some());
                let others = self.free_members.types_named(self.reader, &name).filter(|(path, _, free)| {
                    *path != self.path && free.visibility != Visibility::File && free.member.lambda.is_some()
                });
                let mut files = Vec::new();
                if types.len() < MAX_TYPES && !is_function {
                    files.extend(others.filter_map(|(path, language, _)| read(path, language)));
                }
                types.push((name.clone(), files));
            }
            let files = types.iter().find(|(known, _)| *known == name).map(|(_, files)| files.as_slice()).unwrap_or_default();
            let of = |file: &ParsedFile| syntax::declared_lambda(&file.tree, &file.source, file.language, member);
            member.lambda = of(edited).or_else(|| files.iter().find_map(|file| of(file)));
        }
    }
}
