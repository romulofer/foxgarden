//! Completion inside a string that names another file by its path: the
//! `'../'` of `import { Task } from '../'`. The extension that owns the
//! language says where such a string is and how its paths are spelled
//! (`syntax::module_path_site`); this lists the folder the typed part points
//! to, relative to the file being edited.
//!
//! Reads one folder, only on the keystroke that asks (a `/`, a character
//! typed inside the string with no popup open, Ctrl+Space, or accepting a
//! folder), never per frame.

use std::path::Path;

use fg_core::Language;
use fg_extension::ModulePathSite;
use syntax::Tree;

use super::completion::{CompletionItem, CompletionKind, CompletionState, filter_and_rank};

/// What the caret at `cursor_byte` is in. `None` outside any path string;
/// `Some(None)` inside one with nothing to offer (a package name, a folder
/// that does not exist, or no entry matching what is typed).
pub(super) fn popup_at(
    language: Language,
    tree: &Tree,
    text: &str,
    cursor_byte: usize,
    file: &Path,
) -> Option<Option<CompletionState>> {
    let site = syntax::module_path_site(tree, text, language, cursor_byte)?;
    Some(popup_for_site(&site, text, cursor_byte, file))
}

fn popup_for_site(site: &ModulePathSite, text: &str, cursor_byte: usize, file: &Path) -> Option<CompletionState> {
    let typed = text.get(site.content.start..cursor_byte)?;
    let (anchor_byte, candidates) = candidates(site, typed, file)?;
    let segment = &text[anchor_byte..cursor_byte];
    if filter_and_rank(&candidates, segment).is_empty() {
        return None;
    }
    Some(CompletionState::open(anchor_byte, candidates))
}

/// The entries of the folder `typed` points to, and the byte the popup is
/// anchored at: right after the last `/`, so the segment being typed is
/// the filter. `None` when `typed` is not a path relative to `file`.
pub(super) fn candidates(site: &ModulePathSite, typed: &str, file: &Path) -> Option<(usize, Vec<CompletionItem>)> {
    let relative = typed.starts_with("./") || typed.starts_with("../");
    if typed.starts_with('/') || (site.bare_names_are_packages && !relative) {
        return None;
    }
    let (folder_part, segment) = typed.rsplit_once('/').unwrap_or(("", typed));
    let anchor_byte = site.content.start + typed.len() - segment.len();
    let folder = file.parent()?.join(folder_part);
    Some((anchor_byte, folder_entries(&folder, file, &site.implied_extensions)))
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
                return Some(CompletionItem {
                    label: format!("{name}/"),
                    kind: CompletionKind::Folder,
                    detail: None,
                    has_params: false,
                    is_common: false,
                    lambda: None,
                    import: None,
                    written: None,
                });
            }
            let stem = implied_extensions
                .iter()
                .find_map(|extension| name.strip_suffix(extension.as_str()).filter(|stem| !stem.is_empty()));
            Some(CompletionItem {
                label: stem.unwrap_or(&name).to_string(),
                kind: CompletionKind::File,
                detail: stem.map(|_| name.clone()),
                has_params: false,
                is_common: false,
                lambda: None,
                import: None,
                written: None,
            })
        })
        .collect();
    items.sort_by(|a, b| a.label.cmp(&b.label));
    items.dedup_by(|a, b| a.label == b.label);
    items
}

#[cfg(test)]
#[path = "path_completion_test.rs"]
mod path_completion_test;
