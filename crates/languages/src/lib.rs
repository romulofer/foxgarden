//! Which extensions this build ships with, and the one place that knows
//! it (`PLAN.md` Track 24 Phases 2 and 3).
//!
//! Ten extensions, and they no longer sit side by side in this file: the
//! JVM half is `foxgarden-spring`, a separate project under
//! `../spring-foxgarden` that reaches the editor only through
//! `fg-extension`, `foxgarden-kmp` (`../kmp-foxgarden`) adds Kotlin
//! Multiplatform on top, `foxgarden-python` (`../python-foxgarden`) brings
//! Python, `foxgarden-ts` (`../ts-foxgarden`) brings JavaScript, TypeScript,
//! HTML and CSS, `foxgarden-svelte` (`../svelte-foxgarden`) brings Svelte,
//! `foxgarden-lua` (`../lua-foxgarden`) brings Lua, `foxgarden-love2d`
//! (`../love2d-foxgarden`) adds LÖVE on top of it, `markdown.rs` has Markdown, and `file-types` below is general file-type support
//! with nothing to do with the JVM. That split is the whole point of the
//! track — a YAML file is not a JVM concept, and someone running this
//! editor on a project with no JVM in it should still get YAML.
//!
//! Each language brings its own grammar and highlight query now (Phase 3):
//! `crates/syntax` no longer links a single grammar crate, so the answer to
//! "which languages can this editor parse" lives here and in the extension
//! rather than in a `match` in the middle of the editor.

use fg_extension::{
    CommentTokens, Contributions, Extension, ExtensionInfo, FileIcon, ExtensionManifest, FilenamePattern, GrammarContribution, GrammarSource,
    LanguageContribution, NodeKinds, RegisterError, Registry, ScriptInterpreters, CURRENT_SCHEMA_VERSION,
};

pub use foxgarden_kmp::KmpExtension;
pub use foxgarden_love2d::Love2dExtension;
pub use foxgarden_lua::LuaExtension;
pub use foxgarden_python::PythonExtension;
pub use foxgarden_svelte::SvelteExtension;
pub use foxgarden_ts::{JsonExtension, ShellExtension, TsExtension};
pub use foxgarden_spring::SpringExtension;

mod index;
mod installed;
mod manage;
mod markdown;
mod process;
pub use index::{IndexedExtension, install_indexed, read_index};
pub use installed::{InstalledExtension, LoadError, MANIFEST_FILE};
pub use markdown::MarkdownExtension;
pub use manage::{install_from, uninstall, ManageError};

fn language(id: &str, display_name: &str, extensions: &[&str], comments: CommentTokens) -> LanguageContribution {
    LanguageContribution {
        id: id.to_string(),
        display_name: display_name.to_string(),
        file_extensions: extensions.iter().map(|e| (*e).to_string()).collect(),
        filename_patterns: Vec::new(),
        comments,
    }
}

/// Glyphs are Nerd Fonts codepoints, drawn from the symbols font the app embeds.
fn file_icon(language_id: &str, glyph: char) -> FileIcon {
    FileIcon {
        language_id: language_id.to_string(),
        glyph,
    }
}

/// `scopes` are pinned by sticky scroll, `foldable` collapse; both empty
/// (properties, Dockerfile) leaves those features off for the format.
fn grammar(
    language_id: &str,
    source: GrammarSource,
    highlight_query: &str,
    scopes: &[&str],
    foldable: &[&str],
) -> GrammarContribution {
    let names = |kinds: &[&str]| kinds.iter().map(|k| (*k).to_string()).collect();
    GrammarContribution {
        language_id: language_id.to_string(),
        source,
        highlight_query: Some(highlight_query.to_string()),
        node_kinds: NodeKinds { scopes: names(scopes), foldable: names(foldable), import: None },
    }
}

/// JSON's own highlight query (`queries/highlights_json.scm`), shared by
/// plain JSON and JSON with comments: one grammar parses both.
const JSON_HIGHLIGHTS: &str = include_str!("../queries/highlights_json.scm");

/// A JSON member whose value spans lines is pinned by its key line; the
/// object or array after the key is what folds.
const JSON_SCOPES: &[&str] = &["pair"];
const JSON_FOLDABLE: &[&str] = &["object", "array"];

/// A YAML key or list item is both: its header line stays visible while its
/// nested lines scroll or fold. Flow collections (`{a: 1}`, `[1, 2]`) fold
/// when written over several lines.
const YAML_SCOPES: &[&str] = &["block_mapping_pair", "block_sequence_item"];
const YAML_FOLDABLE: &[&str] = &["block_mapping_pair", "block_sequence_item", "flow_mapping", "flow_sequence"];

/// A `[table]` or `[[array]]` header owns the pairs under it, so it is both
/// pinned and folded; multi-line arrays and inline tables fold too.
const TOML_SCOPES: &[&str] = &["table", "table_array_element"];
const TOML_FOLDABLE: &[&str] = &["table", "table_array_element", "array", "inline_table"];

/// Functions, compound statements and heredocs fold; nothing is pinned.
const SHELL_FOLDABLE: &[&str] = &[
    "function_definition",
    "if_statement",
    "for_statement",
    "c_style_for_statement",
    "while_statement",
    "case_statement",
    "heredoc_body",
];

/// The `.json` files that may hold comments, by what their names start with.
const JSON_WITH_COMMENTS: &[&str] =
    &["tsconfig", "jsconfig", ".eslintrc", ".babelrc", "babel.config", "devcontainer", ".devcontainer", "typedoc"];

const XML_SCOPES: &[&str] = &["element"];
const XML_FOLDABLE: &[&str] = &["element", "Comment", "CDSect"];

/// Config and markup formats the editor opens but has no language tooling
/// for.
pub struct FileTypesExtension;

impl Extension for FileTypesExtension {
    fn manifest(&self) -> ExtensionManifest {
        ExtensionManifest {
            id: "file-types".to_string(),
            name: "Common file types".to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            schema_version: CURRENT_SCHEMA_VERSION,
        }
    }

    fn blocks_are_indented(&self, language_id: &str) -> bool {
        language_id == "yaml"
    }

    fn contributions(&self) -> Contributions {
        Contributions {
            languages: vec![
                language("properties", "Properties", &["properties"], CommentTokens::line("#")),
                language("yaml", "YAML", &["yml", "yaml"], CommentTokens::line("#")),
                // Maven poms, Android layouts and Spring contexts are XML
                // under their own extensions.
                language("xml", "XML", &["xml", "xsd", "xsl", "xslt", "svg", "pom"], CommentTokens::block("<!--", "-->")),
                // Plain JSON has no comments, so Ctrl+/ leaves it alone; the
                // files whose own programs read them with comments get `//`,
                // whatever their extension.
                language("json", "JSON", &["json", "webmanifest"], CommentTokens::default()),
                LanguageContribution {
                    filename_patterns: JSON_WITH_COMMENTS
                        .iter()
                        .map(|stem| FilenamePattern::Named { stem: stem.to_string(), extension: "json".to_string() })
                        .chain([FilenamePattern::InFolder { folder: ".vscode".to_string(), extension: "json".to_string() }])
                        .collect(),
                    ..language("jsonc", "JSON with Comments", &["jsonc"], CommentTokens::c_style())
                },
                // `Cargo.lock` and `poetry.lock` are TOML too, but `.lock`
                // is not always TOML (`yarn.lock`), so they stay unrecognized.
                language("toml", "TOML", &["toml"], CommentTokens::line("#")),
                LanguageContribution {
                    // A Dockerfile is the one shipped language that cannot
                    // be recognized by extension: the canonical spelling
                    // has none at all. Real projects also write it with a
                    // stage name on either side (`Dockerfile.dev`,
                    // `dev.Dockerfile`), so both affix orders are matched
                    // rather than picking one convention and being wrong
                    // about half the repositories in the world.
                    filename_patterns: vec![FilenamePattern::StemWithAffix {
                        stem: "Dockerfile".to_string(),
                    }],
                    ..language("dockerfile", "Dockerfile", &["dockerfile"], CommentTokens::line("#"))
                },
                LanguageContribution {
                    // `.env` files are shell assignments (`KEY=value`,
                    // `export KEY="..."`), read by the same grammar, as Zed
                    // does. `.env` has no extension to key off and its
                    // variants put the stage after it (`.env.local`,
                    // `.env.production`); the shells' own dotfiles likewise
                    // have only a name.
                    filename_patterns: [".bashrc", ".bash_profile", ".bash_aliases", ".bash_logout", ".profile", ".zshrc", ".zshenv", ".zprofile", ".envrc"]
                        .into_iter()
                        .map(|name| FilenamePattern::Exact { stem: name.to_string() })
                        .chain([FilenamePattern::StemWithAffix { stem: ".env".to_string() }])
                        .collect(),
                    ..language("shellscript", "Shell Script", &["sh", "bash", "zsh", "ksh", "env"], CommentTokens::line("#"))
                },
            ],
            grammars: vec![
                // Three of these queries ship inside their own grammar
                // crate, so they travel with the grammar they were written
                // against automatically. Dockerfile's, JSON's and TOML's are
                // this repository's own (`queries/highlights_*.scm`) — see
                // their headers for what they do differently.
                grammar(
                    "properties",
                    GrammarSource::Builtin(tree_sitter_properties::LANGUAGE),
                    tree_sitter_properties::HIGHLIGHTS_QUERY,
                    &[],
                    &[],
                ),
                grammar(
                    "yaml",
                    GrammarSource::Builtin(tree_sitter_yaml::LANGUAGE),
                    tree_sitter_yaml::HIGHLIGHTS_QUERY,
                    YAML_SCOPES,
                    YAML_FOLDABLE,
                ),
                grammar(
                    "xml",
                    GrammarSource::Builtin(tree_sitter_xml::LANGUAGE_XML),
                    tree_sitter_xml::XML_HIGHLIGHT_QUERY,
                    XML_SCOPES,
                    XML_FOLDABLE,
                ),
                grammar("json", GrammarSource::Builtin(tree_sitter_json::LANGUAGE), JSON_HIGHLIGHTS, JSON_SCOPES, JSON_FOLDABLE),
                grammar("jsonc", GrammarSource::Builtin(tree_sitter_json::LANGUAGE), JSON_HIGHLIGHTS, JSON_SCOPES, JSON_FOLDABLE),
                grammar(
                    "toml",
                    GrammarSource::Builtin(tree_sitter_toml_ng::LANGUAGE),
                    include_str!("../queries/highlights_toml.scm"),
                    TOML_SCOPES,
                    TOML_FOLDABLE,
                ),
                grammar(
                    "shellscript",
                    GrammarSource::Builtin(tree_sitter_bash::LANGUAGE),
                    include_str!("../queries/highlights_bash.scm"),
                    &[],
                    SHELL_FOLDABLE,
                ),
                grammar(
                    "dockerfile",
                    GrammarSource::Builtin(tree_sitter_containerfile::LANGUAGE),
                    include_str!("../queries/highlights_dockerfile.scm"),
                    &[],
                    &[],
                ),
            ],
            script_interpreters: vec![ScriptInterpreters::new("shellscript", &["sh", "bash", "zsh", "ksh", "mksh", "dash", "ash"])],
            file_icons: vec![
                file_icon("properties", '\u{f013}'),
                file_icon("yaml", '\u{f0219}'),
                file_icon("xml", '\u{e619}'),
                file_icon("json", '\u{f0626}'),
                file_icon("jsonc", '\u{f0626}'),
                file_icon("toml", '\u{e6b2}'),
                file_icon("dockerfile", '\u{f308}'),
                file_icon("shellscript", '\u{f489}'),
            ],
            ..Default::default()
        }
    }
}

/// Every extension this build ships with, in registration order. The
/// multiplatform one scaffolds on the JVM extension's Gradle and Kotlin, and
/// LÖVE's on the Lua extension's language, so each drops its template when that
/// one is among `disabled`.
fn shipped(disabled: &[String]) -> Vec<Box<dyn Extension>> {
    let is_disabled = |extension: &str| disabled.iter().any(|id| id == extension);
    let kmp = if is_disabled("spring") { KmpExtension::without_scaffold() } else { KmpExtension::new() };
    let love2d = if is_disabled("lua") { Love2dExtension::without_scaffold() } else { Love2dExtension::new() };
    let extensions: Vec<Box<dyn Extension>> = vec![
        Box::new(SpringExtension),
        Box::new(kmp),
        Box::new(PythonExtension),
        Box::new(TsExtension),
        Box::new(SvelteExtension),
        Box::new(LuaExtension),
        Box::new(love2d),
        Box::new(FileTypesExtension),
        Box::new(MarkdownExtension),
    ];
    extensions
        .into_iter()
        // Their languages are the ones registered just before them.
        .chain((!is_disabled("file-types")).then(|| Box::new(JsonExtension) as Box<dyn Extension>))
        .chain((!is_disabled("file-types")).then(|| Box::new(ShellExtension) as Box<dyn Extension>))
        .collect()
}

/// What each shipped extension brings, whether or not it is enabled: the
/// extension manager lists these.
pub fn shipped_extensions() -> Vec<ExtensionInfo> {
    shipped(&[]).iter().map(|e| ExtensionInfo::of(e.as_ref())).collect()
}

/// Registers everything this build ships with, except the extensions whose
/// id is in `disabled`.
///
/// Returns the first refusal rather than panicking: this is the exact call
/// a host will one day make over extensions it did not write, and a
/// registration path that aborts the process on a bad contribution is not
/// one that can ever be pointed at somebody else's extension.
pub fn register_builtins(registry: &mut Registry, disabled: &[String]) -> Result<(), RegisterError> {
    for extension in shipped(disabled) {
        if !disabled.contains(&extension.manifest().id) {
            registry.register(extension)?;
        }
    }
    Ok(())
}

/// Registers the extensions installed under `root` (see [`installed`]), after
/// the built-in ones so a clash is the installed extension's to lose. One that
/// cannot be loaded or registered is skipped and reported, never fatal: it is
/// somebody else's file. Returns a problem per skipped extension, naming its
/// directory so the extension manager can show it beside that extension.
pub fn register_installed(registry: &mut Registry, root: &std::path::Path, disabled: &[String]) -> Vec<LoadError> {
    let mut problems = Vec::new();
    for (dir, outcome) in installed::load_each(root) {
        match outcome {
            Ok(extension) => {
                if disabled.contains(&extension.manifest().id) {
                    continue;
                }
                if let Err(error) = registry.register(Box::new(extension)) {
                    problems.push(LoadError { dir, message: error.to_string() });
                }
            }
            Err(error) => problems.push(error),
        }
    }
    problems
}

/// One directory under the installed-extensions root, for the extension
/// manager: what the extension brings, or why its manifest could not be read.
#[derive(Debug, Clone)]
pub struct InstalledEntry {
    pub dir: std::path::PathBuf,
    pub info: Result<ExtensionInfo, String>,
}

/// Every extension directory under `root`, loadable or not, in name order.
pub fn installed_extensions(root: &std::path::Path) -> Vec<InstalledEntry> {
    installed::load_each(root)
        .into_iter()
        .map(|(dir, outcome)| InstalledEntry {
            dir,
            info: outcome.map(|extension| ExtensionInfo::of(&extension)).map_err(|error| error.message),
        })
        .collect()
}

/// A registry with exactly this build's own languages in it.
///
/// Holds the *declarations* only. Making the editor able to parse with the
/// grammars they declare is a second step (`syntax::install_grammars`),
/// kept separate because this crate deliberately does not depend on the
/// editor's tree-sitter machinery — an extension describes a grammar, it
/// does not load one.
pub fn builtin_registry() -> Registry {
    builtin_registry_without(&[])
}

/// [`builtin_registry`] minus the extensions the user switched off.
pub fn builtin_registry_without(disabled: &[String]) -> Registry {
    let mut registry = Registry::new();
    register_builtins(&mut registry, disabled).expect("this build's own extensions must not conflict");
    registry
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod lib_test;
