//! The components a file declares for its framework, told by the extensions that
//! know one.

use std::path::Path;

use fg_core::Language;
use fg_extension::FileComponents;
use tree_sitter::Tree;

/// What every installed extension finds in `source`, together.
pub fn components(tree: &Tree, source: &str, language: Language, path: &Path) -> FileComponents {
    let mut all = FileComponents::default();
    for extension in &crate::providers::providers().extensions {
        let found = extension.components(language.id(), path, tree, source);
        all.components.extend(found.components);
        all.types.extend(found.types);
    }
    all
}
