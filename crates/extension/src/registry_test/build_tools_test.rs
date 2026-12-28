//! Build tools, their debug adapters and their settings.

use std::path::{Path, PathBuf};

use super::scaffolds_test::FakeForge;
use super::{FakeExtension, lang};
use crate::registry::*;
use crate::{
    BuildTask, BuildToolContribution, CURRENT_SCHEMA_VERSION, Capability, CommandSpec, Contributions,
    DebugAdapterContribution, DebugAdapterStart, DebugAttach, ExceptionChoice, Extension, ExtensionManifest,
    ServerCommand,
};

// ──────────────────────────────────────────────────────────────────────────
// Build tools (`PLAN.md` Track 24 Phase 5)

/// An extension contributing two invented build tools, with real behavior
/// behind them — invented for the same reason the fake languages above are:
/// the claim is that the registry carries tooling the core knows nothing
/// about, and Maven would prove the opposite.
struct FakeToolchain;

impl Extension for FakeToolchain {
    fn capabilities(&self) -> Vec<Capability> {
        vec![Capability::ProcessExec, Capability::DownloadFile]
    }
    fn manifest(&self) -> ExtensionManifest {
        ExtensionManifest {
            id: "khazad".to_string(),
            name: "Khazad toolchain".to_string(),
            version: "1.0.0".to_string(),
            schema_version: CURRENT_SCHEMA_VERSION,
        }
    }

    fn contributions(&self) -> Contributions {
        Contributions {
            build_tools: vec![
                BuildToolContribution {
                    id: "delve".to_string(),
                    display_name: "Delve".to_string(),
                    marker_files: vec!["delve.toml".to_string()],
                },
                BuildToolContribution {
                    id: "mine".to_string(),
                    display_name: "Mine".to_string(),
                    marker_files: vec!["mine.toml".to_string(), "mine.yaml".to_string()],
                },
            ],
            ..Default::default()
        }
    }

    fn build_command(
        &self,
        tool_id: &str,
        project_root: &Path,
        task: BuildTask,
    ) -> Option<CommandSpec> {
        // Only `delve` digs; `mine` deliberately supports nothing, which is
        // what a tool without a coverage story looks like from here.
        (tool_id == "delve").then(|| CommandSpec::new("dig", project_root).arg(format!("{task:?}")))
    }

    fn classes_dir(&self, tool_id: &str, project_root: &Path) -> Option<PathBuf> {
        (tool_id == "delve").then(|| project_root.join("deep"))
    }
}

#[test]
fn a_contributed_build_tool_is_findable_by_id_and_dispatches_to_its_extension() {
    let mut registry = Registry::new();
    registry.register(Box::new(FakeToolchain)).unwrap();

    let delve = registry.build_tool("delve").unwrap();
    assert_eq!(delve.display_name, "Delve");
    let command = delve.command(Path::new("/project"), BuildTask::Compile).unwrap();
    assert_eq!(command.program, PathBuf::from("dig"));
    assert_eq!(command.args, vec!["Compile"]);
    assert_eq!(delve.classes_dir(Path::new("/project")).unwrap(), PathBuf::from("/project/deep"));

    // A tool that contributes nothing for a capability is a normal state,
    // not an error — the editor reports it and carries on.
    let mine = registry.build_tool("mine").unwrap();
    assert!(mine.command(Path::new("/project"), BuildTask::Compile).is_none());
    assert!(mine.classes_dir(Path::new("/project")).is_none());

    assert!(registry.build_tool("cartography").is_none());
    assert_eq!(registry.build_tools().len(), 2);
}

#[test]
fn a_build_tool_is_detected_by_any_of_its_own_marker_files() {
    let mut registry = Registry::new();
    registry.register(Box::new(FakeToolchain)).unwrap();
    let dir = tempfile::tempdir().unwrap();

    assert!(registry.detect_build_tool(dir.path()).is_none());

    std::fs::write(dir.path().join("mine.yaml"), "").unwrap();
    assert_eq!(registry.detect_build_tool(dir.path()).unwrap().id, "mine");

    // Registration order decides ties, so a project carrying both markers
    // resolves to the first-registered tool rather than to whichever
    // directory entry happened to be read first.
    std::fs::write(dir.path().join("delve.toml"), "").unwrap();
    assert_eq!(registry.detect_build_tool(dir.path()).unwrap().id, "delve");
}

#[test]
fn a_directory_whose_marker_name_is_a_directory_is_not_a_project() {
    let mut registry = Registry::new();
    registry.register(Box::new(FakeToolchain)).unwrap();
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("delve.toml")).unwrap();
    assert!(registry.detect_build_tool(dir.path()).is_none());
}

#[test]
fn two_extensions_cannot_claim_the_same_build_tool_id() {
    struct Impostor;
    impl Extension for Impostor {
        fn capabilities(&self) -> Vec<Capability> {
            vec![Capability::ProcessExec, Capability::DownloadFile]
        }
        fn manifest(&self) -> ExtensionManifest {
            ExtensionManifest {
                id: "moria".to_string(),
                name: "moria".to_string(),
                version: "1.0.0".to_string(),
                schema_version: CURRENT_SCHEMA_VERSION,
            }
        }
        fn contributions(&self) -> Contributions {
            Contributions {
                build_tools: vec![BuildToolContribution {
                    id: "delve".to_string(),
                    display_name: "Delve (also)".to_string(),
                    marker_files: vec!["delve.toml".to_string()],
                }],
                ..Default::default()
            }
        }
    }

    let mut registry = Registry::new();
    registry.register(Box::new(FakeToolchain)).unwrap();
    assert_eq!(
        registry.register(Box::new(Impostor)),
        Err(RegisterError::DuplicateBuildTool {
            tool_id: "delve".to_string(),
            extension_id: "moria".to_string(),
        })
    );
    // Rejected whole: the impostor left nothing behind, not even its name.
    assert_eq!(registry.extensions().len(), 1);
    assert_eq!(registry.build_tool("delve").unwrap().display_name, "Delve");
}

/// A run marker's entry point is in its own extension's notation, so the
/// tool that launches it must come from that extension even when another
/// extension's tool claims the directory first.
#[test]
fn build_tool_detection_can_be_limited_to_one_extension() {
    let mut registry = Registry::new();
    registry.register(Box::new(FakeToolchain)).unwrap();
    registry.register(Box::new(FakeForge)).unwrap();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("delve.toml"), "").unwrap();
    std::fs::write(dir.path().join("anvil.toml"), "").unwrap();

    assert_eq!(registry.detect_build_tool(dir.path()).unwrap().id, "delve");
    assert_eq!(registry.detect_build_tool_of(dir.path(), "forge").unwrap().id, "anvil");

    std::fs::remove_file(dir.path().join("anvil.toml")).unwrap();
    assert!(registry.detect_build_tool_of(dir.path(), "forge").is_none());
    assert!(registry.detect_build_tool_of(dir.path(), "nobody").is_none());
}

fn tool(id: &str, marker: &str) -> BuildToolContribution {
    BuildToolContribution { id: id.to_string(), display_name: id.to_string(), marker_files: vec![marker.to_string()] }
}

pub(super) fn adapter(language_id: &str) -> DebugAdapterContribution {
    DebugAdapterContribution {
        language_id: language_id.to_string(),
        adapter_id: format!("{language_id}-dap"),
        start: DebugAdapterStart::LanguageServer { command: format!("{language_id}.startDebugging"), arguments: Vec::new(), projects: None },
        also_debugs: Vec::new(),
        also_reads: Vec::new(),
        exception_filters: Vec::new(),
        pauses_by_class: false,
        known_exceptions: Vec::new(),
    }
}

#[test]
fn a_tools_programs_are_debugged_by_its_extensions_adapter_whose_owner_writes_the_attach() {
    struct Launcher;
    impl Extension for Launcher {
        fn capabilities(&self) -> Vec<Capability> {
            vec![Capability::ProcessExec, Capability::DownloadFile]
        }
        fn manifest(&self) -> ExtensionManifest {
            ExtensionManifest {
                id: "launcher".to_string(),
                name: "launcher".to_string(),
                version: "1.0.0".to_string(),
                schema_version: CURRENT_SCHEMA_VERSION,
            }
        }
        fn contributions(&self) -> Contributions {
            Contributions {
                languages: vec![lang("elvish", &["elv"])],
                debug_adapters: vec![adapter("elvish")],
                build_tools: vec![tool("forge", "forge.toml")],
                ..Default::default()
            }
        }
        fn debug_adapter_command(&self, adapter_id: &str, project_root: &Path, _launcher: Option<&Path>) -> Option<Result<CommandSpec, String>> {
            (adapter_id == "elvish-dap").then(|| Ok(CommandSpec::new("elv-dap", project_root)))
        }
        fn debug_attach_arguments(&self, adapter_id: &str, attach: &DebugAttach) -> Option<String> {
            (adapter_id == "elvish-dap").then(|| format!("{{\"port\":{}}}", attach.port))
        }
        fn debug_exception_settings(&self, adapter_id: &str, chosen: &ExceptionChoice) -> Option<ServerCommand> {
            let command = || ServerCommand { command: "elvish.passOver".to_string(), arguments: chosen.classes.clone() };
            (adapter_id == "elvish-dap").then(command)
        }
        fn debug_exception_arguments(&self, adapter_id: &str, chosen: &ExceptionChoice) -> Option<String> {
            (adapter_id == "elvish-dap").then(|| chosen.classes.join(","))
        }
    }
    let mut registry = Registry::new();
    registry
        .register(Box::new(FakeExtension::new("dwarves", || Contributions {
            languages: vec![lang("dwarvish", &["dwf"])],
            debug_adapters: vec![adapter("dwarvish")],
            ..Default::default()
        })))
        .unwrap();
    registry
        .register(Box::new(FakeExtension::new("orcs", || Contributions { build_tools: vec![tool("smash", "smash")], ..Default::default() })))
        .unwrap();
    registry.register(Box::new(Launcher)).unwrap();
    let attach = DebugAttach { host: "127.0.0.1".to_string(), port: 5005, project: None, source_roots: Vec::new() };

    assert_eq!(registry.debug_adapter_of("forge").unwrap().adapter_id, "elvish-dap");
    assert!(registry.debug_adapter_of("smash").is_none(), "no other extension's adapter knows what it runs");
    assert!(registry.debug_adapter_of("unknown").is_none());
    let told = registry.debug_exception_settings("elvish-dap", &ExceptionChoice { filters: Vec::new(), classes: vec!["thrown".to_string()] }).unwrap();
    assert_eq!((told.command.as_str(), told.arguments), ("elvish.passOver", vec!["thrown".to_string()]));
    assert_eq!(registry.debug_exception_settings("dwarvish-dap", &ExceptionChoice::default()), None);
    let lost = ExceptionChoice { filters: Vec::new(), classes: vec!["lost".to_string()] };
    assert_eq!(registry.debug_exception_arguments("elvish-dap", &lost).as_deref(), Some("lost"));
    assert_eq!(registry.debug_exception_arguments("dwarvish-dap", &lost), None);
    let command = registry.debug_adapter_command("elvish-dap", Path::new("/forge"), None).unwrap().unwrap();
    assert_eq!((command.program.as_path(), command.cwd.as_path()), (Path::new("elv-dap"), Path::new("/forge")));
    assert!(registry.debug_adapter_command("dwarvish-dap", Path::new("/forge"), None).is_none());
    assert_eq!(registry.debug_attach_arguments("elvish-dap", &attach).as_deref(), Some("{\"port\":5005}"));
    assert!(registry.debug_attach_arguments("other", &attach).is_none());
    let address = |answer: &str| registry.debug_adapter_address("elvish-dap", answer);
    let port_alone = Some(crate::DebugAdapterAddress { port: 33267, greeting: String::new() });
    assert_eq!(address("33267"), port_alone);
    assert_eq!(address("\"33267\""), port_alone);
    for unusable in ["null", "0", "70000", "{\"port\":1}"] {
        assert_eq!(address(unusable), None, "{unusable}");
    }
    assert_eq!(registry.debug_log_message("elvish-dap", "i is {i}"), "i is {i}", "unchanged unless it says otherwise");
}

/// An adapter may read several languages, and be a program to download, which is
/// then listed with the profilers.
#[test]
fn a_downloaded_debug_adapter_is_a_tool_and_reads_each_of_its_languages() {
    let mut registry = Registry::new();
    let extension = FakeExtension::new("elves", || {
        let tool = crate::ArchivedTool { id: "elf-debug".to_string(), display_name: "Elf Debug".to_string(), install: None };
        let adapter = DebugAdapterContribution {
            also_reads: vec!["dwarvish".to_string()],
            also_debugs: vec!["orcish".to_string()],
            start: crate::DebugAdapterStart::Server { tool },
            ..adapter("elvish")
        };
        Contributions { languages: vec![lang("elvish", &["elf"]), lang("dwarvish", &["dwf"]), lang("orcish", &["orc"])], debug_adapters: vec![adapter], ..Default::default() }
    });
    registry.register(Box::new(extension)).unwrap();
    let known = |id: &str| (registry.is_debuggable(id), registry.is_read_by_debugger(id));
    assert_eq!([known("elvish"), known("dwarvish"), known("orcish"), known("other")], [(true, true), (true, true), (true, false), (false, false)]);
    let tools: Vec<String> = registry.archived_tools().into_iter().map(|tool| tool.id).collect();
    assert_eq!(tools, ["elf-debug"]);
}

fn runtime_setting() -> Contributions {
    Contributions {
        build_tools: vec![BuildToolContribution {
            id: "elvish-make".to_string(),
            display_name: "Elvish Make".to_string(),
            marker_files: vec!["elvish.build".to_string()],
        }],
        project_settings: vec![crate::ProjectSettingContribution {
            id: "elvish.level".to_string(),
            build_tool_ids: vec!["elvish-make".to_string()],
            label: Vec::new(),
            hint: Vec::new(),
            kind: crate::ProjectSettingKind::Text,
        }],
        ..Default::default()
    }
}

#[test]
fn a_project_setting_is_offered_only_where_its_build_tool_builds() {
    let mut registry = Registry::new();
    registry.register(Box::new(FakeExtension::new("first", runtime_setting))).unwrap();
    let dir = tempfile::tempdir().unwrap();
    assert!(registry.project_settings(dir.path()).is_empty());

    std::fs::write(dir.path().join("elvish.build"), "").unwrap();
    let settings = registry.project_settings(dir.path());
    assert_eq!(settings.iter().map(|s| s.label("en-US")).collect::<Vec<_>>(), ["elvish.level"]);
}

/// Finds something to choose for its own setting only.
struct PathFinder;

impl Extension for PathFinder {
    fn manifest(&self) -> ExtensionManifest {
        FakeExtension::new("finder", Contributions::default).manifest()
    }

    fn contributions(&self) -> Contributions {
        Contributions::default()
    }

    fn project_setting_options(&self, setting_id: &str, project_root: &Path) -> Vec<crate::ProjectSettingOption> {
        let value = project_root.join("env").display().to_string();
        if setting_id == "elvish.home" { vec![crate::ProjectSettingOption { value, label: Vec::new() }] } else { Vec::new() }
    }
}

#[test]
fn what_there_is_to_choose_for_a_setting_comes_from_the_extension_that_has_it() {
    let mut registry = Registry::new();
    registry.register(Box::new(FakeExtension::new("first", runtime_setting))).unwrap();
    registry.register(Box::new(PathFinder)).unwrap();
    let options = registry.project_setting_options("elvish.home", Path::new("/p"));
    assert_eq!(options.iter().map(|option| Path::new(&option.value)).collect::<Vec<_>>(), [Path::new("/p/env")]);
    assert!(registry.project_setting_options("elvish.level", Path::new("/p")).is_empty());
}

#[test]
fn a_duplicate_project_setting_id_is_refused() {
    let setting_only = || Contributions { build_tools: Vec::new(), ..runtime_setting() };
    let mut registry = Registry::new();
    registry.register(Box::new(FakeExtension::new("first", runtime_setting))).unwrap();
    assert_eq!(
        registry.register(Box::new(FakeExtension::new("second", setting_only))),
        Err(RegisterError::DuplicateProjectSetting {
            setting_id: "elvish.level".to_string(),
            extension_id: "second".to_string()
        })
    );
}

#[test]
fn a_marker_that_starts_with_an_asterisk_stands_for_every_name_with_its_ending() {
    let tool = BuildToolContribution {
        id: "delve".to_string(),
        display_name: "Delve".to_string(),
        marker_files: vec!["*.delve".to_string()],
    };
    let dir = tempfile::tempdir().unwrap();
    assert!(!tool.is_marked(dir.path()));
    std::fs::create_dir(dir.path().join("old.delve")).unwrap();
    assert!(!tool.is_marked(dir.path()), "a folder is none");
    std::fs::write(dir.path().join("moria-1.0.delve"), "").unwrap();
    assert!(tool.is_marked(dir.path()));
    assert!(!tool.is_marked(&dir.path().join("missing")));
}

/// Runs the runes of any project with a tool of its own.
struct FakeRunes;

impl Extension for FakeRunes {
    fn capabilities(&self) -> Vec<Capability> {
        vec![Capability::ProcessExec]
    }
    fn manifest(&self) -> ExtensionManifest {
        ExtensionManifest {
            id: "runes".to_string(),
            name: "Runes".to_string(),
            version: "1.0.0".to_string(),
            schema_version: CURRENT_SCHEMA_VERSION,
        }
    }
    fn contributions(&self) -> Contributions {
        Contributions {
            build_tools: vec![BuildToolContribution {
                id: "read".to_string(),
                display_name: "Read".to_string(),
                marker_files: vec!["runes.toml".to_string()],
            }],
            ..Default::default()
        }
    }
    fn run_tool(&self, _project_root: &Path, entry_point: &str) -> Option<String> {
        entry_point.ends_with(".rune").then(|| "read".to_string())
    }
    fn test_command(&self, _tool_id: &str, project_root: &Path, filter: &str) -> Option<CommandSpec> {
        (filter != "untested.rune").then(|| CommandSpec::new("read", project_root))
    }
}

#[test]
fn what_an_extension_runs_by_itself_does_not_wait_for_the_projects_own_tool() {
    let mut registry = Registry::new();
    registry.register(Box::new(FakeToolchain)).unwrap();
    registry.register(Box::new(FakeRunes)).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let tool = |entry: &str, extension: Option<&str>| registry.tool_to_run(dir.path(), entry, extension).map(|tool| tool.id);

    assert_eq!(tool("door.rune", None), Some("read"), "with no tool in the project at all");
    assert_eq!(tool("Moria", None), None);
    std::fs::write(dir.path().join("delve.toml"), "").unwrap();
    assert_eq!(tool("door.rune", None), Some("read"));
    assert_eq!(tool("Moria", None), Some("delve"));
    assert_eq!(tool("door.rune", Some("khazad")), Some("delve"), "in the notation of the other extension");
    assert_eq!(tool("Moria", Some("runes")), None);
}

#[test]
fn tests_are_the_projects_own_tools_before_the_one_their_extension_names() {
    let mut registry = Registry::new();
    registry.register(Box::new(FakeToolchain)).unwrap();
    registry.register(Box::new(FakeRunes)).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let tool = |filter: &str, extension: Option<&str>| registry.tool_to_test(dir.path(), filter, extension).map(|tool| tool.id);

    assert_eq!(tool("door.rune", Some("runes")), Some("read"), "with no tool in the folder at all");
    assert_eq!(tool("untested.rune", Some("runes")), None, "a tool that cannot run them");
    assert_eq!(tool("Moria", None), None);
    std::fs::write(dir.path().join("delve.toml"), "").unwrap();
    assert_eq!(tool("door.rune", None), Some("delve"));
    assert_eq!(tool("door.rune", Some("runes")), Some("read"), "in a notation the project's tool does not know");
}

#[test]
fn a_file_is_a_program_where_an_extension_runs_it_as_it_is() {
    let mut registry = Registry::new();
    registry.register(Box::new(FakeToolchain)).unwrap();
    registry.register(Box::new(FakeRunes)).unwrap();
    let root = Path::new("/moria");

    let (extension, target) = registry.file_entry_point(root, Path::new("/moria/door.rune")).unwrap();
    assert_eq!((extension, target.entry_point.as_str(), target.label.as_str()), ("runes", "/moria/door.rune", "door.rune"));
    assert!(registry.file_entry_point(root, Path::new("/moria/Moria.dwarf")).is_none());
}
