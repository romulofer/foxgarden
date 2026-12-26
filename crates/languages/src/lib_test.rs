use super::*;
use std::path::Path;

#[test]
fn every_shipped_extension_registers_without_conflicting() {
    let registry = builtin_registry();
    let ids: Vec<&str> = registry.extensions().iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, vec!["spring", "kmp", "python", "ts", "svelte", "lua", "love2d", "file-types", "markdown", "json", "shell"]);
    assert_eq!(registry.languages().count(), 22);
}

/// The six languages the closed `fg_core::Language` enum used to hardcode,
/// resolved the way they were before Phase 2 — same extensions, same
/// display names.
#[test]
fn every_language_the_old_enum_had_still_resolves_by_extension() {
    let registry = builtin_registry();
    for (ext, id, display) in [
        ("java", "java", "Java"),
        ("kt", "kotlin", "Kotlin"),
        ("properties", "properties", "Properties"),
        ("yml", "yaml", "YAML"),
        ("yaml", "yaml", "YAML"),
        ("xml", "xml", "XML"),
        ("dockerfile", "dockerfile", "Dockerfile"),
    ] {
        let found = registry
            .language_for_extension(ext)
            .unwrap_or_else(|| panic!("no language for .{ext}"));
        assert_eq!(found.language.id, id, ".{ext}");
        assert_eq!(found.language.display_name, display, ".{ext}");
    }
}

#[test]
fn a_dockerfile_resolves_by_name_in_all_three_spellings() {
    let registry = builtin_registry();
    for name in ["Dockerfile", "dockerfile", "Dockerfile.dev", "dev.Dockerfile"] {
        assert_eq!(
            registry
                .language_for_path(Path::new(name))
                .map(|l| l.language.id.as_str()),
            Some("dockerfile"),
            "{name}"
        );
    }
}

/// The precedence rule `Document::open` used to own: a real extension wins
/// over a filename pattern, so a backup file is whatever its actual
/// extension says rather than being read as a Dockerfile.
#[test]
fn an_extension_match_beats_a_filename_pattern() {
    let registry = builtin_registry();
    assert!(
        registry.language_for_path(Path::new("notes.dockerfile.bak")).is_none(),
        "a .bak file must not be mistaken for a Dockerfile"
    );
    assert_eq!(
        registry
            .language_for_path(Path::new("src/main/java/Main.java"))
            .map(|l| l.language.id.as_str()),
        Some("java")
    );
}

#[test]
fn an_unknown_file_type_resolves_to_nothing() {
    let registry = builtin_registry();
    assert!(registry.language_for_path(Path::new("notes.txt")).is_none());
    assert!(registry.language_for_path(Path::new("archive.tar.gz")).is_none());
}

/// Names that merely sit near a Dockerfile must not be read as one — the
/// `README`/`docker-compose.yml` cases the old `Language::from_filename`
/// guarded, kept here now that the recognition moved into the registry.
#[test]
fn an_unrelated_filename_is_not_mistaken_for_a_dockerfile() {
    let registry = builtin_registry();
    assert!(registry.language_for_path(Path::new("README")).is_none());
    assert_eq!(
        registry
            .language_for_path(Path::new("docker-compose.yml"))
            .map(|l| l.language.id.as_str()),
        Some("yaml"),
        "a compose file is YAML, not a Dockerfile"
    );
}

/// Every shipped language arrives with something to parse it with. This is
/// the claim Phase 3 moved out of `crates/syntax`: before, a language's
/// grammar was a `match` arm in the editor, so the two could not disagree;
/// now they are separate declarations, and a language contributed without
/// its grammar would open files that silently never highlight or fold.
#[test]
fn every_shipped_language_contributes_a_grammar_and_a_highlight_query() {
    let registry = builtin_registry();
    for language in registry.languages() {
        let id = &language.language.id;
        let grammar = registry
            .grammar(id)
            .unwrap_or_else(|| panic!("{id} ships without a grammar"));
        assert!(
            grammar.highlight_query.as_ref().is_some_and(|q| !q.trim().is_empty()),
            "{id} ships without a highlight query"
        );
    }
}

/// The JVM languages and the general file types come from different
/// extensions — the split this crate exists to make. `spring` is no longer
/// even in this repository (`../spring-foxgarden`); what keeps it wired in
/// is the path dependency in this crate's `Cargo.toml` and nothing else.
#[test]
fn jvm_languages_and_file_types_come_from_different_extensions() {
    let registry = builtin_registry();
    assert_eq!(registry.language("java").unwrap().extension_id, "spring");
    assert_eq!(registry.language("kotlin").unwrap().extension_id, "spring");
    assert_eq!(registry.language("python").unwrap().extension_id, "python");
    assert_eq!(registry.language("lua").unwrap().extension_id, "lua");
    for web in ["javascript", "typescript", "typescriptreact", "html", "css"] {
        assert_eq!(registry.language(web).unwrap().extension_id, "ts", "{web}");
    }
    assert_eq!(registry.language("svelte").unwrap().extension_id, "svelte");
    assert_eq!(registry.language("yaml").unwrap().extension_id, "file-types");
    assert_eq!(registry.language("dockerfile").unwrap().extension_id, "file-types");
}

#[test]
fn shipped_extensions_are_listed_in_registration_order() {
    let ids: Vec<String> = shipped_extensions().into_iter().map(|e| e.manifest.id).collect();
    assert_eq!(ids, vec!["spring", "kmp", "python", "ts", "svelte", "lua", "love2d", "file-types", "markdown", "json", "shell"]);
}

#[test]
fn a_disabled_extension_contributes_nothing_but_stays_listed() {
    let disabled = vec!["spring".to_string()];
    let registry = builtin_registry_without(&disabled);
    let ids: Vec<&str> = registry.extensions().iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, vec!["kmp", "python", "ts", "svelte", "lua", "love2d", "file-types", "markdown", "json", "shell"]);
    assert!(registry.language_for_extension("java").is_none());
    assert!(registry.language_for_extension("yaml").is_some());
    assert_eq!(shipped_extensions().len(), 11);
}

#[test]
fn an_unknown_disabled_id_is_ignored() {
    let registry = builtin_registry_without(&["nope".to_string()]);
    assert_eq!(registry.extensions().len(), 11);
}

#[test]
fn the_jvm_extension_declares_what_it_runs_and_the_file_types_extension_needs_nothing() {
    let infos = shipped_extensions();
    let capabilities = |id: &str| infos.iter().find(|i| i.manifest.id == id).unwrap().capabilities.clone();
    assert_eq!(
        capabilities("spring"),
        vec![fg_extension::Capability::ProcessExec, fg_extension::Capability::DownloadFile]
    );
    assert!(capabilities("file-types").is_empty());
}

#[test]
fn json_toml_and_more_xml_spellings_resolve_by_extension() {
    let registry = builtin_registry();
    for (ext, id) in [
        ("json", "json"),
        ("jsonc", "jsonc"),
        ("toml", "toml"),
        ("xsd", "xml"),
        ("svg", "xml"),
    ] {
        assert_eq!(registry.language_for_extension(ext).map(|l| l.language.id.as_str()), Some(id), ".{ext}");
    }
    for name in ["package.json", "tsconfig.json", "Cargo.toml", "pyproject.toml"] {
        assert!(registry.language_for_path(Path::new(name)).is_some(), "{name}");
    }
}

/// Ctrl+/ writes what the language declares: `#` in YAML, a wrapped line in
/// XML, nothing in plain JSON (which has no comments).
#[test]
fn file_types_declare_their_comment_markers() {
    let registry = builtin_registry();
    let comments = |id: &str| registry.language(id).unwrap().language.comments.clone();
    assert_eq!(comments("yaml"), fg_extension::CommentTokens::line("#"));
    assert_eq!(comments("toml"), fg_extension::CommentTokens::line("#"));
    assert_eq!(comments("xml"), fg_extension::CommentTokens::block("<!--", "-->"));
    assert_eq!(comments("json"), fg_extension::CommentTokens::default());
    assert_eq!(comments("jsonc").line.as_deref(), Some("//"));
}

#[test]
fn env_files_and_shell_scripts_resolve_to_shell_script() {
    let registry = builtin_registry();
    for name in [
        ".env",
        ".env.local",
        ".env.production",
        ".ENV",
        "prod.env",
        "deploy.sh",
        "build.bash",
        "setup.zsh",
        ".bashrc",
        ".zshrc",
        ".envrc",
        ".profile",
    ] {
        assert_eq!(
            registry.language_for_path(Path::new(name)).map(|l| l.language.id.as_str()),
            Some("shellscript"),
            "{name}"
        );
    }
    assert_eq!(registry.language("shellscript").unwrap().language.display_name, "Shell Script");
    assert_eq!(
        registry.language("shellscript").unwrap().language.comments,
        fg_extension::CommentTokens::line("#")
    );
}

#[test]
fn names_that_only_resemble_env_files_are_not_shell_scripts() {
    let registry = builtin_registry();
    for name in [".environment", "env", ".envoy", "notes.env.json"] {
        assert_ne!(
            registry.language_for_path(Path::new(name)).map(|l| l.language.id.as_str()),
            Some("shellscript"),
            "{name}"
        );
    }
}

#[test]
fn only_python_and_yaml_tell_blocks_by_their_indentation() {
    let registry = builtin_registry();
    let extensions = registry.handles();
    let mut ids: Vec<&str> = registry
        .languages()
        .map(|language| language.language.id.as_str())
        .filter(|id| extensions.iter().any(|extension| extension.blocks_are_indented(id)))
        .collect();
    ids.sort_unstable();
    assert_eq!(ids, ["python", "yaml"]);
}

/// The JSON server serves languages of the common file types, so it goes when
/// they do, and the web's extension does not go with it.
#[test]
fn the_json_server_goes_with_the_common_file_types() {
    let has_server = |disabled: &[&str]| {
        let disabled: Vec<String> = disabled.iter().map(|id| id.to_string()).collect();
        let registry = builtin_registry_without(&disabled);
        registry.language_servers().iter().any(|server| server.id == "vscode-json-language-server")
    };
    assert!(has_server(&[]));
    assert!(has_server(&["ts"]));
    assert!(!has_server(&["file-types"]));
    assert!(!has_server(&["json"]));
}

#[test]
fn the_servers_of_files_every_project_has_are_not_missed() {
    let registry = builtin_registry();
    let optional: Vec<&str> =
        registry.language_servers().iter().map(|server| server.id.as_str()).filter(|id| registry.is_server_optional(id)).collect();
    assert_eq!(optional, ["marksman", "vscode-json-language-server", "bash-language-server"]);
}

#[test]
fn json_files_their_programs_read_with_comments_are_json_with_comments() {
    let registry = builtin_registry();
    let language = |path: &str| registry.language_for_path(Path::new(path)).map(|l| l.language.id.clone()).unwrap_or_default();
    for path in ["web/tsconfig.json", "tsconfig.app.json", "TSConfig.json", "jsconfig.json", ".eslintrc.json", "babel.config.json", "app/.vscode/launch.json"] {
        assert_eq!(language(path), "jsonc", "{path}");
    }
    for path in ["package.json", "my-tsconfig.json", "tsconfigs.json", "launch.json", ".vscode/deep/launch.json"] {
        assert_eq!(language(path), "json", "{path}");
    }
    assert_eq!(language(".vscode/notes.yml"), "yaml");
}

#[test]
fn a_script_without_an_extension_is_known_by_its_first_line() {
    let mut registry = Registry::new();
    register_builtins(&mut registry, &[]).unwrap();
    let language = |name: &str, source: &str| registry.language_of(std::path::Path::new(name), source).map(|language| language.static_id);
    assert_eq!(language("deploy", "#!/usr/bin/env bash\n"), Some("shellscript"));
    assert_eq!(language("tool", "#!/usr/bin/python3\n"), Some("python"));
    assert_eq!(language("tool", "#!/usr/bin/env node\n"), Some("javascript"));
    assert_eq!(language("tool", "#!/usr/bin/luajit\n"), Some("lua"));
    assert_eq!(language("tool", "#!/usr/bin/perl\n"), None);
    assert_eq!(language("notes", "text\n"), None);
    assert_eq!(language("notes.txt", "#!/bin/sh\n"), None, "its name says what it is");
    assert_eq!(language("Dockerfile", "#!/bin/sh\n"), Some("dockerfile"));
}
