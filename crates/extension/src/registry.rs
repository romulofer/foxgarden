mod register_error;
mod registration;

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use crate::{
    ComponentMapContribution,
    ScriptInterpreters, script_interpreter,
    AnalyzerContribution, AnalyzerHandle, BuildToolContribution, BuildToolHandle, DebugAdapterContribution,
    DebugAttach, Extension, ExtensionHandle, ExtensionManifest, GrammarContribution, InstalledRuntime, LanguageId,
    LanguageIndex, LanguageServerContribution, ProfilerContribution, ProfilerHandle, ProjectRelease,
    RegisteredLanguage, ResolvedServerStart, RuntimeContribution, RuntimeHandle, ScaffoldContribution, ScaffoldSpec,
    ServerInstallHandle, ServerStartContext,
};

pub use register_error::RegisterError;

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
    component_maps: Vec<ComponentMapContribution>,
    script_interpreters: Vec<ScriptInterpreters>,
    type_library_languages: Vec<LanguageId>,
    type_library_files: Vec<String>,
    free_member_languages: Vec<LanguageId>,
    declared_type_languages: Vec<LanguageId>,
    completion_languages: Vec<LanguageId>,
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
        let binary = match &context.installed_launcher {
            _ if !configured.is_empty() => configured.into(),
            Some(installed) => installed.clone(),
            None => server.binary_name.clone().into(),
        };
        Some(Ok(ResolvedServerStart {
            binary,
            args: server.args.clone(),
            env: Vec::new(),
            initialization_options: server.initialization_options.clone(),
            restart_key: String::new(),
        }))
    }

    /// What each extension tells server `server_id` in the project at
    /// `project_root` ([`Extension::server_settings`]), in registration order.
    pub fn server_settings(&self, server_id: &str, project_root: &Path) -> Vec<String> {
        self.extensions.iter().filter_map(|extension| extension.server_settings(server_id, project_root)).collect()
    }

    /// Whether the files of server `server_id` do well without it
    /// ([`Extension::is_server_optional`]).
    pub fn is_server_optional(&self, server_id: &str) -> bool {
        self.server_extension.get(server_id).is_some_and(|owner| self.extensions[*owner].is_server_optional(server_id))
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
    ///
    /// Only a pattern that names an extension itself goes before that
    /// (`FilenamePattern::goes_before_the_extension`): `tsconfig.json` is not
    /// plain JSON.
    pub fn language_for_path(&self, path: &std::path::Path) -> Option<&RegisteredLanguage> {
        if let Some(id) = self.index.despite_its_extension(path) {
            return self.languages.get(id);
        }
        path.extension()
            .and_then(|ext| ext.to_str())
            .and_then(|ext| self.language_for_extension(ext))
            .or_else(|| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .and_then(|name| self.language_for_filename(name))
            })
    }

    /// The language of the file at `path`, which holds `source`: by its name,
    /// else, where that has no extension, by its `#!` line.
    pub fn language_of(&self, path: &Path, source: &str) -> Option<&RegisteredLanguage> {
        self.language_for_path(path).or_else(|| {
            let interpreter = script_interpreter(source).filter(|_| path.extension().is_none())?;
            let known = self.script_interpreters.iter().find(|known| known.names.iter().any(|name| name == interpreter))?;
            self.languages.get(&known.language_id)
        })
    }

    /// Whether any extension finds HTTP routes in `language_id` — what
    /// decides which files a project-wide route scan parses at all.
    pub fn has_http_routes(&self, language_id: &str) -> bool {
        self.http_route_languages.iter().any(|id| id == language_id)
    }

    /// The kinds of components extensions find, each with its languages.
    pub fn component_maps(&self) -> &[ComponentMapContribution] {
        &self.component_maps
    }

    /// Whether any extension finds components in `language_id`.
    pub fn has_components(&self, language_id: &str) -> bool {
        self.component_maps.iter().any(|map| map.language_ids.iter().any(|id| id == language_id))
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

    /// Whether some extension has completions of its own in `language_id` files
    /// (`Contributions::completion_languages`).
    pub fn has_completions(&self, language_id: &str) -> bool {
        self.completion_languages.iter().any(|id| id == language_id)
    }

    /// Whether any extension can debug `language_id` — what decides which
    /// files get a breakpoint gutter.
    pub fn is_debuggable(&self, language_id: &str) -> bool {
        self.debug_adapters.iter().any(|(adapter, _)| adapter.debugs(language_id))
    }

    /// Whether a debug adapter reads `language_id` itself, and so evaluates
    /// expressions in it: what a condition or a log point takes.
    pub fn is_read_by_debugger(&self, language_id: &str) -> bool {
        self.debug_adapters.iter().any(|(adapter, _)| adapter.reads(language_id))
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
            .filter(|(tool, ..)| tool.is_marked(project_root))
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

    /// Whether some linter reads its configuration from `file`.
    pub fn is_linter_config(&self, file: &Path) -> bool {
        self.extensions.iter().any(|extension| extension.is_linter_config(file))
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
    pub fn debug_adapter_command(&self, adapter_id: &str, project_root: &Path, launcher: Option<&Path>) -> Option<Result<crate::CommandSpec, String>> {
        let (_, owner) = self.debug_adapters.iter().find(|(adapter, _)| adapter.adapter_id == adapter_id)?;
        self.extensions[*owner].debug_adapter_command(adapter_id, project_root, launcher)
    }

    /// What the language server that runs `adapter_id` calls the project `file` is
    /// in, by its `answer`, according to the extension that owns the adapter.
    pub fn debug_project_of(&self, adapter_id: &str, answer: &str, file: &Path) -> Option<String> {
        let (_, owner) = self.debug_adapters.iter().find(|(adapter, _)| adapter.adapter_id == adapter_id)?;
        self.extensions[*owner].debug_project_of(adapter_id, answer, file)
    }

    /// Where `adapter_id` listens, by the `answer` to the command that starts
    /// it: what the extension that owns it reads there, else a port's number,
    /// quoted or not. `None` for an answer that tells neither.
    pub fn debug_adapter_address(&self, adapter_id: &str, answer: &str) -> Option<crate::DebugAdapterAddress> {
        let (_, owner) = self.debug_adapters.iter().find(|(adapter, _)| adapter.adapter_id == adapter_id)?;
        self.extensions[*owner].debug_adapter_address(adapter_id, answer).or_else(|| {
            let port = answer.trim().trim_matches('"').parse().ok().filter(|port| *port != 0)?;
            Some(crate::DebugAdapterAddress { port, greeting: String::new() })
        })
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

    /// What that server is told for `adapter_id` to list `static` fields too, or
    /// no longer.
    pub fn debug_static_settings(&self, adapter_id: &str, chosen: &crate::ExceptionChoice, shown: bool) -> Option<crate::ServerCommand> {
        let (_, owner) = self.debug_adapters.iter().find(|(adapter, _)| adapter.adapter_id == adapter_id)?;
        self.extensions[*owner].debug_static_settings(adapter_id, chosen, shown)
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

    /// Every program the editor downloads for an extension's own use: the
    /// profilers and the debug adapters.
    pub fn archived_tools(&self) -> Vec<crate::ArchivedTool> {
        let profilers = self.profilers.iter().map(|(profiler, _)| profiler.archived_tool());
        let adapters = self.debug_adapters.iter().filter_map(|(adapter, _)| adapter.archived_tool().cloned());
        profilers.chain(adapters).collect()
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

    /// The task that a ▶ on `target` in `file` runs, of the first extension that
    /// has one ([`crate::Extension::target_task`]). A task is only its own
    /// extension's to run, `extension_id`.
    pub fn target_task(
        &self,
        project_root: &Path,
        file: &Path,
        target: &crate::RunTarget,
        extension_id: &str,
    ) -> Option<crate::ProjectTaskHandle> {
        self.extensions
            .iter()
            .zip(&self.manifests)
            .filter(|(_, manifest)| target.kind != crate::RunKind::Task || manifest.id == extension_id)
            .find_map(|(extension, _)| {
                let task = extension.target_task(project_root, file, target)?;
                Some(crate::ProjectTaskHandle::new(task, extension.clone()))
            })
    }

    /// `command` as the project's settings have it run
    /// ([`crate::Extension::with_project_settings`]).
    pub fn with_project_settings(&self, project_root: &Path, command: crate::CommandSpec) -> crate::CommandSpec {
        self.extensions.iter().fold(command, |command, extension| extension.with_project_settings(project_root, command))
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
            .find(|(tool, ..)| tool.is_marked(project_root))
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
            .find(|(tool, ..)| tool.is_marked(project_root))
            .map(|(tool, static_id, idx)| {
                BuildToolHandle::new(static_id, tool.display_name.clone(), self.extensions[*idx].clone())
            })
    }

    /// The tool that runs `entry_point` in the project at `project_root`: the one
    /// an extension names for it ([`Extension::run_tool`]), else the project's
    /// own. With `extension_id`, whose notation the entry point is in, only that
    /// extension's tools count.
    pub fn tool_to_run(&self, project_root: &Path, entry_point: &str, extension_id: Option<&str>) -> Option<BuildToolHandle> {
        match self.named_tool(project_root, entry_point, extension_id) {
            Some((_, tool_id)) => self.build_tool(&tool_id),
            None => self.projects_tool(project_root, extension_id),
        }
    }

    /// The tool that runs the tests `filter` names: the project's own, which may
    /// run them in a way of its own, else the one an extension names for them, in
    /// a folder that no tool claims. One that only runs programs is not it.
    pub fn tool_to_test(&self, project_root: &Path, filter: &str, extension_id: Option<&str>) -> Option<BuildToolHandle> {
        self.projects_tool(project_root, extension_id).or_else(|| {
            let (_, tool_id) = self.named_tool(project_root, filter, extension_id)?;
            self.build_tool(&tool_id).filter(|tool| tool.test_command(project_root, filter).is_some())
        })
    }

    /// `file` as a program, for a language whose files run as they are, with the
    /// id of the extension that runs it. `None` where a file is only part of one.
    pub fn file_entry_point(&self, project_root: &Path, file: &Path) -> Option<(&str, crate::RunTarget)> {
        let entry_point = file.display().to_string();
        let (extension_id, _) = self.named_tool(project_root, &entry_point, None)?;
        let label = file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        Some((extension_id, crate::RunTarget { line: 0, kind: crate::RunKind::Main, entry_point, label }))
    }

    fn projects_tool(&self, project_root: &Path, extension_id: Option<&str>) -> Option<BuildToolHandle> {
        match extension_id {
            Some(id) => self.detect_build_tool_of(project_root, id),
            None => self.detect_build_tool(project_root),
        }
    }

    /// What [`Extension::run_tool`] answers, of the first extension that does,
    /// with its id.
    fn named_tool(&self, project_root: &Path, entry_point: &str, extension_id: Option<&str>) -> Option<(&str, String)> {
        self.extensions
            .iter()
            .zip(&self.manifests)
            .filter(|(_, manifest)| extension_id.is_none_or(|id| manifest.id == id))
            .find_map(|(extension, manifest)| Some((manifest.id.as_str(), extension.run_tool(project_root, entry_point)?)))
    }

    /// What the project at `project_root` runs, by what its extensions tell of it
    /// ([`Extension::project_entry_points`]), each with the id of its extension.
    pub fn project_entry_points(&self, project_root: &Path) -> Vec<(&str, crate::RunTarget)> {
        self.extensions
            .iter()
            .zip(&self.manifests)
            .flat_map(|(extension, manifest)| {
                extension.project_entry_points(project_root).into_iter().map(|target| (manifest.id.as_str(), target))
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "registry_test.rs"]
mod registry_test;
