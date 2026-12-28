//! Completion in the path of an `import`: the packages and types that what is
//! written so far has, of the project and of its libraries. Where such a path is
//! and how it ends is the extension's to say (`syntax::import_site`).
//!
//! Gathered when a popup opens, never per frame.

use std::collections::BTreeMap;

use fg_core::Language;
use syntax::{FreeMember, ImportSite, Importable, ImportableKind, MemberView, ReceiverType, Visibility, split_name};

use super::type_lookup::KnownTypes;
use crate::widgets::editor::completion::{CompletionItem, CompletionKind};

/// What may come next in the path of `site`, whose name ends at `cursor_byte` of
/// `text`. `members` are those of a type as they are seen by its name.
pub(super) fn candidates(
    language: Language,
    site: &ImportSite,
    text: &str,
    cursor_byte: usize,
    known: &KnownTypes,
    members: impl FnOnce(ReceiverType) -> Vec<CompletionItem>,
) -> Vec<CompletionItem> {
    let mut found: BTreeMap<String, ImportableKind> = BTreeMap::new();
    let mut add = |one: Importable| {
        let kind = found.entry(one.name).or_insert(one.kind);
        *kind = one.kind.min(*kind);
    };
    of_the_project(language, &site.within, known).for_each(&mut add);
    known.library.map(|library| library.importable(language.id(), &site.within)).into_iter().flatten().for_each(&mut add);

    let is_followed = text[cursor_byte..].starts_with('.');
    let mut items: Vec<CompletionItem> = found.into_iter().map(|(name, kind)| {
        let goes_on = kind == ImportableKind::Package || (site.of_members && kind == ImportableKind::Type);
        let ending = if !goes_on { site.ending } else if is_followed { "" } else { "." };
        let written = Some(format!("{name}{ending}"));
        let kind = if goes_on { CompletionKind::Package } else { CompletionKind::Type };
        CompletionItem { written, ..CompletionItem::named(name, kind) }
    }).collect();
    if site.of_members && !site.within.is_empty() {
        for member in members(type_named(&site.within)) {
            if !items.iter().any(|item| item.label == member.label) {
                let written = Some(format!("{}{}", member.label, site.ending));
                items.push(CompletionItem { detail: member.detail, written, ..CompletionItem::named(member.label, CompletionKind::Word) });
            }
        }
    }
    items
}

/// What the project's files declare right in `within`.
fn of_the_project<'a>(language: Language, within: &'a str, known: &'a KnownTypes) -> impl Iterator<Item = Importable> + 'a {
    let types = known.free_members.types_seen_from(language).map(|(.., free)| (free, ImportableKind::Type));
    let functions = known.free_members.of(language).map(|(_, free)| (free, ImportableKind::Function));
    let is_seen = |free: &FreeMember| matches!(free.visibility, Visibility::Everywhere | Visibility::OtherLanguages);
    types.chain(functions).filter(move |(free, _)| is_seen(free)).filter_map(move |(free, kind)| {
        let rest = match within {
            "" => free.qualified_name.as_str(),
            _ => free.qualified_name.strip_prefix(within)?.strip_prefix('.')?,
        };
        Some(match rest.split_once('.') {
            Some((package, _)) => Importable { name: package.to_string(), kind: ImportableKind::Package },
            // What is in no package cannot be imported.
            None if within.is_empty() => return None,
            None => Importable { name: rest.to_string(), kind },
        })
    })
}

/// The type `qualified_name`, by its name.
fn type_named(qualified_name: &str) -> ReceiverType {
    let name = split_name(qualified_name).1.to_string();
    ReceiverType {
        source_name: name.clone(),
        type_name: name,
        view: MemberView::Static,
        in_this_file: false,
        library_names: vec![qualified_name.to_string()],
        steps: Vec::new(),
        is_the_receivers: false,
        otherwise: None,
        excluded: Vec::new(),
    }
}
