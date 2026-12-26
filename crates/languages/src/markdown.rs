//! Markdown: its two grammars (blocks, and what is inside a paragraph), the code
//! of a fence in its own language, and `marksman`, the language server that knows
//! the links and headings of the project's files.

use fg_extension::{
    ArchiveKind, CURRENT_SCHEMA_VERSION, Capability, CommentTokens, CompletionSite, Contributions, Extension, ExtensionManifest,
    GrammarSource, InjectionContribution, InstallMethod, LanguageServerContribution, LatestVersionSource, ServerInstall,
};

use crate::{file_icon, grammar, language};

pub const MARKDOWN: &str = "markdown";
/// The language of a paragraph's text, which no file is in.
const INLINE: &str = "markdown_inline";
const SERVER: &str = "marksman";
const VERSION: &str = "2026-12-18";

/// The text of a heading is left out, or it would lose the heading's color.
const INJECTIONS: &str = r#"
((paragraph (inline) @injection.content)
 (#set! injection.language "markdown_inline"))

((pipe_table_row (pipe_table_cell) @injection.content)
 (#set! injection.language "markdown_inline"))

(fenced_code_block
  (info_string (language) @injection.language)
  (code_fence_content) @injection.content)

((html_block) @injection.content
 (#set! injection.language "html"))

((minus_metadata) @injection.content
 (#set! injection.language "yaml"))

((plus_metadata) @injection.content
 (#set! injection.language "toml"))
"#;

pub struct MarkdownExtension;

impl Extension for MarkdownExtension {
    fn manifest(&self) -> ExtensionManifest {
        ExtensionManifest {
            id: MARKDOWN.to_string(),
            name: "Markdown".to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            schema_version: CURRENT_SCHEMA_VERSION,
        }
    }

    fn capabilities(&self) -> Vec<Capability> {
        vec![Capability::ProcessExec, Capability::DownloadFile]
    }

    fn contributions(&self) -> Contributions {
        Contributions {
            languages: vec![
                language(MARKDOWN, "Markdown", &["md", "markdown", "mdown", "mkd"], CommentTokens::block("<!--", "-->")),
                language(INLINE, "Markdown", &[], CommentTokens::default()),
            ],
            grammars: vec![
                grammar(
                    MARKDOWN,
                    GrammarSource::Builtin(tree_sitter_md::LANGUAGE),
                    include_str!("../queries/highlights_markdown.scm"),
                    &["section"],
                    &["section", "fenced_code_block", "list_item"],
                ),
                grammar(
                    INLINE,
                    GrammarSource::Builtin(tree_sitter_md::INLINE_LANGUAGE),
                    include_str!("../queries/highlights_markdown_inline.scm"),
                    &[],
                    &[],
                ),
            ],
            injections: vec![InjectionContribution { language_id: MARKDOWN.to_string(), query: INJECTIONS.to_string() }],
            language_servers: vec![server()],
            file_icons: vec![file_icon(MARKDOWN, '\u{f48a}')],
            ..Default::default()
        }
    }

    /// Every project has some, and it is colored and folded without.
    fn is_server_optional(&self, _server_id: &str) -> bool {
        true
    }

    /// Prose has no names to complete: only what the server knows is listed, the
    /// files and headings a link may lead to.
    fn completion_site(&self, language_id: &str, _tree: &tree_sitter::Tree, source: &str, byte: usize) -> Option<CompletionSite> {
        let before = source.get(..byte).filter(|_| language_id == MARKDOWN)?;
        let word_start = before.rfind(|c: char| c.is_whitespace() || matches!(c, '[' | '(' | '#')).map_or(0, |at| {
            at + before[at..].chars().next().map_or(0, char::len_utf8)
        });
        Some(CompletionSite { word_start, server_only: true })
    }
}

fn server() -> LanguageServerContribution {
    LanguageServerContribution {
        id: SERVER.to_string(),
        display_name: "Markdown Language Server (marksman)".to_string(),
        language_ids: vec![MARKDOWN.to_string()],
        binary_name: SERVER.to_string(),
        args: vec!["server".to_string()],
        initialization_options: None,
        install: platform_asset().map(|(asset, sha256)| install(asset, sha256)),
        virtual_documents: None,
        host_runtime: None,
    }
}

/// The release for this platform and its SHA-256. `None` where there is none.
fn platform_asset() -> Option<(&'static str, &'static str)> {
    let linux = |env: &str, arch: &str| cfg!(target_os = "linux") && env_is(env) && std::env::consts::ARCH == arch;
    if linux("gnu", "x86_64") {
        Some(("marksman-linux-x64", "17fefa47545f798cea8b92fe28a4a1e12c9bde016035c0f040a9cca363ca2f84"))
    } else if linux("gnu", "aarch64") {
        Some(("marksman-linux-arm64", "63ee15f8e766cdc1dc9546a15755077af7adf02b46777eb3b579e9ad1b79e7d0"))
    } else if linux("musl", "x86_64") {
        Some(("marksman-linux-musl-x64", "b37a73a734dbb9617d4e414c0b700ead3705a3509fe06a2a8399dba6de6ac4d1"))
    } else if linux("musl", "aarch64") {
        Some(("marksman-linux-musl-arm64", "e0a4a647cbd36936298c709dbd688a71630fe3ca97d6adc5bd0d2bf900f524e5"))
    } else if cfg!(target_os = "macos") {
        Some(("marksman-macos", "d4ac666180fa1489ac2a9018e0a767cea07805c0ffcb45890477abb4db66b7ab"))
    } else if cfg!(all(windows, target_arch = "x86_64")) {
        Some(("marksman.exe", "549108489d30436c98e8a565707d8eea339375ad72b54109209b1d3e19398ae1"))
    } else {
        None
    }
}

fn env_is(env: &str) -> bool {
    (env == "gnu" && cfg!(target_env = "gnu")) || (env == "musl" && cfg!(target_env = "musl"))
}

fn install(asset: &str, sha256: &str) -> ServerInstall {
    ServerInstall {
        version: VERSION.to_string(),
        method: InstallMethod::Archive {
            download_url: format!("https://github.com/artempyanykh/marksman/releases/download/{VERSION}/{asset}"),
            sha256: sha256.to_string(),
            kind: ArchiveKind::Program,
            companions: Vec::new(),
        },
        launcher: vec![if cfg!(windows) { "marksman.exe" } else { SERVER }.to_string()],
        github_repo: "artempyanykh/marksman".to_string(),
        latest_version_source: LatestVersionSource::Releases,
        note: "Downloads the server's own release (about 22 MB), checked against a pinned checksum. It needs nothing \
               else to run."
            .to_string(),
    }
}

#[cfg(test)]
#[path = "markdown_test.rs"]
mod markdown_test;
