#[path = "registry_test/analyzers_test.rs"]
mod analyzers_test;
#[path = "registry_test/build_tools_test.rs"]
mod build_tools_test;
#[path = "registry_test/capabilities_test.rs"]
mod capabilities_test;
#[path = "registry_test/runtimes_test.rs"]
mod runtimes_test;
#[path = "registry_test/scaffolds_test.rs"]
mod scaffolds_test;
#[path = "registry_test/servers_test.rs"]
mod servers_test;

use super::*;
use crate::{
    ComponentMapContribution, DebugAdapterContribution, FilenamePattern, GrammarSource, InjectionContribution, LanguageContribution, NodeKinds,
};

use crate::{
    CURRENT_SCHEMA_VERSION, Capability, Contributions, Extension, ExtensionManifest, GrammarContribution,
    OLDEST_SUPPORTED_SCHEMA_VERSION,
};

use build_tools_test::adapter;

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
fn components_are_looked_for_only_in_the_languages_declared_for_them() {
    let map = |id: &str| ComponentMapContribution { language_ids: vec![id.to_string()], name: Vec::new() };
    let mut registry = Registry::new();
    registry.register(Box::new(FakeExtension::new("rivendell", || Contributions {
        languages: vec![lang("elvish", &["elv"])],
        component_maps: vec![ComponentMapContribution { language_ids: vec!["elvish".to_string()], name: Vec::new() }],
        ..Default::default()
    }))).unwrap();

    assert!(registry.has_components("elvish"));
    assert_eq!(registry.component_maps(), [map("elvish")]);
    assert!(!registry.has_components("westron"));
    let orphan = registry.register(Box::new(FakeExtension::new("orphan", || Contributions {
        component_maps: vec![ComponentMapContribution { language_ids: vec!["westron".to_string()], name: Vec::new() }],
        ..Default::default()
    })));
    assert!(matches!(orphan, Err(RegisterError::UnknownLanguage { .. })));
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
