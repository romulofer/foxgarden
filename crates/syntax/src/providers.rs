//! The extensions asked per-file questions from inside this crate — where a
//! file's run markers go (`run_targets`), which HTTP routes it declares
//! (`http_routes`), what a type's members are (`code_model`).
//!
//! **Installed process-wide, like the grammars next door**, and for the
//! same reason: the answers are wanted deep inside the editor's paint path
//! (`widgets::editor::widget`) and on background scan threads, neither of
//! which has a registry in reach, and the set of extensions never changes
//! after startup. `install` is called next to `grammars::install`, so an
//! editor that has one has the other.

use std::collections::HashMap;
use std::sync::{OnceLock, RwLock, RwLockReadGuard};

use fg_core::Language;
use fg_extension::{ExtensionHandle, Registry, Snippet};

#[derive(Default)]
pub(crate) struct Providers {
    /// Every installed extension, in installation order.
    pub(crate) extensions: Vec<ExtensionHandle>,
    /// Each registered language's file extensions, keyed by language id —
    /// what `code_model` needs to find the file a type is declared in.
    pub(crate) file_extensions: HashMap<String, Vec<String>>,
    /// The other languages whose types each one's files use, those installed
    /// alone.
    pub(crate) languages_read: HashMap<String, Vec<Language>>,
    /// Each language's live templates and reserved words, gathered once at
    /// installation from every extension that has any: word completion asks
    /// for them on a keystroke, and they never change afterwards.
    pub(crate) snippets: HashMap<String, Vec<Snippet>>,
    pub(crate) keywords: HashMap<String, Vec<String>>,
    /// Each language's comment markers, for Ctrl+/.
    pub(crate) comments: HashMap<String, fg_extension::CommentTokens>,
    /// Languages whose files declare functions outside of any type.
    pub(crate) with_free_members: std::collections::HashSet<String>,
    /// The languages whose files are read for the types they declare.
    pub(crate) with_declared_types: std::collections::HashSet<String>,
    /// The languages extensions have completions of their own in.
    pub(crate) with_completions: std::collections::HashSet<String>,
    /// Languages a breakpoint gutter is drawn for.
    pub(crate) debuggable: std::collections::HashSet<String>,
    /// Those of them a debugger evaluates expressions in.
    pub(crate) read_by_debugger: std::collections::HashSet<String>,
    /// Directory names the project tree treats as source roots.
    pub(crate) source_root_dir_names: Vec<String>,
    /// Server commands that carry a `WorkspaceEdit` for the client to apply.
    pub(crate) workspace_edit_commands: Vec<String>,
    /// File icon glyphs by lowercase file extension, and by whole-filename
    /// pattern for files with no usable extension (checked second, as
    /// `Registry::language_for_path` does).
    pub(crate) icons_by_extension: HashMap<String, char>,
    pub(crate) icons_by_filename: Vec<(fg_extension::FilenamePattern, char)>,
    /// Each save action's id and the languages it applies to, so a save in
    /// any other language parses nothing.
    pub(crate) save_action_languages: Vec<(String, Vec<String>)>,
}

impl Providers {
    /// The id of the language whose files end in `extension`.
    pub(crate) fn language_with_extension(&self, extension: &str) -> Option<&str> {
        self.file_extensions.iter().find(|(_, extensions)| extensions.iter().any(|own| own == extension)).map(|(id, _)| id.as_str())
    }

    fn add(&mut self, registry: &Registry) {
        for handle in registry.handles() {
            if !self.extensions.iter().any(|existing| existing.id == handle.id) {
                self.extensions.push(handle);
            }
        }
        for command in registry.workspace_edit_commands() {
            if !self.workspace_edit_commands.contains(command) {
                self.workspace_edit_commands.push(command.clone());
            }
        }
        for action in registry.save_actions() {
            if !self.save_action_languages.iter().any(|(id, _)| *id == action.id) {
                self.save_action_languages.push((action.id.clone(), action.language_ids.clone()));
            }
        }
        for name in registry.source_root_dir_names() {
            if !self.source_root_dir_names.contains(name) {
                self.source_root_dir_names.push(name.clone());
            }
        }
        for registered in registry.languages() {
            let id = &registered.language.id;
            if let Some(glyph) = registry.file_icon(id) {
                for ext in &registered.language.file_extensions {
                    self.icons_by_extension.entry(ext.to_lowercase()).or_insert(glyph);
                }
                for pattern in registered.language.filename_patterns.iter().filter(|p| !p.goes_before_the_extension()) {
                    self.icons_by_filename.push((pattern.clone(), glyph));
                }
            }
            self.comments.entry(id.clone()).or_insert_with(|| registered.language.comments.clone());
            if registry.has_declared_types(id) {
                self.with_declared_types.insert(id.clone());
            }
            if registry.has_completions(id) {
                self.with_completions.insert(id.clone());
            }
            if registry.has_free_members(id) {
                self.with_free_members.insert(id.clone());
            }
            if registry.is_debuggable(id) {
                self.debuggable.insert(id.clone());
            }
            if registry.is_read_by_debugger(id) {
                self.read_by_debugger.insert(id.clone());
            }
            if self.file_extensions.contains_key(id) {
                continue;
            }
            self.file_extensions
                .insert(id.clone(), registered.language.file_extensions.clone());
            let mut snippets: Vec<Snippet> = Vec::new();
            let mut keywords: Vec<String> = Vec::new();
            for extension in &self.extensions {
                for snippet in extension.snippets(id) {
                    // Two extensions on one language may define the same
                    // trigger; the first installed wins, as with every
                    // other first-answer-wins lookup here.
                    if !snippets.iter().any(|s| s.trigger == snippet.trigger) {
                        snippets.push(snippet);
                    }
                }
                for keyword in extension.keywords(id) {
                    if !keywords.contains(&keyword) {
                        keywords.push(keyword);
                    }
                }
            }
            self.snippets.insert(id.clone(), snippets);
            self.keywords.insert(id.clone(), keywords);
            let read = self.extensions.iter().flat_map(|extension| extension.languages_read_by(id));
            let read = read.filter_map(|other| Some(Language::new(registry.language(&other)?.static_id)));
            self.languages_read.insert(id.clone(), read.collect());
        }
    }
}

fn store() -> &'static RwLock<Providers> {
    static PROVIDERS: OnceLock<RwLock<Providers>> = OnceLock::new();
    PROVIDERS.get_or_init(|| {
        #[allow(unused_mut)]
        let mut installed = Providers::default();
        // Same arrangement `grammars::store` makes for this crate's own
        // tests: the shipped extensions are installed for them here, so a
        // test about run markers is not also a test about installation.
        #[cfg(test)]
        installed.add(&fg_languages::builtin_registry());
        RwLock::new(installed)
    })
}

/// Every installed extension and what they registered.
pub(crate) fn providers() -> RwLockReadGuard<'static, Providers> {
    store().read().expect("extension providers lock")
}

/// Adds `registry`'s extensions to the ones this crate asks. Keeps
/// whichever handle was installed first for an extension id, the rule
/// `grammars::install` follows next door: the two are installed side by
/// side, and opposite rules would let a second registry (another app in the
/// same test process) leave grammars from one and run markers from another.
pub fn install(registry: &Registry) {
    store().write().expect("extension providers lock").add(registry);
}
