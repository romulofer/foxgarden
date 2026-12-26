//! Takes an extension in: what it declares is checked as a whole first.

use std::sync::Arc;

use super::register_error::RegisterError;
use super::{Registry, intern};
use crate::{
    CURRENT_SCHEMA_VERSION, Capability, Contributions, Extension, ExtensionManifest, LanguageId,
    OLDEST_SUPPORTED_SCHEMA_VERSION, RegisteredLanguage,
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

impl Registry {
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
            .chain(contributions.component_maps.iter().flat_map(|map| &map.language_ids))
            .chain(&contributions.type_library_languages)
            .chain(&contributions.free_member_languages)
            .chain(&contributions.declared_type_languages)
            .chain(&contributions.completion_languages)
            .chain(contributions.debug_adapters.iter().map(|adapter| &adapter.language_id))
            .chain(contributions.debug_adapters.iter().flat_map(|adapter| adapter.also_debugs.iter().chain(&adapter.also_reads)))
            .chain(contributions.file_icons.iter().map(|icon| &icon.language_id))
            .chain(contributions.script_interpreters.iter().map(|script| &script.language_id))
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
        for language_id in contributions.completion_languages {
            if !self.completion_languages.contains(&language_id) {
                self.completion_languages.push(language_id);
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
        self.component_maps.extend(contributions.component_maps);
        self.script_interpreters.extend(contributions.script_interpreters);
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
}
