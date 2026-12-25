use std::path::{Path, PathBuf};

use super::*;
use crate::{
    AnalyzerContribution, AnalyzerFinding, AnalyzerInput, AnalyzerRun, BuildTask, CommandSpec, FilenamePattern,
    ArchiveKind, ServerCommand, DebugAdapterContribution, DebugAdapterStart, DebugAttach, ExceptionChoice, LatestVersionSource, RuntimeContribution, RuntimeInstall, ServerInstall,
    GrammarSource, InjectionContribution, LanguageContribution, NodeKinds, ProblemSeverity, ProfileEvent, ProfileRequest, ProfilerContribution,
};

/// A stand-in extension built entirely from its contribution set —
/// Checkpoint 1's "fake extension that registers a fake language". It is
/// deliberately not a JVM one: the whole claim this crate makes is that
/// the registry holds languages it knows nothing about, and testing it
/// exclusively with Java would prove the opposite of what is wanted.
struct FakeExtension {
    id: &'static str,
    schema_version: u32,
    contributions: fn() -> Contributions,
}

impl FakeExtension {
    fn new(id: &'static str, contributions: fn() -> Contributions) -> Self {
        Self {
            id,
            schema_version: CURRENT_SCHEMA_VERSION,
            contributions,
        }
    }
}

impl Extension for FakeExtension {
    fn capabilities(&self) -> Vec<Capability> {
        vec![Capability::ProcessExec, Capability::DownloadFile]
    }
    fn manifest(&self) -> ExtensionManifest {
        ExtensionManifest {
            id: self.id.to_string(),
            name: self.id.to_string(),
            version: "1.0.0".to_string(),
            schema_version: self.schema_version,
        }
    }

    fn contributions(&self) -> Contributions {
        (self.contributions)()
    }
}

fn lang(id: &str, exts: &[&str]) -> LanguageContribution {
    LanguageContribution {
        id: id.to_string(),
        display_name: id.to_uppercase(),
        file_extensions: exts.iter().map(|e| (*e).to_string()).collect(),
        filename_patterns: Vec::new(),
        comments: Default::default(),
    }
}

fn elvish() -> Contributions {
    Contributions {
        languages: vec![lang("elvish", &["elv"])],
        ..Default::default()
    }
}

#[test]
fn a_registered_language_is_findable_by_id_and_by_extension() {
    let mut registry = Registry::new();
    registry.register(Box::new(FakeExtension::new("rivendell", elvish))).unwrap();

    assert_eq!(registry.extensions().len(), 1);
    assert_eq!(registry.language("elvish").unwrap().language.display_name, "ELVISH");
    assert_eq!(
        registry.language_for_extension("elv").map(|l| l.language.id.as_str()),
        Some("elvish")
    );
    assert_eq!(
        registry.language("elvish").unwrap().extension_id,
        "rivendell",
        "the registry must remember who contributed a language, to name in errors"
    );
}

#[test]
fn an_unregistered_extension_resolves_to_nothing_rather_than_a_default() {
    let registry = Registry::new();
    assert!(registry.language_for_extension("elv").is_none());
    assert!(registry.language_for_filename("Dockerfile").is_none());
}

#[test]
fn a_filename_pattern_resolves_a_file_with_no_usable_extension() {
    let mut registry = Registry::new();
    registry
        .register(Box::new(FakeExtension::new("containers", || Contributions {
            languages: vec![LanguageContribution {
                id: "dockerfile".to_string(),
                display_name: "Dockerfile".to_string(),
                file_extensions: Vec::new(),
                filename_patterns: vec![FilenamePattern::StemWithAffix {
                    stem: "Dockerfile".to_string(),
                }],
                comments: Default::default(),
            }],
            ..Default::default()
        })))
        .unwrap();

    for name in ["Dockerfile", "dockerfile", "Dockerfile.dev", "dev.Dockerfile"] {
        assert_eq!(
            registry.language_for_filename(name).map(|l| l.language.id.as_str()),
            Some("dockerfile"),
            "{name}"
        );
    }
}

#[test]
fn a_grammar_attaches_to_its_language() {
    let mut registry = Registry::new();
    registry
        .register(Box::new(FakeExtension::new("rivendell", || Contributions {
            languages: vec![lang("elvish", &["elv"])],
            grammars: vec![GrammarContribution {
                language_id: "elvish".to_string(),
                source: GrammarSource::SharedLibrary {
                    path: "/tmp/libelvish.so".into(),
                    symbol: "tree_sitter_elvish".to_string(),
                },
                highlight_query: Some("(identifier) @variable".to_string()),
                node_kinds: NodeKinds::default(),
            }],
            ..Default::default()
        })))
        .unwrap();

    let grammar = registry.grammar("elvish").expect("grammar registered");
    assert_eq!(grammar.highlight_query.as_deref(), Some("(identifier) @variable"));
}

#[test]
fn a_language_server_is_findable_by_the_language_it_serves() {
    let mut registry = Registry::new();
    registry
        .register(Box::new(FakeExtension::new("rivendell", || Contributions {
            languages: vec![lang("elvish", &["elv"]), lang("khuzdul", &["khz"])],
            language_servers: vec![LanguageServerContribution {
                id: "elvish-ls".to_string(),
                display_name: "Elvish Language Server".to_string(),
                language_ids: vec!["elvish".to_string(), "khuzdul".to_string()],
                binary_name: "elvish-language-server".to_string(),
                args: Vec::new(),
                initialization_options: Some(r#"{"verbose":true}"#.to_string()),
                install: None,
                host_runtime: None,
                virtual_documents: None,
            }],
            ..Default::default()
        })))
        .unwrap();

    // One server serving two languages is found under both — the case a
    // per-language slot (what `lsp_state` has today) cannot express.
    assert_eq!(registry.language_servers_for("elvish").len(), 1);
    assert_eq!(registry.language_servers_for("khuzdul").len(), 1);
    assert!(registry.language_servers_for("westron").is_empty());
}

fn elvish_servers() -> Contributions {
    let server = |id: &str, install: Option<ServerInstall>| LanguageServerContribution {
        id: id.to_string(),
        display_name: format!("{id} server"),
        language_ids: vec!["elvish".to_string()],
        binary_name: String::new(),
        args: Vec::new(),
        initialization_options: None,
        install,
        host_runtime: None,
        virtual_documents: None,
    };
    Contributions {
        languages: vec![lang("elvish", &["elv"])],
        language_servers: vec![
            server("hand-installed", None),
            server(
                "bundled",
                Some(ServerInstall {
                    version: "1.0.0".to_string(),
                    download_url: "https://example.invalid/bundled-1.0.0.tar.gz".to_string(),
                    sha256: "0".repeat(64),
                    archive: ArchiveKind::TarGz,
                    launcher: vec!["bin".to_string(), "bundled".to_string()],
                    companions: Vec::new(),
                    github_repo: "rivendell/bundled".to_string(),
                    latest_version_source: LatestVersionSource::Releases,
                    note: String::new(),
                }),
            ),
        ],
        ..Default::default()
    }
}

#[test]
fn only_a_server_with_an_installer_is_offered_for_installation() {
    let mut registry = Registry::new();
    registry.register(Box::new(FakeExtension::new("rivendell", elvish_servers))).unwrap();

    let installs = registry.server_installs();
    assert_eq!(installs.len(), 1);
    assert_eq!(installs[0].id(), "bundled");
    // An extension that does not override the prerequisite check has none.
    assert_eq!(installs[0].check_prerequisites(), Ok(()));
}

#[test]
fn an_extension_built_for_another_schema_version_is_refused() {
    let mut registry = Registry::new();
    let mut ext = FakeExtension::new("from-the-future", elvish);
    ext.schema_version = CURRENT_SCHEMA_VERSION + 7;

    assert_eq!(
        registry.register(Box::new(ext)),
        Err(RegisterError::IncompatibleSchema {
            extension_id: "from-the-future".to_string(),
            found: CURRENT_SCHEMA_VERSION + 7,
            oldest: OLDEST_SUPPORTED_SCHEMA_VERSION,
            expected: CURRENT_SCHEMA_VERSION,
        })
    );
    assert!(registry.language("elvish").is_none());
}

#[test]
fn every_schema_version_from_the_oldest_supported_to_the_current_loads() {
    for version in OLDEST_SUPPORTED_SCHEMA_VERSION..=CURRENT_SCHEMA_VERSION {
        let mut registry = Registry::new();
        let mut ext = FakeExtension::new("any-age", elvish);
        ext.schema_version = version;

        assert_eq!(registry.register(Box::new(ext)), Ok(()), "schema version {version}");
        assert!(registry.language("elvish").is_some());
    }
}

#[test]
fn the_frozen_schema_version_is_one_and_zero_is_the_pre_freeze_format() {
    // Changing either number is a compatibility decision (`CURRENT_SCHEMA_VERSION`'s
    // doc comment says when), so a change must be made here on purpose.
    assert_eq!((OLDEST_SUPPORTED_SCHEMA_VERSION, CURRENT_SCHEMA_VERSION), (0, 1));
}

#[test]
fn two_extensions_claiming_one_language_is_refused_naming_the_incumbent() {
    let mut registry = Registry::new();
    registry.register(Box::new(FakeExtension::new("rivendell", elvish))).unwrap();

    assert_eq!(
        registry.register(Box::new(FakeExtension::new("lothlorien", elvish))),
        Err(RegisterError::DuplicateLanguage {
            language_id: "elvish".to_string(),
            extension_id: "lothlorien".to_string(),
            already_owned_by: "rivendell".to_string(),
        })
    );
}

#[test]
fn registering_the_same_extension_twice_is_refused() {
    let mut registry = Registry::new();
    registry.register(Box::new(FakeExtension::new("rivendell", elvish))).unwrap();
    assert_eq!(
        registry.register(Box::new(FakeExtension::new("rivendell", Contributions::default))),
        Err(RegisterError::DuplicateExtension {
            extension_id: "rivendell".to_string(),
        })
    );
}

#[test]
fn a_grammar_for_an_unregistered_language_is_refused() {
    let mut registry = Registry::new();
    assert_eq!(
        registry.register(Box::new(FakeExtension::new("orphan", || Contributions {
            grammars: vec![GrammarContribution {
                language_id: "westron".to_string(),
                source: GrammarSource::SharedLibrary {
                    path: "/tmp/x.so".into(),
                    symbol: "tree_sitter_westron".to_string(),
                },
                highlight_query: None,
                node_kinds: NodeKinds::default(),
            }],
            ..Default::default()
        }))),
        Err(RegisterError::UnknownLanguage {
            language_id: "westron".to_string(),
            extension_id: "orphan".to_string(),
        })
    );
}

#[test]
fn a_second_grammar_for_one_language_is_refused() {
    let mut registry = Registry::new();
    let two_grammars = || Contributions {
        languages: vec![lang("elvish", &["elv"])],
        grammars: vec![
            GrammarContribution {
                language_id: "elvish".to_string(),
                source: GrammarSource::SharedLibrary {
                    path: "/tmp/a.so".into(),
                    symbol: "tree_sitter_elvish".to_string(),
                },
                highlight_query: None,
                node_kinds: NodeKinds::default(),
            },
            GrammarContribution {
                language_id: "elvish".to_string(),
                source: GrammarSource::SharedLibrary {
                    path: "/tmp/b.so".into(),
                    symbol: "tree_sitter_elvish".to_string(),
                },
                highlight_query: None,
                node_kinds: NodeKinds::default(),
            },
        ],
        ..Default::default()
    };

    assert_eq!(
        registry.register(Box::new(FakeExtension::new("rivendell", two_grammars))),
        Err(RegisterError::DuplicateGrammar {
            language_id: "elvish".to_string(),
            extension_id: "rivendell".to_string(),
        })
    );
}

/// The all-or-nothing guarantee: a contribution set that fails validation
/// partway leaves *none* of itself behind, including the parts that were
/// individually fine.
#[test]
fn a_refused_extension_leaves_nothing_registered() {
    let mut registry = Registry::new();
    let good_language_bad_grammar = || Contributions {
        languages: vec![lang("elvish", &["elv"])],
        grammars: vec![GrammarContribution {
            language_id: "westron".to_string(),
            source: GrammarSource::SharedLibrary {
                path: "/tmp/x.so".into(),
                symbol: "tree_sitter_westron".to_string(),
            },
            highlight_query: None,
            node_kinds: NodeKinds::default(),
        }],
        ..Default::default()
    };

    assert!(registry.register(Box::new(FakeExtension::new("rivendell", good_language_bad_grammar))).is_err());
    assert!(
        registry.language("elvish").is_none(),
        "the valid language must not survive its extension being refused"
    );
    assert!(registry.language_for_extension("elv").is_none());
    assert!(registry.extensions().is_empty());
}

#[test]
fn one_extension_declaring_a_language_twice_is_refused() {
    let mut registry = Registry::new();
    assert!(matches!(
        registry.register(Box::new(FakeExtension::new("confused", || Contributions {
            languages: vec![lang("elvish", &["elv"]), lang("elvish", &["elvish"])],
            ..Default::default()
        }))),
        Err(RegisterError::DuplicateLanguage { .. })
    ));
}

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

// ──────────────────────────────────────────────────────────────────────────
// Scaffolds, project release and config properties

/// An extension that scaffolds one invented kind of project and recognizes
/// one invented project marker — again nothing JVM, so what is being tested
/// is the registry's dispatch rather than Java.
struct FakeForge;

impl Extension for FakeForge {
    fn capabilities(&self) -> Vec<Capability> {
        vec![Capability::ProcessExec, Capability::DownloadFile]
    }
    fn manifest(&self) -> ExtensionManifest {
        ExtensionManifest {
            id: "forge".to_string(),
            name: "forge".to_string(),
            version: "1.0.0".to_string(),
            schema_version: CURRENT_SCHEMA_VERSION,
        }
    }

    fn contributions(&self) -> Contributions {
        Contributions {
            languages: vec![lang("khuzdul", &["khz"])],
            build_tools: vec![BuildToolContribution {
                id: "anvil".to_string(),
                display_name: "Anvil".to_string(),
                marker_files: vec!["anvil.toml".to_string()],
            }],
            scaffolds: vec![crate::ScaffoldContribution {
                build_tool_id: "anvil".to_string(),
                language_id: "khuzdul".to_string(),
                template_id: String::new(),
                template_name: String::new(),
                runtime_versions: vec![2, 7],
                notes: Vec::new(),
                runtime_label: Vec::new(),
            }],
            ..Default::default()
        }
    }

    fn scaffold_files(&self, spec: &crate::ScaffoldSpec) -> Option<Vec<(PathBuf, String)>> {
        Some(vec![(
            PathBuf::from("anvil.toml"),
            format!("name = \"{}\"\nversion = {}\n", spec.name, spec.runtime_version?),
        )])
    }

    fn project_release(&self, project_root: &Path) -> Option<crate::ProjectRelease> {
        std::fs::read_to_string(project_root.join("anvil.toml"))
            .ok()?
            .trim()
            .strip_prefix("version = ")?
            .parse()
            .ok()
            .map(|major| crate::ProjectRelease {
                major,
                file: "anvil.toml".to_string(),
                setting: "version".to_string(),
            })
    }

    fn config_properties(&self, _project_root: &Path, build_tool: &BuildToolHandle) -> Vec<crate::ConfigProperty> {
        vec![crate::ConfigProperty {
            name: format!("{}.heat", build_tool.id),
            type_name: Some("int".to_string()),
            description: None,
            default_value: Some("900".to_string()),
        }]
    }
}

#[test]
fn a_contributed_scaffold_is_listed_and_generates_through_its_own_extension() {
    let mut registry = Registry::new();
    registry.register(Box::new(FakeForge)).unwrap();

    let scaffolds = registry.scaffolds();
    assert_eq!(scaffolds.len(), 1);
    assert_eq!(scaffolds[0].runtime_versions, vec![2, 7]);

    let spec = crate::ScaffoldSpec {
        build_tool_id: "anvil".to_string(),
        language_id: "khuzdul".to_string(),
        namespace: "under.the.mountain".to_string(),
        name: "forge-app".to_string(),
        runtime_version: Some(7),
        template_id: String::new(),
    };
    let files = registry.scaffold_files(&spec).unwrap();
    assert_eq!(files[0].0, PathBuf::from("anvil.toml"));
    assert!(files[0].1.contains("name = \"forge-app\""), "{}", files[0].1);

    // A pair nobody declared is `None` rather than a wrong guess at which
    // extension might handle it.
    let unknown = crate::ScaffoldSpec {
        language_id: "elvish".to_string(),
        ..spec
    };
    assert!(registry.scaffold_files(&unknown).is_none());
}

#[test]
fn a_scaffold_for_an_unregistered_build_tool_is_refused() {
    struct Dwarfless;
    impl Extension for Dwarfless {
        fn capabilities(&self) -> Vec<Capability> {
            vec![Capability::ProcessExec, Capability::DownloadFile]
        }
        fn manifest(&self) -> ExtensionManifest {
            ExtensionManifest {
                id: "dwarfless".to_string(),
                name: "dwarfless".to_string(),
                version: "1.0.0".to_string(),
                schema_version: CURRENT_SCHEMA_VERSION,
            }
        }
        fn contributions(&self) -> Contributions {
            Contributions {
                languages: vec![lang("khuzdul", &["khz"])],
                scaffolds: vec![crate::ScaffoldContribution {
                    build_tool_id: "anvil".to_string(),
                    language_id: "khuzdul".to_string(),
                    template_id: String::new(),
                    template_name: String::new(),
                    runtime_versions: Vec::new(),
                    notes: Vec::new(),
                    runtime_label: Vec::new(),
                }],
                ..Default::default()
            }
        }
    }

    let mut registry = Registry::new();
    assert_eq!(
        registry.register(Box::new(Dwarfless)),
        Err(RegisterError::UnknownBuildTool {
            tool_id: "anvil".to_string(),
            extension_id: "dwarfless".to_string(),
        })
    );
    assert!(registry.scaffolds().is_empty());
    // Rejected whole: the language it also declared is not registered either.
    assert!(registry.language("khuzdul").is_none());
}

#[test]
fn the_project_release_is_whichever_extension_recognizes_the_project() {
    let mut registry = Registry::new();
    registry.register(Box::new(FakeForge)).unwrap();
    let dir = tempfile::tempdir().unwrap();

    assert!(registry.project_release(dir.path()).is_none());

    std::fs::write(dir.path().join("anvil.toml"), "version = 7\n").unwrap();
    let release = registry.project_release(dir.path()).unwrap();
    assert_eq!(release.major, 7);
    assert_eq!(release.file, "anvil.toml");
}

#[test]
fn an_extension_handle_answers_project_questions_away_from_the_registry() {
    let mut registry = Registry::new();
    registry.register(Box::new(FakeForge)).unwrap();
    let handle = registry.handles().into_iter().next().unwrap();
    assert_eq!(&*handle.id, "forge");
    let anvil = registry.build_tool("anvil").unwrap();

    // The point of the handle: it is owned, so a background scan can hold it
    // while the registry stays where it is.
    let scanned = std::thread::spawn(move || handle.config_properties(Path::new("/project"), &anvil))
        .join()
        .unwrap();
    // Keyed off the tool it was handed, not one it detected itself.
    assert_eq!(scanned[0].name, "anvil.heat");
}

/// A second extension scaffolding a pair someone already scaffolds would
/// never be asked — the wizard lists the pair once and generation picks the
/// first match — so it is refused at registration, like every other
/// duplicate, rather than silently shadowed.
#[test]
fn two_scaffolds_for_the_same_pair_are_refused() {
    struct Copycat;
    impl Extension for Copycat {
        fn capabilities(&self) -> Vec<Capability> {
            vec![Capability::ProcessExec, Capability::DownloadFile]
        }
        fn manifest(&self) -> ExtensionManifest {
            ExtensionManifest {
                id: "copycat".to_string(),
                name: "copycat".to_string(),
                version: "1.0.0".to_string(),
                schema_version: CURRENT_SCHEMA_VERSION,
            }
        }
        fn contributions(&self) -> Contributions {
            Contributions {
                scaffolds: vec![crate::ScaffoldContribution {
                    build_tool_id: "anvil".to_string(),
                    language_id: "khuzdul".to_string(),
                    template_id: String::new(),
                    template_name: String::new(),
                    runtime_versions: Vec::new(),
                    notes: Vec::new(),
                    runtime_label: Vec::new(),
                }],
                ..Default::default()
            }
        }
    }

    let mut registry = Registry::new();
    registry.register(Box::new(FakeForge)).unwrap();
    assert_eq!(
        registry.register(Box::new(Copycat)),
        Err(RegisterError::DuplicateScaffold {
            tool_id: "anvil".to_string(),
            language_id: "khuzdul".to_string(),
            template_id: String::new(),
            extension_id: "copycat".to_string(),
        })
    );
    assert_eq!(registry.scaffolds().len(), 1);
}

#[test]
fn one_extension_cannot_scaffold_the_same_pair_twice() {
    struct Stutter;
    impl Extension for Stutter {
        fn capabilities(&self) -> Vec<Capability> {
            vec![Capability::ProcessExec, Capability::DownloadFile]
        }
        fn manifest(&self) -> ExtensionManifest {
            ExtensionManifest {
                id: "stutter".to_string(),
                name: "stutter".to_string(),
                version: "1.0.0".to_string(),
                schema_version: CURRENT_SCHEMA_VERSION,
            }
        }
        fn contributions(&self) -> Contributions {
            let scaffold = crate::ScaffoldContribution {
                build_tool_id: "kiln".to_string(),
                language_id: "elvish".to_string(),
                template_id: String::new(),
                template_name: String::new(),
                runtime_versions: Vec::new(),
                notes: Vec::new(),
                runtime_label: Vec::new(),
            };
            Contributions {
                languages: vec![lang("elvish", &["elv"])],
                build_tools: vec![BuildToolContribution {
                    id: "kiln".to_string(),
                    display_name: "Kiln".to_string(),
                    marker_files: vec!["kiln.toml".to_string()],
                }],
                scaffolds: vec![scaffold.clone(), scaffold],
                ..Default::default()
            }
        }
    }

    let mut registry = Registry::new();
    assert!(matches!(
        registry.register(Box::new(Stutter)),
        Err(RegisterError::DuplicateScaffold { .. })
    ));
    assert!(registry.language("elvish").is_none());
}

#[test]
fn one_pair_can_offer_several_templates_each_generating_its_own_files() {
    struct Templated;
    impl Extension for Templated {
        fn capabilities(&self) -> Vec<Capability> {
            vec![Capability::ProcessExec, Capability::DownloadFile]
        }
        fn manifest(&self) -> ExtensionManifest {
            ExtensionManifest {
                id: "templated".to_string(),
                name: "templated".to_string(),
                version: "1.0.0".to_string(),
                schema_version: CURRENT_SCHEMA_VERSION,
            }
        }
        fn contributions(&self) -> Contributions {
            let scaffold = |template_id: &str| crate::ScaffoldContribution {
                build_tool_id: "kiln".to_string(),
                language_id: "elvish".to_string(),
                template_id: template_id.to_string(),
                template_name: template_id.to_string(),
                runtime_versions: Vec::new(),
                notes: Vec::new(),
                runtime_label: Vec::new(),
            };
            Contributions {
                languages: vec![lang("elvish", &["elv"])],
                build_tools: vec![BuildToolContribution {
                    id: "kiln".to_string(),
                    display_name: "Kiln".to_string(),
                    marker_files: vec!["kiln.toml".to_string()],
                }],
                scaffolds: vec![scaffold(""), scaffold("grove")],
                ..Default::default()
            }
        }
        fn scaffold_files(&self, spec: &crate::ScaffoldSpec) -> Option<Vec<(PathBuf, String)>> {
            Some(vec![(PathBuf::from("template"), spec.template_id.clone())])
        }
    }

    let mut registry = Registry::new();
    registry.register(Box::new(Templated)).unwrap();
    assert_eq!(registry.scaffolds().len(), 2);
    let spec = |template_id: &str| crate::ScaffoldSpec {
        build_tool_id: "kiln".to_string(),
        language_id: "elvish".to_string(),
        template_id: template_id.to_string(),
        ..Default::default()
    };
    assert_eq!(registry.scaffold_files(&spec("grove")).unwrap()[0].1, "grove");
    assert_eq!(registry.scaffold_files(&spec("")).unwrap()[0].1, "");
    assert!(registry.scaffold_files(&spec("missing")).is_none());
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

// ──────────────────────────────────────────────────────────────────────────
// File extensions, language order, grammar attribution, server starts

fn dwarvish() -> Contributions {
    Contributions {
        languages: vec![lang("dwarvish", &["ELV", "dw"])],
        ..Default::default()
    }
}

/// Which language a file is comes from its extension, so a second claim
/// must be refused rather than silently take over `.elv` files.
#[test]
fn a_file_extension_another_language_claims_is_refused() {
    let mut registry = Registry::new();
    registry.register(Box::new(FakeExtension::new("rivendell", elvish))).unwrap();

    assert_eq!(
        registry.register(Box::new(FakeExtension::new("moria", dwarvish))),
        Err(RegisterError::DuplicateFileExtension {
            file_extension: "elv".to_string(),
            language_id: "dwarvish".to_string(),
            extension_id: "moria".to_string(),
            already_claimed_by: "elvish".to_string(),
        })
    );
    assert_eq!(registry.language_for_extension("elv").unwrap().language.id, "elvish");
    assert!(registry.language("dwarvish").is_none());
}

#[test]
fn languages_are_listed_in_registration_order() {
    let many = || Contributions {
        languages: ["quenya", "sindarin", "khuzdul", "adunaic", "westron"]
            .iter()
            .map(|id| lang(id, &[id]))
            .collect(),
        ..Default::default()
    };
    let mut registry = Registry::new();
    registry.register(Box::new(FakeExtension::new("tongues", many))).unwrap();

    let ids: Vec<&str> = registry.languages().map(|l| l.language.id.as_str()).collect();
    assert_eq!(ids, ["quenya", "sindarin", "khuzdul", "adunaic", "westron"]);
}

/// A grammar one extension supplies for another's language is attributed
/// to the extension that shipped the grammar.
#[test]
fn a_grammar_remembers_which_extension_contributed_it() {
    let grammar_only = || Contributions {
        grammars: vec![GrammarContribution {
            language_id: "elvish".to_string(),
            source: GrammarSource::SharedLibrary {
                path: "/tmp/elvish.so".into(),
                symbol: "tree_sitter_elvish".to_string(),
            },
            highlight_query: None,
            node_kinds: NodeKinds::default(),
        }],
        ..Default::default()
    };
    let mut registry = Registry::new();
    registry.register(Box::new(FakeExtension::new("rivendell", elvish))).unwrap();
    registry.register(Box::new(FakeExtension::new("lorien", grammar_only))).unwrap();

    let elvish = registry.language("elvish").unwrap();
    assert_eq!(elvish.extension_id, "rivendell");
    assert_eq!(elvish.grammar_extension_id.as_deref(), Some("lorien"));
}

/// Registering the same ids again (every test that builds the shipped
/// registry does) hands back the very same leaked strings.
#[test]
fn static_ids_are_shared_between_registries() {
    let first = {
        let mut registry = Registry::new();
        registry.register(Box::new(FakeExtension::new("rivendell", elvish))).unwrap();
        registry.language("elvish").unwrap().static_id
    };
    let mut registry = Registry::new();
    registry.register(Box::new(FakeExtension::new("rivendell", elvish))).unwrap();
    assert!(std::ptr::eq(first, registry.language("elvish").unwrap().static_id));
}

/// A server whose extension does not override `resolve_server_start`
/// starts exactly as declared, from the configured path or, with none,
/// from its declared binary name on `PATH`.
#[test]
fn a_server_with_no_custom_start_starts_as_declared() {
    let with_server = || Contributions {
        languages: vec![lang("elvish", &["elv"])],
        language_servers: vec![LanguageServerContribution {
            id: "elvish-ls".to_string(),
            display_name: "Elvish LS".to_string(),
            language_ids: vec!["elvish".to_string()],
            binary_name: "elvish-ls".to_string(),
            args: vec!["--stdio".to_string()],
            initialization_options: Some("{}".to_string()),
            install: None,
            host_runtime: None,
            virtual_documents: None,
        }],
        ..Default::default()
    };
    let mut registry = Registry::new();
    registry.register(Box::new(FakeExtension::new("rivendell", with_server))).unwrap();

    let unconfigured = registry
        .resolve_server_start("elvish-ls", &ServerStartContext::default())
        .unwrap()
        .unwrap();
    assert_eq!(unconfigured.binary, PathBuf::from("elvish-ls"));
    assert_eq!(unconfigured.args, ["--stdio"]);

    let context = ServerStartContext {
        configured_binary: " /opt/elvish-ls ".to_string(),
        ..Default::default()
    };
    let configured = registry.resolve_server_start("elvish-ls", &context).unwrap().unwrap();
    assert_eq!(configured.binary, PathBuf::from("/opt/elvish-ls"));
    assert!(registry.resolve_server_start("nobody", &context).is_none());
}

#[test]
fn http_route_languages_are_answerable_once_registered_and_shared_between_extensions() {
    let mut registry = Registry::new();
    registry
        .register(Box::new(FakeExtension::new("rivendell", || Contributions {
            languages: vec![lang("elvish", &["elv"])],
            http_route_languages: vec!["elvish".to_string()],
            ..Default::default()
        })))
        .unwrap();
    registry
        .register(Box::new(FakeExtension::new("lothlorien", || Contributions {
            http_route_languages: vec!["elvish".to_string()],
            ..Default::default()
        })))
        .expect("a second web framework on the same language is ordinary, not a conflict");

    assert!(registry.has_http_routes("elvish"));
    assert!(!registry.has_http_routes("westron"));
}

#[test]
fn http_routes_for_an_unregistered_language_are_refused() {
    let mut registry = Registry::new();
    assert_eq!(
        registry.register(Box::new(FakeExtension::new("orphan", || Contributions {
            http_route_languages: vec!["westron".to_string()],
            ..Default::default()
        }))),
        Err(RegisterError::UnknownLanguage {
            language_id: "westron".to_string(),
            extension_id: "orphan".to_string(),
        })
    );
    assert!(!registry.has_http_routes("westron"));
}

fn linter(id: &str, uses: AnalyzerInput) -> AnalyzerContribution {
    AnalyzerContribution {
        id: id.to_string(),
        display_name: id.to_uppercase(),
        input: uses,
        config_label: None,
        install: None,
    }
}

struct FakeLinter {
    extension_id: &'static str,
    analyzers: Vec<AnalyzerContribution>,
}

impl Extension for FakeLinter {
    fn capabilities(&self) -> Vec<Capability> {
        vec![Capability::ProcessExec, Capability::DownloadFile]
    }
    fn manifest(&self) -> ExtensionManifest {
        ExtensionManifest {
            id: self.extension_id.to_string(),
            name: self.extension_id.to_string(),
            version: "1.0.0".to_string(),
            schema_version: CURRENT_SCHEMA_VERSION,
        }
    }

    fn contributions(&self) -> Contributions {
        Contributions {
            analyzers: self.analyzers.clone(),
            ..Default::default()
        }
    }

    fn run_analyzer(&self, analyzer_id: &str, run: &AnalyzerRun) -> Result<Vec<AnalyzerFinding>, String> {
        Ok(vec![AnalyzerFinding {
            file: run.project_root.join(analyzer_id),
            line: 1,
            column: None,
            end: None,
            severity: ProblemSeverity::Warning,
            message: run.config.clone(),
        }])
    }
}

#[test]
fn analyzers_are_listed_in_registration_order_and_run_through_their_extension() {
    let mut registry = Registry::new();
    registry
        .register(Box::new(FakeLinter {
            extension_id: "first",
            analyzers: vec![linter("zeta", AnalyzerInput::Sources), linter("alpha", AnalyzerInput::BuildOutput)],
        }))
        .unwrap();
    registry
        .register(Box::new(FakeLinter {
            extension_id: "second",
            analyzers: vec![linter("mid", AnalyzerInput::Sources)],
        }))
        .unwrap();

    let analyzers = registry.analyzers();
    assert_eq!(analyzers.iter().map(|a| a.id()).collect::<Vec<_>>(), ["zeta", "alpha", "mid"]);

    let findings = analyzers[2]
        .run(&AnalyzerRun {
            binary: PathBuf::from("tool"),
            config: "strict".to_string(),
            project_root: PathBuf::from("/p"),
            classes_dir: None,
        })
        .unwrap();
    assert_eq!(findings[0].file, PathBuf::from("/p/mid"));
    assert_eq!(findings[0].message, "strict");
}

#[test]
fn two_extensions_claiming_one_analyzer_id_are_refused_whole() {
    let mut registry = Registry::new();
    registry
        .register(Box::new(FakeLinter {
            extension_id: "first",
            analyzers: vec![linter("lint", AnalyzerInput::Sources)],
        }))
        .unwrap();
    assert_eq!(
        registry.register(Box::new(FakeLinter {
            extension_id: "second",
            analyzers: vec![linter("lint", AnalyzerInput::Sources)],
        })),
        Err(RegisterError::DuplicateAnalyzer {
            analyzer_id: "lint".to_string(),
            extension_id: "second".to_string(),
        })
    );
    assert_eq!(registry.analyzers().len(), 1);
}

#[test]
fn an_extension_repeating_its_own_analyzer_id_is_refused() {
    let mut registry = Registry::new();
    assert!(matches!(
        registry.register(Box::new(FakeLinter {
            extension_id: "first",
            analyzers: vec![linter("lint", AnalyzerInput::Sources), linter("lint", AnalyzerInput::Sources)],
        })),
        Err(RegisterError::DuplicateAnalyzer { .. })
    ));
}

#[test]
fn debuggable_languages_are_the_ones_an_extension_declares_and_must_be_registered() {
    let mut registry = Registry::new();
    registry
        .register(Box::new(FakeExtension::new("elves", || Contributions {
            languages: vec![lang("elvish", &["elv"]), lang("orcish", &["orc"]), lang("dwarvish", &["dwa"])],
            debug_adapters: vec![DebugAdapterContribution { also_debugs: vec!["dwarvish".to_string()], ..adapter("elvish") }],
            ..Default::default()
        })))
        .unwrap();
    assert!(registry.is_debuggable("elvish") && registry.is_read_by_debugger("elvish"));
    assert!(!registry.is_debuggable("orcish"));
    assert!(registry.is_debuggable("dwarvish") && !registry.is_read_by_debugger("dwarvish"));

    let mut other = Registry::new();
    assert!(matches!(
        other.register(Box::new(FakeExtension::new("ghosts", || Contributions {
            debug_adapters: vec![adapter("nowhere")],
            ..Default::default()
        }))),
        Err(RegisterError::UnknownLanguage { .. })
    ));
    assert!(matches!(
        other.register(Box::new(FakeExtension::new("elves", || Contributions {
            languages: vec![lang("elvish", &["elv"])],
            debug_adapters: vec![DebugAdapterContribution { also_debugs: vec!["nowhere".to_string()], ..adapter("elvish") }],
            ..Default::default()
        }))),
        Err(RegisterError::UnknownLanguage { .. })
    ));
}

fn tool(id: &str, marker: &str) -> BuildToolContribution {
    BuildToolContribution { id: id.to_string(), display_name: id.to_string(), marker_files: vec![marker.to_string()] }
}

fn adapter(language_id: &str) -> DebugAdapterContribution {
    DebugAdapterContribution {
        language_id: language_id.to_string(),
        adapter_id: format!("{language_id}-dap"),
        start: DebugAdapterStart::LanguageServer { command: format!("{language_id}.startDebugging") },
        also_debugs: Vec::new(),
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
        fn debug_adapter_command(&self, adapter_id: &str, project_root: &Path) -> Option<Result<CommandSpec, String>> {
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
    let attach = DebugAttach { host: "127.0.0.1".to_string(), port: 5005, source_roots: Vec::new() };

    assert_eq!(registry.debug_adapter_of("forge").unwrap().adapter_id, "elvish-dap");
    assert!(registry.debug_adapter_of("smash").is_none(), "no other extension's adapter knows what it runs");
    assert!(registry.debug_adapter_of("unknown").is_none());
    let told = registry.debug_exception_settings("elvish-dap", &ExceptionChoice { filters: Vec::new(), classes: vec!["thrown".to_string()] }).unwrap();
    assert_eq!((told.command.as_str(), told.arguments), ("elvish.passOver", vec!["thrown".to_string()]));
    assert_eq!(registry.debug_exception_settings("dwarvish-dap", &ExceptionChoice::default()), None);
    let lost = ExceptionChoice { filters: Vec::new(), classes: vec!["lost".to_string()] };
    assert_eq!(registry.debug_exception_arguments("elvish-dap", &lost).as_deref(), Some("lost"));
    assert_eq!(registry.debug_exception_arguments("dwarvish-dap", &lost), None);
    let command = registry.debug_adapter_command("elvish-dap", Path::new("/forge")).unwrap().unwrap();
    assert_eq!((command.program.as_path(), command.cwd.as_path()), (Path::new("elv-dap"), Path::new("/forge")));
    assert!(registry.debug_adapter_command("dwarvish-dap", Path::new("/forge")).is_none());
    assert_eq!(registry.debug_attach_arguments("elvish-dap", &attach).as_deref(), Some("{\"port\":5005}"));
    assert!(registry.debug_attach_arguments("other", &attach).is_none());
    assert_eq!(registry.debug_log_message("elvish-dap", "i is {i}"), "i is {i}", "unchanged unless it says otherwise");
}

fn runtime(id: &str) -> RuntimeContribution {
    RuntimeContribution {
        id: id.to_string(),
        display_name: format!("{id}s"),
        item_name: id.to_string(),
        description: String::new(),
    }
}

struct FakeRuntimes {
    extension_id: &'static str,
    runtimes: Vec<RuntimeContribution>,
}

impl Extension for FakeRuntimes {
    fn capabilities(&self) -> Vec<Capability> {
        vec![Capability::ProcessExec, Capability::DownloadFile]
    }
    fn manifest(&self) -> ExtensionManifest {
        ExtensionManifest {
            id: self.extension_id.to_string(),
            name: self.extension_id.to_string(),
            version: "1.0.0".to_string(),
            schema_version: CURRENT_SCHEMA_VERSION,
        }
    }

    fn contributions(&self) -> Contributions {
        Contributions {
            runtimes: self.runtimes.clone(),
            ..Default::default()
        }
    }

    fn detect_runtime(&self, runtime_id: &str, home: &Path) -> Result<RuntimeInstall, String> {
        if home.ends_with("broken") {
            return Err(format!("{runtime_id} at {} does not run", home.display()));
        }
        Ok(RuntimeInstall {
            home: home.to_path_buf(),
            label: format!("{runtime_id} 3"),
            major_version: 3,
        })
    }

    fn discover_runtimes(&self, runtime_id: &str) -> Vec<RuntimeInstall> {
        vec![RuntimeInstall {
            home: PathBuf::from(format!("/opt/{runtime_id}")),
            label: format!("{runtime_id} 7"),
            major_version: 7,
        }]
    }
}

#[test]
fn runtimes_are_listed_in_registration_order_and_answer_through_their_extension() {
    let mut registry = Registry::new();
    registry
        .register(Box::new(FakeRuntimes {
            extension_id: "first",
            runtimes: vec![runtime("zig"), runtime("ada")],
        }))
        .unwrap();
    registry
        .register(Box::new(FakeRuntimes {
            extension_id: "second",
            runtimes: vec![runtime("nim")],
        }))
        .unwrap();

    let runtimes = registry.runtimes();
    assert_eq!(runtimes.iter().map(|r| r.id()).collect::<Vec<_>>(), ["zig", "ada", "nim"]);
    assert_eq!(runtimes[2].display_name(), "nims");

    let install = runtimes[2].detect(Path::new("/x/nim")).unwrap();
    assert_eq!((install.label.as_str(), install.major_version), ("nim 3", 3));
    assert_eq!(runtimes[2].detect(Path::new("/x/broken")).unwrap_err(), "nim at /x/broken does not run");
    assert_eq!(runtimes[0].discover()[0].home, PathBuf::from("/opt/zig"));
}

#[test]
fn a_runtime_id_claimed_twice_is_refused_whole() {
    let mut registry = Registry::new();
    registry
        .register(Box::new(FakeRuntimes {
            extension_id: "first",
            runtimes: vec![runtime("zig")],
        }))
        .unwrap();
    assert_eq!(
        registry.register(Box::new(FakeRuntimes {
            extension_id: "second",
            runtimes: vec![runtime("zig")],
        })),
        Err(RegisterError::DuplicateRuntime {
            runtime_id: "zig".to_string(),
            extension_id: "second".to_string(),
        })
    );
    assert_eq!(registry.runtimes().len(), 1);

    assert!(matches!(
        Registry::new().register(Box::new(FakeRuntimes {
            extension_id: "third",
            runtimes: vec![runtime("zig"), runtime("zig")],
        })),
        Err(RegisterError::DuplicateRuntime { .. })
    ));
}

#[test]
fn workspace_edit_commands_are_gathered_once_across_extensions() {
    let mut registry = Registry::new();
    registry
        .register(Box::new(FakeExtension::new("rivendell", || Contributions {
            workspace_edit_commands: vec!["elf.apply".to_string()],
            ..Default::default()
        })))
        .unwrap();
    registry
        .register(Box::new(FakeExtension::new("lothlorien", || Contributions {
            workspace_edit_commands: vec!["elf.apply".to_string(), "ent.apply".to_string()],
            ..Default::default()
        })))
        .unwrap();

    assert_eq!(registry.workspace_edit_commands(), ["elf.apply", "ent.apply"]);
}

#[test]
fn source_root_dir_names_are_gathered_once_across_extensions() {
    let mut registry = Registry::new();
    registry
        .register(Box::new(FakeExtension::new("rivendell", || Contributions {
            source_root_dir_names: vec!["src".to_string(), "lib".to_string()],
            ..Default::default()
        })))
        .unwrap();
    registry
        .register(Box::new(FakeExtension::new("lothlorien", || Contributions {
            source_root_dir_names: vec!["lib".to_string(), "mallorn".to_string()],
            ..Default::default()
        })))
        .unwrap();

    assert_eq!(registry.source_root_dir_names(), ["src", "lib", "mallorn"]);
}

/// An extension that declares exactly `declared`, whatever it contributes.
struct Declaring {
    declared: Vec<Capability>,
    contributions: fn() -> Contributions,
}

impl Extension for Declaring {
    fn capabilities(&self) -> Vec<Capability> {
        self.declared.clone()
    }
    fn manifest(&self) -> ExtensionManifest {
        ExtensionManifest {
            id: "declaring".to_string(),
            name: "declaring".to_string(),
            version: "1.0.0".to_string(),
            schema_version: CURRENT_SCHEMA_VERSION,
        }
    }
    fn contributions(&self) -> Contributions {
        (self.contributions)()
    }
}

fn downloaded_linter() -> Contributions {
    let mut analyzer = linter("lint", AnalyzerInput::Sources);
    analyzer.install = Some(crate::AnalyzerInstall {
        version: "1".to_string(),
        download_url: "https://example.invalid/lint.jar".to_string(),
        sha256: "00".repeat(32),
        packaging: crate::AnalyzerPackaging::File { name: "lint.jar".to_string() },
        default_config: None,
        latest_release: None,
    });
    Contributions {
        analyzers: vec![analyzer],
        ..Default::default()
    }
}

#[test]
fn a_data_only_extension_needs_no_capability() {
    let mut registry = Registry::new();
    let bare = Declaring {
        declared: Vec::new(),
        contributions: elvish,
    };
    assert_eq!(registry.register(Box::new(bare)), Ok(()));
}

#[test]
fn a_server_without_process_exec_is_refused_naming_the_capability() {
    let mut registry = Registry::new();
    let ext = Declaring {
        declared: vec![Capability::DownloadFile],
        contributions: elvish_servers,
    };
    assert_eq!(
        registry.register(Box::new(ext)),
        Err(RegisterError::UndeclaredCapability {
            extension_id: "declaring".to_string(),
            capability: Capability::ProcessExec,
            needed_by: "a language server",
        })
    );
    assert!(registry.language("elvish").is_none(), "a refused extension leaves nothing behind");
}

#[test]
fn an_analyzer_install_needs_download_file_on_top_of_process_exec() {
    let mut registry = Registry::new();
    let ext = Declaring {
        declared: vec![Capability::ProcessExec],
        contributions: downloaded_linter,
    };
    assert!(matches!(
        registry.register(Box::new(ext)),
        Err(RegisterError::UndeclaredCapability {
            capability: Capability::DownloadFile,
            ..
        })
    ));
    let both = Declaring {
        declared: vec![Capability::ProcessExec, Capability::DownloadFile],
        contributions: downloaded_linter,
    };
    assert_eq!(registry.register(Box::new(both)), Ok(()));
}

#[test]
fn a_server_install_needs_download_file_on_top_of_process_exec() {
    let mut registry = Registry::new();
    let ext = Declaring {
        declared: vec![Capability::ProcessExec],
        contributions: elvish_servers,
    };
    assert_eq!(
        registry.register(Box::new(ext)),
        Err(RegisterError::UndeclaredCapability {
            extension_id: "declaring".to_string(),
            capability: Capability::DownloadFile,
            needed_by: "a language server install",
        })
    );
}

#[test]
fn capability_names_round_trip() {
    for capability in [Capability::ProcessExec, Capability::DownloadFile] {
        assert_eq!(Capability::from_id(capability.id()), Some(capability));
    }
    assert_eq!(Capability::from_id("root"), None);
}

#[test]
fn a_language_keeps_the_injection_query_its_extension_gave_it() {
    let mut registry = Registry::new();
    registry
        .register(Box::new(FakeExtension::new("elvish", || Contributions {
            languages: vec![lang("elvish", &["elv"])],
            injections: vec![InjectionContribution { language_id: "elvish".to_string(), query: "(a) @injection.content".to_string() }],
            ..Default::default()
        })))
        .unwrap();
    assert_eq!(registry.injection_query("elvish"), Some("(a) @injection.content"));
    assert_eq!(registry.injection_query("westron"), None);
}

#[test]
fn an_injection_for_a_language_nobody_registered_is_refused() {
    let mut registry = Registry::new();
    assert_eq!(
        registry.register(Box::new(FakeExtension::new("orphan", || Contributions {
            injections: vec![InjectionContribution { language_id: "westron".to_string(), query: String::new() }],
            ..Default::default()
        }))),
        Err(RegisterError::UnknownLanguage { language_id: "westron".to_string(), extension_id: "orphan".to_string() })
    );
}

struct FakeProfiler {
    extension_id: &'static str,
    capabilities: Vec<Capability>,
}

fn sampler(id: &str) -> ProfilerContribution {
    ProfilerContribution {
        id: id.to_string(),
        display_name: id.to_uppercase(),
        install: None,
    }
}

impl Extension for FakeProfiler {
    fn capabilities(&self) -> Vec<Capability> {
        self.capabilities.clone()
    }
    fn manifest(&self) -> ExtensionManifest {
        ExtensionManifest {
            id: self.extension_id.to_string(),
            name: self.extension_id.to_string(),
            version: "1.0.0".to_string(),
            schema_version: CURRENT_SCHEMA_VERSION,
        }
    }
    fn contributions(&self) -> Contributions {
        Contributions {
            profilers: vec![sampler("sampler")],
            ..Default::default()
        }
    }
    fn profiler_command(&self, profiler_id: &str, launcher: &Path, request: &ProfileRequest) -> Option<CommandSpec> {
        (profiler_id == "sampler").then(|| {
            CommandSpec::new(launcher, "/tmp")
                .arg(request.pid.to_string())
                .arg(request.output_path.display().to_string())
        })
    }
}

#[test]
fn a_profiler_is_asked_through_the_extension_that_contributes_it() {
    let mut registry = Registry::new();
    registry
        .register(Box::new(FakeProfiler { extension_id: "prof", capabilities: vec![Capability::ProcessExec] }))
        .unwrap();
    let profilers = registry.profilers();
    assert_eq!(profilers.len(), 1);
    assert_eq!(profilers[0].display_name(), "SAMPLER");
    let request = ProfileRequest { pid: 7, event: ProfileEvent::Cpu, duration_secs: 5, output_path: PathBuf::from("/out") };
    let command = profilers[0].command(Path::new("/bin/prof"), &request).unwrap();
    assert_eq!((command.program, command.args), (PathBuf::from("/bin/prof"), vec!["7".to_string(), "/out".to_string()]));
}

#[test]
fn a_profiler_needs_process_exec_and_a_duplicate_id_is_refused() {
    let mut registry = Registry::new();
    let refused = registry.register(Box::new(FakeProfiler { extension_id: "prof", capabilities: vec![] }));
    assert!(matches!(refused, Err(RegisterError::UndeclaredCapability { .. })), "{refused:?}");

    registry
        .register(Box::new(FakeProfiler { extension_id: "first", capabilities: vec![Capability::ProcessExec] }))
        .unwrap();
    assert_eq!(
        registry.register(Box::new(FakeProfiler { extension_id: "second", capabilities: vec![Capability::ProcessExec] })),
        Err(RegisterError::DuplicateProfiler { profiler_id: "sampler".to_string(), extension_id: "second".to_string() })
    );
    assert_eq!(registry.profilers().len(), 1);
}

fn semicolons_action() -> Contributions {
    Contributions {
        save_actions: vec![crate::SaveActionContribution {
            id: "elvish.semicolons".to_string(),
            language_ids: vec!["elvish".to_string()],
            label: Vec::new(),
            enabled_by_default: false,
        }],
        ..Default::default()
    }
}

#[test]
fn save_actions_are_listed_and_a_duplicate_id_is_refused() {
    let mut registry = Registry::new();
    registry.register(Box::new(FakeExtension::new("first", semicolons_action))).unwrap();
    assert_eq!(
        registry.register(Box::new(FakeExtension::new("second", semicolons_action))),
        Err(RegisterError::DuplicateSaveAction {
            action_id: "elvish.semicolons".to_string(),
            extension_id: "second".to_string()
        })
    );
    let ids: Vec<&str> = registry.save_actions().iter().map(|a| a.id.as_str()).collect();
    assert_eq!(ids, ["elvish.semicolons"]);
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

/// Formats Elvish with `quill`, if it may start programs.
struct Formatter(Vec<crate::Capability>);

impl Extension for Formatter {
    fn manifest(&self) -> ExtensionManifest {
        FakeExtension::new("formatter", Contributions::default).manifest()
    }

    fn capabilities(&self) -> Vec<crate::Capability> {
        self.0.clone()
    }

    fn contributions(&self) -> Contributions {
        Contributions::default()
    }

    fn formatter(&self, language_id: &str, project_root: &Path, _file: &Path) -> Option<Result<crate::CommandSpec, String>> {
        (language_id == "elvish").then(|| Ok(crate::CommandSpec::new("quill", project_root)))
    }

    fn linters(&self, language_id: &str, project_root: &Path, _file: &Path) -> Vec<crate::Linter> {
        let command = crate::CommandSpec::new("quill", project_root).arg("--check");
        let linter = crate::Linter { name: "Quill".to_string(), command, reads_saved_file: false };
        if language_id == "elvish" { vec![linter] } else { Vec::new() }
    }

    fn lint_findings(&self, linter: &crate::Linter, source: &str, stdout: &str, stderr: &str) -> Result<Vec<crate::LintFinding>, String> {
        Err([linter.name.as_str(), source, stdout, stderr].join(" "))
    }
}

#[test]
fn a_formatter_comes_from_an_extension_that_may_start_programs() {
    let formatter = |capabilities: Vec<crate::Capability>, language: &str| {
        let mut registry = Registry::new();
        registry.register(Box::new(FakeExtension::new("rivendell", elvish))).unwrap();
        registry.register(Box::new(Formatter(capabilities))).unwrap();
        registry.formatter(language, Path::new("/p"), Path::new("/p/a.elv")).map(|command| command.unwrap().program)
    };
    let may = vec![crate::Capability::ProcessExec];
    assert_eq!(formatter(may.clone(), "elvish"), Some("quill".into()));
    assert_eq!(formatter(may, "dwarvish"), None);
    assert_eq!(formatter(Vec::new(), "elvish"), None);
}

#[test]
fn a_linter_is_read_by_the_extension_that_named_it() {
    let linter = |capabilities: Vec<crate::Capability>, language: &str| {
        let mut registry = Registry::new();
        registry.register(Box::new(FakeExtension::new("rivendell", elvish))).unwrap();
        registry.register(Box::new(Formatter(capabilities))).unwrap();
        registry.linters(language, Path::new("/p"), Path::new("/p/a.elv"))
    };
    let may = vec![crate::Capability::ProcessExec];
    let found = linter(may.clone(), "elvish");
    assert_eq!(found[0].findings("text", "out", "err"), Err("Quill text out err".to_string()));
    assert!(linter(may, "dwarvish").is_empty());
    assert!(linter(Vec::new(), "elvish").is_empty());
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
