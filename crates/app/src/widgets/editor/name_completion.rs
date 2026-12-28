//! What a word may name of what other files declare, for a file no language
//! server answers for yet: the types of the project and of its libraries, and
//! the functions and properties declared outside of any type. Accepting one
//! imports it. Where a name fits and what the file has already is the
//! extension's to say (`syntax::NameSite`).

use std::path::Path;

use fg_core::Language;
use fg_extension::{NameMatch, TypeLibrary, match_name};
use syntax::{FreeMember, MemberKind, NameSite, Tree, Visibility, split_name};

use super::completion::{CompletionItem, CompletionKind};
use super::function_types::FunctionTypes;
use super::widget::{ParsedFile, read_and_parse};
use crate::free_members::FreeMembers;

/// How many of the project's names are offered. More letters bring the others.
const MAX_NAMES: usize = 50;

/// The same of the libraries' names. Each may take a look into its jar the
/// first time, a tenth of a millisecond.
const MAX_LIBRARY_NAMES: usize = 30;

/// How many of the project's methods that are called on a type. They come last.
const MAX_STATICS: usize = 20;

/// The shortest words that are looked up in the project and in the libraries,
/// where shorter ones start hundreds of names.
const MIN_LETTERS: usize = 2;
const MIN_LIBRARY_LETTERS: usize = 3;

/// Where names are looked for.
#[derive(Clone, Copy)]
pub(super) struct Names<'a> {
    pub free_members: &'a FreeMembers,
    pub library: Option<&'a dyn TypeLibrary>,
    /// The file being edited, whose own names are in its text.
    pub path: &'a Path,
}

impl Names<'_> {
    /// Those that fit `word`, which starts at `byte` of `text`, with its first
    /// letter as written. `tree` is that of `text`.
    pub(super) fn fitting(&self, word: &str, tree: &Tree, text: &str, language: Language, byte: usize) -> Vec<CompletionItem> {
        let letters = word.chars().count();
        if letters < MIN_LETTERS {
            return Vec::new();
        }
        let Some(site) = syntax::name_site(tree, text, language, byte) else { return Vec::new() };
        let library = self.library.filter(|_| letters >= MIN_LIBRARY_LETTERS);
        if site.is_parameter {
            return self.new_parameters(word, language, &site, library);
        }
        let mut found = self.found(word, language, &site, library);
        self.tell_lambdas(&mut found, tree, text, language);
        found.iter().map(|free| item(free, &site)).collect()
    }

    /// The new parameters that `word` starts, each of a type of the project or of
    /// `library` that it is named after: `order: Order`.
    fn new_parameters(&self, word: &str, language: Language, site: &NameSite, library: Option<&dyn TypeLibrary>) -> Vec<CompletionItem> {
        let mut letters = word.chars();
        // `Or` is no name for one.
        let Some(first) = letters.next().filter(|first| first.is_lowercase()) else { return Vec::new() };
        let word = first.to_uppercase().chain(letters).collect::<String>();
        let types = self.found(&word, language, site, library).into_iter();
        let written = types.filter_map(|free| {
            let label = syntax::parameter_of_type(language, &free.member.name).into_iter().next()?;
            Some(CompletionItem { label, kind: CompletionKind::NewName, ..item(&free, site) })
        });
        written.collect()
    }

    fn tell_lambdas(&self, found: &mut [FreeMember], tree: &Tree, text: &str, language: Language) {
        if !found.iter().any(|free| free.member.lambda.as_ref().is_some_and(|lambda| !lambda.told_by.is_empty())) {
            return;
        }
        let edited = ParsedFile { language, tree: tree.clone(), source: text.to_string() };
        let types = FunctionTypes { free_members: self.free_members, reader: language, path: self.path };
        let read = |path: &Path, language: Language| read_and_parse(self.free_members, path, language);
        for free in found {
            types.tell(std::slice::from_mut(&mut free.member), &edited, &read);
        }
    }

    /// What a file that uses `name` at `byte` of `text` may import to have it,
    /// each in full. Nothing when it has it already.
    pub(super) fn imports_of(&self, name: &str, tree: &Tree, text: &str, language: Language, byte: usize) -> Vec<String> {
        let site = syntax::name_site(tree, text, language, byte).filter(|site| !site.is_parameter);
        let Some(site) = site else { return Vec::new() };
        let found = self.found(name, language, &site, self.library).into_iter();
        let called = found.filter(|free| free.member.name == name && !site.knows(&free.qualified_name));
        called.map(|free| free.qualified_name).collect()
    }

    /// The types called `name` that a file may import to use it at `byte` of
    /// `text`, each in full. Nothing when it has one already.
    pub(super) fn types_called(&self, name: &str, tree: &Tree, text: &str, language: Language, byte: usize) -> Vec<String> {
        let site = syntax::name_site(tree, text, language, byte).filter(|site| !site.is_parameter);
        let Some(site) = site else { return Vec::new() };
        let is_it = |free: &FreeMember| free.member.name == name && free.member.kind == MemberKind::Type && free.holder.is_none();
        let types: Vec<FreeMember> = self.found(name, language, &site, self.library).into_iter().filter(is_it).collect();
        if types.iter().any(|free| site.knows(&free.qualified_name)) {
            return Vec::new();
        }
        types.into_iter().map(|free| free.qualified_name).collect()
    }

    /// Whether a file whose names are those of `site` may import a type called
    /// `name`, and has none, then whether there is a function called that.
    pub(super) fn types_to_import(&self, name: &str, language: Language, site: &NameSite) -> (bool, bool) {
        let found = self.found(name, language, site, self.library);
        let called = found.iter().filter(|free| free.member.name == name && free.holder.is_none());
        let (types, functions): (Vec<_>, Vec<_>) = called.partition(|free| free.member.kind == MemberKind::Type);
        (!types.is_empty() && !types.iter().any(|free| site.knows(&free.qualified_name)), !functions.is_empty())
    }

    /// What fits `word`, written where `site` is, of the project and `library`.
    fn found(&self, word: &str, language: Language, site: &NameSite, library: Option<&dyn TypeLibrary>) -> Vec<FreeMember> {
        let library = library.map(|library| library.names(language.id(), word, MAX_LIBRARY_NAMES)).unwrap_or_default();
        let mut found: Vec<&FreeMember> = self.of_the_project(word, language, site);
        found.extend(library.iter().filter(|free| !(site.types_only && free.member.kind != MemberKind::Type)));

        // One the file can use already is the one its name stands for.
        let known: Vec<&str> = found.iter().filter(|free| site.knows(&free.qualified_name)).map(|free| free.member.name.as_str()).collect();
        let is_hidden = |free: &FreeMember| {
            if let Some(holder) = free.holder.as_ref().filter(|_| !site.knows(&free.qualified_name)) {
                // Another type of its name is the one that would be meant.
                return site.has(split_name(holder).1) && !site.knows(holder);
            }
            let name = free.member.name.as_str();
            (known.contains(&name) || site.has(name)) && !site.knows(&free.qualified_name)
        };
        found.iter().filter(|free| !is_hidden(free)).map(|free| (*free).clone()).collect()
    }

    fn of_the_project(&self, word: &str, language: Language, site: &NameSite) -> Vec<&FreeMember> {
        let functions = self.free_members.of(language).filter(|(_, free)| !site.types_only && free.extends.is_empty());
        let types = self.free_members.types_seen_from(language).map(|(path, _, free)| (path, free));
        let has_statics = !site.types_only && word.chars().count() >= MIN_LIBRARY_LETTERS;
        let is_visible = |free: &FreeMember| match free.visibility {
            Visibility::Everywhere | Visibility::OtherLanguages => true,
            Visibility::Package => split_name(&free.qualified_name).0 == site.package,
            Visibility::File => false,
        };
        let is_wanted = |(path, free): &(&Path, &FreeMember)| *path != self.path && is_visible(free);
        let mut found = best(types.chain(functions), word, MAX_NAMES, is_wanted);
        if has_statics {
            let statics = self.free_members.statics_seen_from(language, &site.package);
            found.extend(best(statics, word, MAX_STATICS, |(path, _)| *path != self.path));
        }
        found
    }
}

/// The `limit` of `names` that fit `word` best, of those that are `wanted`: asked
/// last, as few fit and a path takes long to compare.
fn best<'a>(
    names: impl Iterator<Item = (&'a Path, &'a FreeMember)>,
    word: &str,
    limit: usize,
    wanted: impl Fn(&(&Path, &FreeMember)) -> bool,
) -> Vec<&'a FreeMember> {
    let fitting = names.filter_map(|name| Some((fit(&name.1.member.name, word)?, name)));
    let mut found: Vec<(NameMatch, &FreeMember)> = fitting.filter(|(_, name)| wanted(name)).map(|(fit, (_, free))| (fit, free)).collect();
    found.sort_by_key(|(fit, free)| (*fit, free.member.name.len(), &free.qualified_name));
    let mut found: Vec<&FreeMember> = found.into_iter().map(|(_, free)| free).collect();
    // Overloads read the same.
    found.dedup_by(|a, b| a.qualified_name == b.qualified_name);
    found.truncate(limit);
    found
}

/// How `name` fits `word`, its first letter as written.
fn fit(name: &str, word: &str) -> Option<NameMatch> {
    if name.chars().next() == word.chars().next() { match_name(name, word) } else { None }
}

/// `free` as a file whose names are those of `site` uses it.
fn item(free: &FreeMember, site: &NameSite) -> CompletionItem {
    let is_type = free.member.kind == MemberKind::Type;
    let mut item = CompletionItem::of_member(free.member.clone());
    if is_type {
        item.kind = CompletionKind::Type;
        item.detail = Some(split_name(&free.qualified_name).0.to_string()).filter(|package| !package.is_empty());
    }
    item.import = Some(free.qualified_name.clone());
    if let Some(holder) = free.holder.as_ref().filter(|_| !site.knows(&free.qualified_name)) {
        let (_, name) = split_name(holder);
        item.written = Some(format!("{name}.{}", item.label));
        item.detail = Some(item.detail.map_or_else(|| name.to_string(), |gives| format!("{name} · {gives}")));
        item.import = Some(holder.clone());
    }
    item
}

#[cfg(test)]
#[path = "name_completion_test.rs"]
mod name_completion_test;
