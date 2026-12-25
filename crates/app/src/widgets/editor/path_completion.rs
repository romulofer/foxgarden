//! Completion inside a string that names another file by its path: the
//! `'../'` of `import { Task } from '../'`. The extension that owns the
//! language says where such a string is and how its paths are spelled
//! (`syntax::module_path_site`); this lists the folder the typed part points
//! to, relative to the file being edited. A path relative to no file
//! (`'@/models'`, `'react'`) goes on with what the extension names
//! (`syntax::module_path_targets`): packages, and folders the project's
//! configuration has a name for.
//!
//! Reads one folder and the few files that name others, only on the keystroke that asks (a `/`, a character
//! typed inside the string with no popup open, Ctrl+Space, or accepting a
//! folder), never per frame.

use std::collections::HashSet;
use std::path::Path;

use fg_core::Language;
use fg_extension::{ModulePathSite, ModulePathTargets};
use syntax::Tree;

use super::completion::{CompletionItem, CompletionKind, CompletionState, filter_and_rank};

/// What the caret at `cursor_byte` is in. `None` outside any path string;
/// `Some(None)` inside one with nothing to offer (a folder
/// that does not exist, or no entry matching what is typed).
pub(super) fn popup_at(
    language: Language,
    tree: &Tree,
    text: &str,
    cursor_byte: usize,
    file: &Path,
) -> Option<Option<CompletionState>> {
    let (site, language) = syntax::module_path_site(tree, text, language, cursor_byte)?;
    Some(popup_for_site(&site, language, text, cursor_byte, file))
}

fn popup_for_site(
    site: &ModulePathSite,
    language: Language,
    text: &str,
    cursor_byte: usize,
    file: &Path,
) -> Option<CompletionState> {
    let typed = text.get(site.content.start..cursor_byte)?;
    let (anchor_byte, candidates) = candidates(site, language, typed, file)?;
    let segment = &text[anchor_byte..cursor_byte];
    if filter_and_rank(&candidates, segment).is_empty() {
        return None;
    }
    Some(CompletionState::open(anchor_byte, candidates))
}

/// The entries of the folder `typed` points to, or what else may come next,
/// and the byte the popup is anchored at: right after the last `/`, so the
/// segment being typed is the filter. `None` for an absolute path and for the
/// dots a relative one starts with.
pub(super) fn candidates(
    site: &ModulePathSite,
    language: Language,
    typed: &str,
    file: &Path,
) -> Option<(usize, Vec<CompletionItem>)> {
    let relative = typed.starts_with("./") || typed.starts_with("../");
    if typed.starts_with('/') || (site.bare_names_are_packages && matches!(typed, "." | "..")) {
        return None;
    }
    let segment = typed.rsplit('/').next().unwrap_or(typed);
    let folder_part = &typed[..typed.len() - segment.len()];
    let anchor_byte = site.content.start + folder_part.len();
    if relative || !site.bare_names_are_packages {
        let folder = file.parent()?.join(folder_part);
        let mut entries = folder_entries(&folder, file, &site.implied_extensions);
        if relative {
            let names = syntax::module_path_targets(language, file, folder_part).names;
            entries.extend(target_items(ModulePathTargets { names, folders: Vec::new() }, file, &[]));
        }
        return Some((anchor_byte, entries));
    }
    let targets = syntax::module_path_targets(language, file, folder_part);
    Some((anchor_byte, target_items(targets, file, &site.implied_extensions)))
}

/// What `targets` name, one item per label: the names, then what is in the
/// folders.
fn target_items(targets: ModulePathTargets, current: &Path, implied_extensions: &[String]) -> Vec<CompletionItem> {
    let named = targets.names.into_iter().map(|name| {
        let kind = if name.text.ends_with('/') { CompletionKind::Folder } else { CompletionKind::File };
        item(name.text, kind, name.detail)
    });
    let mut items: Vec<CompletionItem> = named.collect();
    for folder in targets.folders {
        let entries = match &folder.ending {
            Some(ending) => {
                let mut entries = folder_entries(&folder.path, current, std::slice::from_ref(ending));
                // A file's full name is shown only where its ending was left out.
                entries.retain(|entry| entry.kind == CompletionKind::Folder || entry.detail.is_some());
                entries
            }
            None => folder_entries(&folder.path, current, implied_extensions),
        };
        items.extend(entries.into_iter().filter(|entry| entry.label != "node_modules/"));
    }
    let mut seen = HashSet::new();
    items.retain(|item| seen.insert(item.label.clone()));
    items
}

fn item(label: String, kind: CompletionKind, detail: Option<String>) -> CompletionItem {
    CompletionItem { label, kind, detail, has_params: false, is_common: false, lambda: None, import: None, written: None }
}

/// Every entry of `folder` but hidden ones and `current` itself: a folder as
/// `name/`, a file without the first of `implied_extensions` it ends with
/// (its full name then shown beside it). Sorted, one item per label.
pub(super) fn folder_entries(folder: &Path, current: &Path, implied_extensions: &[String]) -> Vec<CompletionItem> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut items: Vec<CompletionItem> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            if name.starts_with('.') || entry.path() == current {
                return None;
            }
            if entry.path().is_dir() {
                return Some(item(format!("{name}/"), CompletionKind::Folder, None));
            }
            let stem = implied_extensions
                .iter()
                .find_map(|extension| name.strip_suffix(extension.as_str()).filter(|stem| !stem.is_empty()));
            Some(item(stem.unwrap_or(&name).to_string(), CompletionKind::File, stem.map(|_| name.clone())))
        })
        .collect();
    items.sort_by(|a, b| a.label.cmp(&b.label));
    items.dedup_by(|a, b| a.label == b.label);
    items
}

#[cfg(test)]
#[path = "path_completion_test.rs"]
mod path_completion_test;
