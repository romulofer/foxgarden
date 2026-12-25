//! New projects.

use std::path::{Path, PathBuf};

use super::lang;
use crate::registry::*;
use crate::{
    BuildToolContribution, BuildToolHandle, CURRENT_SCHEMA_VERSION, Capability, Contributions, Extension,
    ExtensionManifest,
};

// ──────────────────────────────────────────────────────────────────────────
// Scaffolds, project release and config properties

/// An extension that scaffolds one invented kind of project and recognizes
/// one invented project marker — again nothing JVM, so what is being tested
/// is the registry's dispatch rather than Java.
pub(super) struct FakeForge;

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
                has_namespace: true,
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
                    has_namespace: true,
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
                    has_namespace: true,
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
                has_namespace: true,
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
                has_namespace: true,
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
