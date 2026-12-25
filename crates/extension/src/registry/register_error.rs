//! Why an extension is refused.

use crate::{Capability, LanguageId};

/// Why a registration was refused.
///
/// Every variant names the offending extension, because the whole point of
/// a registry is that the thing at fault is no longer necessarily this
/// codebase — "a grammar failed to load" is unactionable, "extension
/// `spring` declared a grammar for unregistered language `scala`" is not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegisterError {
    /// Built against an API this binary does not speak.
    IncompatibleSchema {
        extension_id: String,
        found: u32,
        /// The oldest version this build still loads.
        oldest: u32,
        /// The newest, and the one new extensions declare.
        expected: u32,
    },
    /// A contribution needs a capability the extension did not declare.
    UndeclaredCapability {
        extension_id: String,
        capability: Capability,
        needed_by: &'static str,
    },
    /// Two extensions claim the same extension id.
    DuplicateExtension { extension_id: String },
    /// Two extensions claim the same language id.
    DuplicateLanguage {
        language_id: LanguageId,
        extension_id: String,
        already_owned_by: String,
    },
    /// A grammar or language server names a language nobody registered.
    /// Not necessarily the contributor's fault — the language may live in
    /// an extension that is absent or disabled — so the message has to
    /// name both sides.
    UnknownLanguage {
        language_id: LanguageId,
        extension_id: String,
    },
    /// A file extension another language already claims. Detection is by
    /// extension, so only one language can answer for it; letting the second
    /// claim silently replace the first made which language a `.xml` file is
    /// depend on registration order.
    DuplicateFileExtension {
        file_extension: String,
        language_id: LanguageId,
        extension_id: String,
        already_claimed_by: LanguageId,
    },
    /// Two grammars for one language. Unlike language servers, of which a
    /// language may legitimately have several, a language parses with
    /// exactly one grammar.
    DuplicateGrammar {
        language_id: LanguageId,
        extension_id: String,
    },
    /// Two language servers claim the same server id.
    DuplicateLanguageServer {
        server_id: String,
        extension_id: String,
    },
    /// Two extensions claim the same build tool id.
    DuplicateBuildTool {
        tool_id: String,
        extension_id: String,
    },
    /// Two extensions claim the same analyzer id.
    DuplicateAnalyzer {
        analyzer_id: String,
        extension_id: String,
    },
    /// Two extensions claim the same profiler id.
    DuplicateProfiler {
        profiler_id: String,
        extension_id: String,
    },
    /// Two extensions claim the same runtime id.
    DuplicateRuntime {
        runtime_id: String,
        extension_id: String,
    },
    /// Two extensions claim the same save action id, which is also the key
    /// its setting is stored under.
    DuplicateSaveAction {
        action_id: String,
        extension_id: String,
    },
    /// Two extensions claim the same project setting id, which is also the
    /// key its value is stored under.
    DuplicateProjectSetting {
        setting_id: String,
        extension_id: String,
    },
    /// A scaffold names a build tool nobody registered. Like
    /// `UnknownLanguage`, not necessarily the contributor's fault — the tool
    /// may live in an extension that is absent — so both sides are named.
    UnknownBuildTool {
        tool_id: String,
        extension_id: String,
    },
    /// Two scaffolds for one build tool/language/template. A wizard can only
    /// offer each once, so a second contributor would never be asked.
    DuplicateScaffold {
        tool_id: String,
        language_id: LanguageId,
        template_id: String,
        extension_id: String,
    },
}

impl std::fmt::Display for RegisterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::IncompatibleSchema {
                extension_id,
                found,
                oldest,
                expected,
            } => write!(
                f,
                "extension {extension_id} declares schema version {found}, but this build speaks {oldest} to {expected}"
            ),
            Self::UndeclaredCapability {
                extension_id,
                capability,
                needed_by,
            } => write!(
                f,
                "extension {extension_id} contributes {needed_by} but does not declare the {capability} capability"
            ),
            Self::DuplicateExtension { extension_id } => {
                write!(f, "extension {extension_id} is already registered")
            }
            Self::DuplicateLanguage {
                language_id,
                extension_id,
                already_owned_by,
            } => write!(
                f,
                "extension {extension_id} declares language {language_id}, already contributed by {already_owned_by}"
            ),
            Self::UnknownLanguage {
                language_id,
                extension_id,
            } => write!(
                f,
                "extension {extension_id} refers to language {language_id}, which no registered extension contributes"
            ),
            Self::DuplicateFileExtension {
                file_extension,
                language_id,
                extension_id,
                already_claimed_by,
            } => write!(
                f,
                "extension {extension_id} claims .{file_extension} for language {language_id}, already claimed by {already_claimed_by}"
            ),
            Self::DuplicateGrammar {
                language_id,
                extension_id,
            } => write!(
                f,
                "extension {extension_id} declares a second grammar for language {language_id}"
            ),
            Self::DuplicateLanguageServer {
                server_id,
                extension_id,
            } => write!(
                f,
                "extension {extension_id} declares language server {server_id}, which is already registered"
            ),
            Self::DuplicateBuildTool { tool_id, extension_id } => write!(
                f,
                "extension {extension_id} declares build tool {tool_id}, which is already registered"
            ),
            Self::DuplicateProfiler { profiler_id, extension_id } => write!(
                f,
                "extension {extension_id} declares profiler {profiler_id}, which is already registered"
            ),
            Self::DuplicateAnalyzer { analyzer_id, extension_id } => write!(
                f,
                "extension {extension_id} declares analyzer {analyzer_id}, which is already registered"
            ),
            Self::DuplicateRuntime { runtime_id, extension_id } => write!(
                f,
                "extension {extension_id} declares runtime {runtime_id}, which is already registered"
            ),
            Self::DuplicateSaveAction { action_id, extension_id } => write!(
                f,
                "extension {extension_id} declares save action {action_id}, which is already registered"
            ),
            Self::DuplicateProjectSetting { setting_id, extension_id } => write!(
                f,
                "extension {extension_id} declares project setting {setting_id}, which is already registered"
            ),
            Self::UnknownBuildTool { tool_id, extension_id } => write!(
                f,
                "extension {extension_id} scaffolds for build tool {tool_id}, which no registered extension contributes"
            ),
            Self::DuplicateScaffold {
                tool_id,
                language_id,
                template_id,
                extension_id,
            } => write!(
                f,
                "extension {extension_id} declares a scaffold for {tool_id}/{language_id}{}, which is already registered",
                if template_id.is_empty() { String::new() } else { format!(" ({template_id})") }
            ),
        }
    }
}

impl std::error::Error for RegisterError {}
