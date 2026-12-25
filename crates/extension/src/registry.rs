use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use crate::{
    AnalyzerContribution, AnalyzerHandle, ProfilerContribution, ProfilerHandle, BuildToolContribution, DebugAdapterContribution, DebugAttach, RuntimeContribution, RuntimeHandle, BuildToolHandle, Contributions, Extension,
    ExtensionHandle, ExtensionManifest,
    GrammarContribution, InstalledRuntime, LanguageId, LanguageIndex, LanguageServerContribution, ProjectRelease,
    RegisteredLanguage, ResolvedServerStart, ScaffoldContribution, ScaffoldSpec, ServerInstallHandle, ServerStartContext,
    Capability, CURRENT_SCHEMA_VERSION, OLDEST_SUPPORTED_SCHEMA_VERSION,
};

fn check_capabilities(
    manifest: &ExtensionManifest,
    contributions: &Contributions,
    declared: &[Capability],
) -> Result<(), RegisterError> {
    match crate::required_capabilities(contributions).into_iter().find(|(c, _)| !declared.contains(c)) {
        Some((capability, needed_by)) => Err(RegisterError::UndeclaredCapability {
            extension_id: manifest.id.clone(),
            capability,
            needed_by,
        }),
        None => Ok(()),
    }
}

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

/// `id` as a `&'static str`, leaked once per distinct id for the life of the
/// process. Leaking is the bargain `RegisteredLanguage::static_id` and
/// `BuildToolHandle::id` make (nothing registered is ever unregistered), but
/// leaking per *registration* grew without bound wherever registries are
/// built repeatedly — every test that builds the shipped registry.
fn intern(id: &str) -> &'static str {
    static INTERNED: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<&'static str>>> =
        std::sync::OnceLock::new();
    let mut interned = INTERNED.get_or_init(Default::default).lock().expect("interned ids lock");
    if let Some(existing) = interned.get(id) {
        return existing;
    }
    let leaked: &'static str = Box::leak(id.to_string().into_boxed_str());
    interned.insert(leaked);
    leaked
}

/// Everything every registered extension contributes, and the lookups the
/// core does against it.
///
/// Registration is all-or-nothing per extension: `register` validates the
/// whole contribution set and returns `Err` without having changed
/// anything, so a rejected extension never leaves half its languages
/// visible. That is deliberately stricter than it needs to be for Phase A
/// — where the only extension is one we ship and control — because the
/// failure it prevents (an extension that is partly live) is exactly the
/// kind that becomes untraceable once extensions come from elsewhere.
#[derive(Default)]
pub struct Registry {
    /// Stored in registration order so index lookups for `server_extension`
    /// remain valid after further registrations.
    /// `Arc`, not `Box`: a [`BuildToolHandle`] handed to a build that
    /// streams output for minutes has to keep the owning extension alive
    /// without borrowing the registry for that whole time.
    extensions: Vec<Arc<dyn Extension>>,
    /// Manifests in the same order as `extensions`, kept separately so
    /// `extensions()` can return a slice without borrowing from temporaries.
    manifests: Vec<ExtensionManifest>,
    /// Maps each registered server id to the index of the extension that
    /// owns it in `extensions`, for fast dynamic dispatch.
    server_extension: HashMap<String, usize>,
    languages: HashMap<LanguageId, RegisteredLanguage>,
    /// Language ids in registration order, so iterating every language is
    /// the same order on every run (the map's own order is randomized).
    language_order: Vec<LanguageId>,
    language_servers: Vec<LanguageServerContribution>,
    /// Registration order, which is also detection order: the first
    /// registered tool whose marker file exists wins. A `Vec` rather than a
    /// map because order is the semantics here, not an implementation
    /// detail. The `usize` indexes `extensions`.
    build_tools: Vec<(BuildToolContribution, &'static str, usize)>,
    /// Analyzers in registration order — the order the UI lists them in —
    /// with the index of the extension that runs each.
    analyzers: Vec<(AnalyzerContribution, usize)>,
    profilers: Vec<(ProfilerContribution, usize)>,
    /// Runtime kinds in registration order, with the index of the extension
    /// that recognizes their installs.
    runtimes: Vec<(RuntimeContribution, usize)>,
    /// Scaffold targets with the index of the extension that generates them.
    scaffolds: Vec<(ScaffoldContribution, usize)>,
    /// Languages at least one extension finds HTTP routes in, each once.
    http_route_languages: Vec<LanguageId>,
    type_library_languages: Vec<LanguageId>,
    type_library_files: Vec<String>,
    free_member_languages: Vec<LanguageId>,
    declared_type_languages: Vec<LanguageId>,
    /// Debug adapters with the index of the extension that owns each; a
    /// language is listed once, the first registration winning.
    debug_adapters: Vec<(DebugAdapterContribution, usize)>,
    /// Source-root directory names from every extension, each once.
    source_root_dir_names: Vec<String>,
    /// Icon glyph per language; the first registration wins.
    file_icons: HashMap<LanguageId, char>,
    /// Injection query per language; the first registration wins.
    injections: HashMap<LanguageId, String>,
    /// Client-applied workspace-edit command names, each once.
    workspace_edit_commands: Vec<String>,
    /// Save actions in registration order, the order Settings lists them in.
    save_actions: Vec<crate::SaveActionContribution>,
    /// Project settings in registration order, the order the dialog lists
    /// them in.
    project_settings: Vec<crate::ProjectSettingContribution>,
    index: LanguageIndex,
}

impl std::fmt::Debug for Registry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Registry")
            .field("extensions", &self.manifests.iter().map(|m| &m.id).collect::<Vec<_>>())
            .field("languages", &self.languages.keys().collect::<Vec<_>>())
            .field("language_servers", &self.language_servers.iter().map(|s| &s.id).collect::<Vec<_>>())
            .field("build_tools", &self.build_tools.iter().map(|(t, ..)| &t.id).collect::<Vec<_>>())
            .finish()
    }
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Validates and registers everything `extension` contributes.
    ///
    /// On `Err` the registry is untouched — the extension is dropped.
    pub fn register(&mut self, extension: Box<dyn Extension>) -> Result<(), RegisterError> {
        let manifest = extension.manifest();
        let contributions = extension.contributions();
        check_capabilities(&manifest, &contributions, &extension.capabilities())?;
        self.validate(&manifest, &contributions)?;
        let idx = self.extensions.len();
        for server in &contributions.language_servers {
            self.server_extension.insert(server.id.clone(), idx);
        }
        self.commit(manifest, contributions, idx);
        self.extensions.push(Arc::from(extension));
        Ok(())
    }

    /// Every check, run before anything is written, so that `commit` below
    /// cannot fail partway and leave the registry inconsistent.
    fn validate(
        &self,
        manifest: &ExtensionManifest,
        contributions: &Contributions,
    ) -> Result<(), RegisterError> {
        if !(OLDEST_SUPPORTED_SCHEMA_VERSION..=CURRENT_SCHEMA_VERSION).contains(&manifest.schema_version) {
            return Err(RegisterError::IncompatibleSchema {
                extension_id: manifest.id.clone(),
                found: manifest.schema_version,
                oldest: OLDEST_SUPPORTED_SCHEMA_VERSION,
                expected: CURRENT_SCHEMA_VERSION,
            });
        }
        if self.manifests.iter().any(|e| e.id == manifest.id) {
            return Err(RegisterError::DuplicateExtension {
                extension_id: manifest.id.clone(),
            });
        }

        // Languages this call is adding, checked against both what is
        // already registered and the rest of this same contribution set —
        // an extension declaring one language twice is as broken as two
        // extensions colliding, and only the second is caught by the map.
        let mut incoming: Vec<&LanguageId> = Vec::new();
        for language in &contributions.languages {
            if let Some(existing) = self.languages.get(&language.id) {
                return Err(RegisterError::DuplicateLanguage {
                    language_id: language.id.clone(),
                    extension_id: manifest.id.clone(),
                    already_owned_by: existing.extension_id.clone(),
                });
            }
            if incoming.contains(&&language.id) {
                return Err(RegisterError::DuplicateLanguage {
                    language_id: language.id.clone(),
                    extension_id: manifest.id.clone(),
                    already_owned_by: manifest.id.clone(),
                });
            }
            incoming.push(&language.id);
        }

        let mut extensions_seen: Vec<(String, &LanguageId)> = Vec::new();
        for language in &contributions.languages {
            for file_extension in &language.file_extensions {
                let key = file_extension.to_lowercase();
                let claimed = self
                    .index
                    .by_extension(&key)
                    .or_else(|| extensions_seen.iter().find(|(seen, _)| *seen == key).map(|(_, id)| *id));
                if let Some(owner) = claimed {
                    return Err(RegisterError::DuplicateFileExtension {
                        file_extension: key,
                        language_id: language.id.clone(),
                        extension_id: manifest.id.clone(),
                        already_claimed_by: owner.clone(),
                    });
                }
                extensions_seen.push((key, &language.id));
            }
        }

        let known = |id: &LanguageId| self.languages.contains_key(id) || incoming.contains(&id);

        let mut grammars_seen: Vec<&LanguageId> = Vec::new();
        for grammar in &contributions.grammars {
            if !known(&grammar.language_id) {
                return Err(RegisterError::UnknownLanguage {
                    language_id: grammar.language_id.clone(),
                    extension_id: manifest.id.clone(),
                });
            }
            let already_registered = self
                .languages
                .get(&grammar.language_id)
                .is_some_and(|l| l.grammar.is_some());
            if already_registered || grammars_seen.contains(&&grammar.language_id) {
                return Err(RegisterError::DuplicateGrammar {
                    language_id: grammar.language_id.clone(),
                    extension_id: manifest.id.clone(),
                });
            }
            grammars_seen.push(&grammar.language_id);
        }

        let mut servers_seen: Vec<&str> = Vec::new();
        for server in &contributions.language_servers {
            for language_id in &server.language_ids {
                if !known(language_id) {
                    return Err(RegisterError::UnknownLanguage {
                        language_id: language_id.clone(),
                        extension_id: manifest.id.clone(),
                    });
                }
            }
            if self.language_servers.iter().any(|s| s.id == server.id)
                || servers_seen.contains(&server.id.as_str())
            {
                return Err(RegisterError::DuplicateLanguageServer {
                    server_id: server.id.clone(),
                    extension_id: manifest.id.clone(),
                });
            }
            servers_seen.push(&server.id);
        }

        let mut tools_seen: Vec<&str> = Vec::new();
        for tool in &contributions.build_tools {
            if self.build_tools.iter().any(|(t, ..)| t.id == tool.id) || tools_seen.contains(&tool.id.as_str()) {
                return Err(RegisterError::DuplicateBuildTool {
                    tool_id: tool.id.clone(),
                    extension_id: manifest.id.clone(),
                });
            }
            tools_seen.push(&tool.id);
        }

        let mut analyzers_seen: Vec<&str> = Vec::new();
        for analyzer in &contributions.analyzers {
            if self.analyzers.iter().any(|(a, _)| a.id == analyzer.id) || analyzers_seen.contains(&analyzer.id.as_str())
            {
                return Err(RegisterError::DuplicateAnalyzer {
                    analyzer_id: analyzer.id.clone(),
                    extension_id: manifest.id.clone(),
                });
            }
            analyzers_seen.push(&analyzer.id);
        }

        let mut profilers_seen: Vec<&str> = Vec::new();
        for profiler in &contributions.profilers {
            if self.profilers.iter().any(|(p, _)| p.id == profiler.id) || profilers_seen.contains(&profiler.id.as_str()) {
                return Err(RegisterError::DuplicateProfiler {
                    profiler_id: profiler.id.clone(),
                    extension_id: manifest.id.clone(),
                });
            }
            profilers_seen.push(&profiler.id);
        }

        let mut save_actions_seen: Vec<&str> = Vec::new();
        for action in &contributions.save_actions {
            if self.save_actions.iter().any(|a| a.id == action.id) || save_actions_seen.contains(&action.id.as_str()) {
                return Err(RegisterError::DuplicateSaveAction {
                    action_id: action.id.clone(),
                    extension_id: manifest.id.clone(),
                });
            }
            save_actions_seen.push(&action.id);
        }

        let mut project_settings_seen: Vec<&str> = Vec::new();
        for setting in &contributions.project_settings {
            if self.project_settings.iter().any(|s| s.id == setting.id)
                || project_settings_seen.contains(&setting.id.as_str())
            {
                return Err(RegisterError::DuplicateProjectSetting {
                    setting_id: setting.id.clone(),
                    extension_id: manifest.id.clone(),
                });
            }
            project_settings_seen.push(&setting.id);
        }

        let mut runtimes_seen: Vec<&str> = Vec::new();
        for runtime in &contributions.runtimes {
            if self.runtimes.iter().any(|(r, _)| r.id == runtime.id) || runtimes_seen.contains(&runtime.id.as_str()) {
                return Err(RegisterError::DuplicateRuntime {
                    runtime_id: runtime.id.clone(),
                    extension_id: manifest.id.clone(),
                });
            }
            runtimes_seen.push(&runtime.id);
        }

        let mut scaffolds_seen: Vec<(&str, &LanguageId, &str)> = Vec::new();
        for scaffold in &contributions.scaffolds {
            let key = (scaffold.build_tool_id.as_str(), &scaffold.language_id, scaffold.template_id.as_str());
            let already_registered = self
                .scaffolds
                .iter()
                .any(|(s, _)| s.build_tool_id == key.0 && s.language_id == *key.1 && s.template_id == key.2);
            if already_registered || scaffolds_seen.contains(&key) {
                return Err(RegisterError::DuplicateScaffold {
                    tool_id: scaffold.build_tool_id.clone(),
                    language_id: scaffold.language_id.clone(),
                    template_id: scaffold.template_id.clone(),
                    extension_id: manifest.id.clone(),
                });
            }
            scaffolds_seen.push(key);
            if !known(&scaffold.language_id) {
                return Err(RegisterError::UnknownLanguage {
                    language_id: scaffold.language_id.clone(),
                    extension_id: manifest.id.clone(),
                });
            }
            let tool_known = self.build_tools.iter().any(|(t, ..)| t.id == scaffold.build_tool_id)
                || contributions.build_tools.iter().any(|t| t.id == scaffold.build_tool_id);
            if !tool_known {
                return Err(RegisterError::UnknownBuildTool {
                    tool_id: scaffold.build_tool_id.clone(),
                    extension_id: manifest.id.clone(),
                });
            }
        }

        for language_id in contributions
            .http_route_languages
            .iter()
            .chain(&contributions.type_library_languages)
            .chain(&contributions.free_member_languages)
            .chain(&contributions.declared_type_languages)
            .chain(contributions.debug_adapters.iter().map(|adapter| &adapter.language_id))
            .chain(contributions.debug_adapters.iter().flat_map(|adapter| &adapter.also_debugs))
            .chain(contributions.file_icons.iter().map(|icon| &icon.language_id))
            .chain(contributions.injections.iter().map(|injection| &injection.language_id))
        {
            if !known(language_id) {
                return Err(RegisterError::UnknownLanguage {
                    language_id: language_id.clone(),
                    extension_id: manifest.id.clone(),
                });
            }
        }

        Ok(())
    }

    /// Infallible by construction — `validate` has already rejected every
    /// case this could otherwise have to handle.
    fn commit(&mut self, manifest: ExtensionManifest, contributions: Contributions, extension_index: usize) {
        let extension_id = manifest.id.clone();
        self.manifests.push(manifest);
        for language in contributions.languages {
            self.index.insert(&language);
            let static_id = intern(&language.id);
            self.language_order.push(language.id.clone());
            self.languages.insert(
                language.id.clone(),
                RegisteredLanguage {
                    language,
                    static_id,
                    extension_id: extension_id.clone(),
                    grammar: None,
                    grammar_extension_id: None,
                },
            );
        }
        for grammar in contributions.grammars {
            if let Some(registered) = self.languages.get_mut(&grammar.language_id) {
                registered.grammar = Some(grammar);
                registered.grammar_extension_id = Some(extension_id.clone());
            }
        }
        self.language_servers.extend(contributions.language_servers);
        for tool in contributions.build_tools {
            let static_id = intern(&tool.id);
            self.build_tools.push((tool, static_id, extension_index));
        }
        for analyzer in contributions.analyzers {
            self.analyzers.push((analyzer, extension_index));
        }
        for profiler in contributions.profilers {
            self.profilers.push((profiler, extension_index));
        }
        for runtime in contributions.runtimes {
            self.runtimes.push((runtime, extension_index));
        }
        for scaffold in contributions.scaffolds {
            self.scaffolds.push((scaffold, extension_index));
        }
        for adapter in contributions.debug_adapters {
            if !self.debug_adapters.iter().any(|(existing, _)| existing.language_id == adapter.language_id) {
                self.debug_adapters.push((adapter, extension_index));
            }
        }
        self.type_library_files.extend(contributions.type_library_files);
        for language_id in contributions.type_library_languages {
            if !self.type_library_languages.contains(&language_id) {
                self.type_library_languages.push(language_id);
            }
        }
        for language_id in contributions.declared_type_languages {
            if !self.declared_type_languages.contains(&language_id) {
                self.declared_type_languages.push(language_id);
            }
        }
        for language_id in contributions.free_member_languages {
            if !self.free_member_languages.contains(&language_id) {
                self.free_member_languages.push(language_id);
            }
        }
        for language_id in contributions.http_route_languages {
            if !self.http_route_languages.contains(&language_id) {
                self.http_route_languages.push(language_id);
            }
        }
        self.save_actions.extend(contributions.save_actions);
        self.project_settings.extend(contributions.project_settings);
        for command in contributions.workspace_edit_commands {
            if !self.workspace_edit_commands.contains(&command) {
                self.workspace_edit_commands.push(command);
            }
        }
        for icon in contributions.file_icons {
            self.file_icons.entry(icon.language_id).or_insert(icon.glyph);
        }
        for injection in contributions.injections {
            self.injections.entry(injection.language_id).or_insert(injection.query);
        }
        for name in contributions.source_root_dir_names {
            if !self.source_root_dir_names.contains(&name) {
                self.source_root_dir_names.push(name);
            }
        }
    }

    /// The manifests of all registered extensions, in registration order.
    pub fn extensions(&self) -> &[ExtensionManifest] {
        &self.manifests
    }

    /// Every JDK found by any extension that scans for them.
    pub fn installed_runtimes(&self) -> Vec<InstalledRuntime> {
        self.extensions.iter().flat_map(|e| e.installed_runtimes()).collect()
    }

    /// How to start `server_id`, as the owning extension sees fit — or, when
    /// it has nothing to add (`None`), exactly as it declared the server.
    /// Returns `None` only when no registered extension owns that server id.
    pub fn resolve_server_start(
        &self,
        server_id: &str,
        context: &ServerStartContext,
    ) -> Option<Result<ResolvedServerStart, String>> {
        let idx = self.server_extension.get(server_id)?;
        if let Some(resolved) = self.extensions[*idx].resolve_server_start(server_id, context) {
            return Some(resolved);
        }
        let server = self.language_servers.iter().find(|s| s.id == server_id)?;
        let configured = context.configured_binary.trim();
        let binary = if configured.is_empty() { server.binary_name.as_str() } else { configured };
        Some(Ok(ResolvedServerStart {
            binary: std::path::PathBuf::from(binary),
            args: server.args.clone(),
            initialization_options: server.initialization_options.clone(),
            restart_key: String::new(),
        }))
    }

    pub fn language(&self, id: &str) -> Option<&RegisteredLanguage> {
        self.languages.get(id)
    }

    /// Every registered language, in registration order.
    pub fn languages(&self) -> impl Iterator<Item = &RegisteredLanguage> {
        self.language_order.iter().filter_map(|id| self.languages.get(id))
    }

    /// The language for a file extension (no leading dot). Replaces
    /// `fg_core::Language::from_extension` in Phase 2.
    pub fn language_for_extension(&self, ext: &str) -> Option<&RegisteredLanguage> {
        self.index.by_extension(ext).and_then(|id| self.languages.get(id))
    }

    /// The language for a bare file name, for files whose extension says
    /// nothing. Replaces `fg_core::Language::from_filename` in Phase 2.
    pub fn language_for_filename(&self, filename: &str) -> Option<&RegisteredLanguage> {
        self.index.by_filename(filename).and_then(|id| self.languages.get(id))
    }

    /// The language for a whole path, applying the precedence the core
    /// used to hardcode: an extension match wins, and the bare-file-name
    /// patterns are consulted only when there was no extension match at
    /// all.
    ///
    /// The ordering is load-bearing, not incidental. A plain `Dockerfile`
    /// has no extension to key off, so filename patterns have to exist;
    /// but `notes.dockerfile.bak` should be whatever `bak` says it is,
    /// rather than being second-guessed into a Dockerfile by a name
    /// pattern. Checking extensions first is what keeps both true.
    pub fn language_for_path(&self, path: &std::path::Path) -> Option<&RegisteredLanguage> {
        path.extension()
            .and_then(|ext| ext.to_str())
            .and_then(|ext| self.language_for_extension(ext))
            .or_else(|| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .and_then(|name| self.language_for_filename(name))
            })
    }

    /// Whether any extension finds HTTP routes in `language_id` — what
    /// decides which files a project-wide route scan parses at all.
    pub fn has_http_routes(&self, language_id: &str) -> bool {
        self.http_route_languages.iter().any(|id| id == language_id)
    }

    /// Whether any extension tells of the library types of `language_id`.
    pub fn has_type_library(&self, language_id: &str) -> bool {
        self.type_library_languages.iter().any(|id| id == language_id)
    }

    /// The files that change what `Extension::type_library` answers, besides the
    /// build tools'.
    pub fn type_library_files(&self) -> &[String] {
        &self.type_library_files
    }

    /// Whether files in `language_id` declare functions outside of any type that
    /// an extension tells of.
    pub fn has_free_members(&self, language_id: &str) -> bool {
        self.free_member_languages.iter().any(|id| id == language_id)
    }

    /// Whether files in `language_id` are read for the types they declare
    /// (`Contributions::declared_type_languages`).
    pub fn has_declared_types(&self, language_id: &str) -> bool {
        self.declared_type_languages.iter().any(|id| id == language_id)
    }

    /// Whether any extension can debug `language_id` — what decides which
    /// files get a breakpoint gutter.
    pub fn is_debuggable(&self, language_id: &str) -> bool {
        self.is_read_by_debugger(language_id)
            || self.debug_adapters.iter().any(|(adapter, _)| adapter.also_debugs.iter().any(|id| id == language_id))
    }

    /// Whether a debug adapter reads `language_id` itself, and so evaluates
    /// expressions in it: what a condition or a log point takes.
    pub fn is_read_by_debugger(&self, language_id: &str) -> bool {
        self.debug_adapters.iter().any(|(adapter, _)| adapter.language_id == language_id)
    }

    /// Every save action, in registration order: what Settings lists.
    pub fn save_actions(&self) -> &[crate::SaveActionContribution] {
        &self.save_actions
    }

    /// The settings the project at `project_root` offers: those meant for a
    /// build tool it has a marker file of. Reads the file system, so ask when
    /// the dialog opens, not per frame.
    pub fn project_settings(&self, project_root: &Path) -> Vec<&crate::ProjectSettingContribution> {
        let built_by: Vec<&str> = self
            .build_tools
            .iter()
            .filter(|(tool, ..)| tool.marker_files.iter().any(|name| project_root.join(name).is_file()))
            .map(|(tool, ..)| tool.id.as_str())
            .collect();
        self.project_settings
            .iter()
            .filter(|setting| setting.build_tool_ids.iter().any(|id| built_by.contains(&id.as_str())))
            .collect()
    }

    /// What the extension that has the setting `setting_id` finds to choose for
    /// it in the project at `project_root`. Reads the file system.
    pub fn project_setting_options(&self, setting_id: &str, project_root: &Path) -> Vec<crate::ProjectSettingOption> {
        self.extensions
            .iter()
            .map(|extension| extension.project_setting_options(setting_id, project_root))
            .find(|options| !options.is_empty())
            .unwrap_or_default()
    }

    /// The program that formats `file` for the project at `project_root`, from
    /// the first extension that knows one. An extension that may not start
    /// programs is not asked.
    pub fn formatter(&self, language_id: &str, project_root: &Path, file: &Path) -> Option<Result<crate::CommandSpec, String>> {
        self.extensions
            .iter()
            .filter(|extension| extension.capabilities().contains(&crate::Capability::ProcessExec))
            .find_map(|extension| extension.formatter(language_id, project_root, file))
    }

    /// What the project at `project_root` checks `file` with, by every extension
    /// that knows. One that may not start programs is not asked.
    pub fn linters(&self, language_id: &str, project_root: &Path, file: &Path) -> Vec<crate::LinterHandle> {
        self.extensions
            .iter()
            .filter(|extension| extension.capabilities().contains(&crate::Capability::ProcessExec))
            .flat_map(|extension| {
                let linters = extension.linters(language_id, project_root, file);
                linters.into_iter().map(|linter| crate::LinterHandle::new(linter, extension.clone()))
            })
            .collect()
    }

    /// Command names whose first argument is a `WorkspaceEdit` the client
    /// applies.
    pub fn workspace_edit_commands(&self) -> &[String] {
        &self.workspace_edit_commands
    }

    /// The icon glyph for `language_id`, if an extension gave it one.
    pub fn file_icon(&self, language_id: &str) -> Option<char> {
        self.file_icons.get(language_id).copied()
    }

    /// The query saying where `language_id`'s files embed other languages.
    pub fn injection_query(&self, language_id: &str) -> Option<&str> {
        self.injections.get(language_id).map(String::as_str)
    }

    /// Directory names any extension treats as a source root.
    pub fn source_root_dir_names(&self) -> &[String] {
        &self.source_root_dir_names
    }

    /// The debug adapter for what build tool `tool_id` runs: that of the
    /// extension the tool is from.
    pub fn debug_adapter_of(&self, tool_id: &str) -> Option<&DebugAdapterContribution> {
        let (.., owner) = self.build_tools.iter().find(|(tool, ..)| tool.id == tool_id)?;
        self.debug_adapters.iter().find(|(_, adapters)| adapters == owner).map(|(adapter, _)| adapter)
    }

    /// The process of `adapter_id` for the project at `project_root`, from the
    /// extension that owns it.
    pub fn debug_adapter_command(&self, adapter_id: &str, project_root: &Path) -> Option<Result<crate::CommandSpec, String>> {
        let (_, owner) = self.debug_adapters.iter().find(|(adapter, _)| adapter.adapter_id == adapter_id)?;
        self.extensions[*owner].debug_adapter_command(adapter_id, project_root)
    }

    /// The DAP `attach` arguments for `adapter_id`, from the extension that
    /// owns it.
    pub fn debug_attach_arguments(&self, adapter_id: &str, attach: &DebugAttach) -> Option<String> {
        let (_, owner) = self.debug_adapters.iter().find(|(adapter, _)| adapter.adapter_id == adapter_id)?;
        self.extensions[*owner].debug_attach_arguments(adapter_id, attach)
    }

    /// What the language server that runs `adapter_id` is told before the
    /// adapter is to pause on the exceptions `chosen`, according to the
    /// extension that owns it.
    pub fn debug_exception_settings(&self, adapter_id: &str, chosen: &crate::ExceptionChoice) -> Option<crate::ServerCommand> {
        let (_, owner) = self.debug_adapters.iter().find(|(adapter, _)| adapter.adapter_id == adapter_id)?;
        self.extensions[*owner].debug_exception_settings(adapter_id, chosen)
    }

    /// The arguments of `setExceptionBreakpoints` that have `adapter_id` pause
    /// on the exceptions `chosen`, when the extension that owns it has any of its
    /// own to give.
    pub fn debug_exception_arguments(&self, adapter_id: &str, chosen: &crate::ExceptionChoice) -> Option<String> {
        let (_, owner) = self.debug_adapters.iter().find(|(adapter, _)| adapter.adapter_id == adapter_id)?;
        self.extensions[*owner].debug_exception_arguments(adapter_id, chosen)
    }

    /// A log point's `message` as `adapter_id` must be sent it, according to
    /// the extension that owns it.
    pub fn debug_log_message(&self, adapter_id: &str, message: &str) -> String {
        let owner = self.debug_adapters.iter().find(|(adapter, _)| adapter.adapter_id == adapter_id);
        owner
            .and_then(|(_, owner)| self.extensions[*owner].debug_log_message(adapter_id, message))
            .unwrap_or_else(|| message.to_string())
    }

    pub fn grammar(&self, language_id: &str) -> Option<&GrammarContribution> {
        self.languages.get(language_id)?.grammar.as_ref()
    }

    /// Every language server registered for `language_id`. A list rather
    /// than one: nothing stops a language having both a general-purpose
    /// server and a specialized one, and the core decides what to start.
    pub fn language_servers_for(&self, language_id: &str) -> Vec<&LanguageServerContribution> {
        self.language_servers
            .iter()
            .filter(|s| s.language_ids.iter().any(|id| id == language_id))
            .collect()
    }

    pub fn language_servers(&self) -> &[LanguageServerContribution] {
        &self.language_servers
    }

    /// Every registered extension as a standalone handle — what a caller
    /// needs to ask a project-wide question from a background thread, where
    /// borrowing the registry is not an option.
    pub fn handles(&self) -> Vec<ExtensionHandle> {
        self.manifests
            .iter()
            .zip(&self.extensions)
            .map(|(manifest, extension)| ExtensionHandle::new(Arc::from(manifest.id.as_str()), extension.clone()))
            .collect()
    }

    /// Every registered analyzer, in registration order, each with what it
    /// takes to run one — what Tools > Run <analyzer> and Settings > External
    /// Tools list.
    pub fn analyzers(&self) -> Vec<AnalyzerHandle> {
        self.analyzers
            .iter()
            .map(|(analyzer, idx)| AnalyzerHandle::new(analyzer.clone(), self.extensions[*idx].clone()))
            .collect()
    }

    /// Every registered profiler, in registration order.
    pub fn profilers(&self) -> Vec<ProfilerHandle> {
        self.profilers
            .iter()
            .map(|(profiler, idx)| ProfilerHandle::new(profiler.clone(), self.extensions[*idx].clone()))
            .collect()
    }

    /// Every language server with an installer, in registration order — what
    /// Settings > Language Servers lists a section for.
    pub fn server_installs(&self) -> Vec<ServerInstallHandle> {
        self.language_servers
            .iter()
            .filter_map(|server| {
                let install = server.install.clone()?;
                let idx = *self.server_extension.get(&server.id)?;
                Some(ServerInstallHandle::new(server.clone(), install, self.extensions[idx].clone()))
            })
            .collect()
    }

    /// Every kind of runtime an extension keeps an inventory for, in
    /// registration order — what Settings lists one entry per.
    pub fn runtimes(&self) -> Vec<RuntimeHandle> {
        self.runtimes
            .iter()
            .map(|(runtime, idx)| RuntimeHandle::new(runtime.clone(), self.extensions[*idx].clone()))
            .collect()
    }

    /// Every kind of project that can be scaffolded, in registration order —
    /// what the new-project wizard lists.
    pub fn scaffolds(&self) -> Vec<&ScaffoldContribution> {
        self.scaffolds.iter().map(|(scaffold, _)| scaffold).collect()
    }

    /// The files a new project of `spec`'s kind needs, from whichever
    /// extension declared that target. `None` when nothing scaffolds it.
    pub fn scaffold_files(&self, spec: &ScaffoldSpec) -> Option<Vec<(std::path::PathBuf, String)>> {
        let (_, idx) = self
            .scaffolds
            .iter()
            .find(|(s, _)| {
                s.build_tool_id == spec.build_tool_id && s.language_id == spec.language_id && s.template_id == spec.template_id
            })?;
        self.extensions[*idx].scaffold_files(spec)
    }

    /// Starter content for a new file of `language_id`, from the first
    /// extension that has some. Empty when none does.
    pub fn new_file_template(&self, language_id: &str, project_root: &Path, file_path: &Path) -> String {
        self.extensions
            .iter()
            .find_map(|e| e.new_file_template(language_id, project_root, file_path))
            .unwrap_or_default()
    }

    /// The runtime release the open project declares, as the first extension
    /// that recognizes the project reports it.
    pub fn project_release(&self, project_root: &Path) -> Option<ProjectRelease> {
        self.extensions.iter().find_map(|e| e.project_release(project_root))
    }

    /// The source set `file` belongs to, as the first extension that has one
    /// for it reports it.
    pub fn source_set(&self, project_root: &Path, file: &Path) -> Option<String> {
        self.extensions.iter().find_map(|e| e.source_set(project_root, file))
    }

    /// Every extra job the extensions offer for the project at `project_root`.
    pub fn project_tasks(&self, project_root: &Path) -> Vec<crate::ProjectTaskHandle> {
        self.extensions
            .iter()
            .flat_map(|extension| {
                extension
                    .project_tasks(project_root)
                    .into_iter()
                    .map(|task| crate::ProjectTaskHandle::new(task, extension.clone()))
            })
            .collect()
    }

    /// The task that runs the tests the source set of `file` covers, as the
    /// first extension that has one reports it.
    pub fn file_task(&self, project_root: &Path, file: &Path) -> Option<crate::ProjectTaskHandle> {
        self.extensions.iter().find_map(|extension| {
            extension
                .file_task(project_root, file)
                .map(|task| crate::ProjectTaskHandle::new(task, extension.clone()))
        })
    }

    /// Every registered build tool, in registration order — what a UI that
    /// asks the user to pick one (the new-project wizard) lists.
    pub fn build_tools(&self) -> Vec<BuildToolHandle> {
        self.build_tools
            .iter()
            .map(|(tool, static_id, idx)| {
                BuildToolHandle::new(static_id, tool.display_name.clone(), self.extensions[*idx].clone())
            })
            .collect()
    }

    /// The marker files every registered build tool looks for, without repeats,
    /// in registration order — what a "no build tool here" message names.
    pub fn build_tool_marker_files(&self) -> Vec<&str> {
        let mut markers: Vec<&str> = Vec::new();
        for (tool, ..) in &self.build_tools {
            for marker in &tool.marker_files {
                if !markers.contains(&marker.as_str()) {
                    markers.push(marker);
                }
            }
        }
        markers
    }

    pub fn build_tool(&self, tool_id: &str) -> Option<BuildToolHandle> {
        self.build_tools.iter().find(|(tool, ..)| tool.id == tool_id).map(
            |(tool, static_id, idx)| {
                BuildToolHandle::new(static_id, tool.display_name.clone(), self.extensions[*idx].clone())
            },
        )
    }

    /// Which registered tool builds the project at `project_root`, by marker
    /// file presence. Replaces the core's own hardcoded `pom.xml`/
    /// `build.gradle` check; `None` (no tool claims this directory) stays a
    /// normal answer, exactly as it was before.
    pub fn detect_build_tool(&self, project_root: &Path) -> Option<BuildToolHandle> {
        self.build_tools
            .iter()
            .find(|(tool, ..)| tool.marker_files.iter().any(|name| project_root.join(name).is_file()))
            .map(|(tool, static_id, idx)| {
                BuildToolHandle::new(static_id, tool.display_name.clone(), self.extensions[*idx].clone())
            })
    }

    /// Like [`Self::detect_build_tool`], but only among the tools
    /// `extension_id` contributes — for launching something that extension
    /// described in its own notation (a run marker's entry point), which
    /// another extension's tool has no reason to understand.
    pub fn detect_build_tool_of(&self, project_root: &Path, extension_id: &str) -> Option<BuildToolHandle> {
        self.build_tools
            .iter()
            .filter(|(_, _, idx)| self.manifests[*idx].id == extension_id)
            .find(|(tool, ..)| tool.marker_files.iter().any(|name| project_root.join(name).is_file()))
            .map(|(tool, static_id, idx)| {
                BuildToolHandle::new(static_id, tool.display_name.clone(), self.extensions[*idx].clone())
            })
    }
}

#[cfg(test)]
#[path = "registry_test.rs"]
mod registry_test;
