
use super::*;

#[test]
fn open_resets_every_field_and_opens_the_dialog() {
    let mut state = NewProjectWizardState {
        open: false,
        group_id: "stale".to_string(),
        artifact_id: "stale".to_string(),
        location: "/stale".to_string(),
        runtime_version: 8,
        build_tool_id: "gradle".to_string(),
        language_id: "kotlin".to_string(),
        template_id: "multiplatform".to_string(),
        last_error: Some("stale error".to_string()),
        picker: crate::folder_picker::FolderPicker::default(),
    };
    state.open(test_support::languages());

    assert!(state.open);
    assert_eq!(state.group_id, "");
    assert_eq!(state.artifact_id, "");
    assert_eq!(state.location, "");
    // The defaults are the registry's first contributed target and its
    // newest offered release, not anything this panel names itself.
    assert_eq!(state.runtime_version, 21);
    assert_eq!(state.build_tool_id, "maven");
    assert_eq!(state.language_id, "java");
    assert_eq!(state.template_id, "", "a stale template does not survive reopening");
    assert!(state.last_error.is_none());
}

#[test]
fn project_root_joins_location_and_artifact_id() {
    let state = NewProjectWizardState {
        location: "/home/dev/code".to_string(),
        artifact_id: "my-app".to_string(),
        ..Default::default()
    };
    assert_eq!(project_root(&state), Path::new("/home/dev/code/my-app"));
}

#[test]
fn form_is_valid_requires_every_field_non_empty() {
    let mut state = NewProjectWizardState::default();
    assert!(!form_is_valid(&state, true));

    state.build_tool_id = "maven".to_string();
    state.language_id = "java".to_string();
    assert!(!form_is_valid(&state, true));

    state.group_id = "com.example".to_string();
    assert!(!form_is_valid(&state, true));

    state.artifact_id = "app".to_string();
    assert!(!form_is_valid(&state, true));

    state.location = "/home/dev".to_string();
    assert!(form_is_valid(&state, true));

    state.group_id.clear();
    assert!(!form_is_valid(&state, true));
    assert!(form_is_valid(&state, false), "a target without one does not ask for a group id");
}

#[test]
fn form_is_valid_rejects_whitespace_only_fields() {
    let state = NewProjectWizardState {
        group_id: "  ".to_string(),
        artifact_id: "app".to_string(),
        location: "/home/dev".to_string(),
        build_tool_id: "maven".to_string(),
        language_id: "java".to_string(),
        ..Default::default()
    };
    assert!(!form_is_valid(&state, true));
}

#[test]
fn create_and_open_scaffolds_saves_config_and_opens_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let state = NewProjectWizardState {
        group_id: "com.example".to_string(),
        artifact_id: "my-app".to_string(),
        location: dir.path().display().to_string(),
        runtime_version: 17,
        build_tool_id: "maven".to_string(),
        language_id: "java".to_string(),
        ..Default::default()
    };
    let mut editor_state = test_support::editor_state();

    create_and_open(&state, &mut editor_state).expect("scaffolds and opens");

    let root = dir.path().join("my-app");
    assert!(root.join("pom.xml").exists());
    assert!(root.join("src/main/java/com/example/Main.java").exists());
    assert_eq!(
        editor_state.project.as_ref().map(|p| p.root.clone()),
        Some(root.clone())
    );
    assert_eq!(fg_core::load_project_config(&root).runtime_release, Some(17));
}

#[test]
fn create_and_open_with_gradle_scaffolds_gradle_files() {
    let dir = tempfile::tempdir().unwrap();
    let state = NewProjectWizardState {
        group_id: "com.example".to_string(),
        artifact_id: "my-app".to_string(),
        location: dir.path().display().to_string(),
        runtime_version: 17,
        build_tool_id: "gradle".to_string(),
        language_id: "java".to_string(),
        ..Default::default()
    };
    let mut editor_state = test_support::editor_state();

    create_and_open(&state, &mut editor_state).expect("scaffolds and opens");

    let root = dir.path().join("my-app");
    assert!(root.join("settings.gradle.kts").exists());
    assert!(root.join("build.gradle.kts").exists());
    assert!(root.join("src/main/java/com/example/Main.java").exists());
    assert_eq!(
        editor_state.project.as_ref().map(|p| p.root.clone()),
        Some(root.clone())
    );
}

#[test]
fn create_and_open_with_kotlin_scaffolds_kotlin_sources() {
    let dir = tempfile::tempdir().unwrap();
    let state = NewProjectWizardState {
        group_id: "com.example".to_string(),
        artifact_id: "my-app".to_string(),
        location: dir.path().display().to_string(),
        runtime_version: 17,
        build_tool_id: "gradle".to_string(),
        language_id: "kotlin".to_string(),
        ..Default::default()
    };
    let mut editor_state = test_support::editor_state();

    create_and_open(&state, &mut editor_state).expect("scaffolds and opens");

    let root = dir.path().join("my-app");
    assert!(root.join("build.gradle.kts").exists());
    assert!(root.join("src/main/kotlin/com/example/Main.kt").exists());
    assert!(!root.join("src/main/java/com/example/Main.java").exists());
    assert_eq!(
        editor_state.project.as_ref().map(|p| p.root.clone()),
        Some(root.clone())
    );
}

#[test]
fn create_and_open_reports_a_scaffold_failure_without_touching_editor_state() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("my-app"), "a file, not a directory").unwrap();
    let state = NewProjectWizardState {
        group_id: "com.example".to_string(),
        artifact_id: "my-app".to_string(),
        location: dir.path().display().to_string(),
        runtime_version: 17,
        build_tool_id: "maven".to_string(),
        language_id: "java".to_string(),
        ..Default::default()
    };
    let mut editor_state = test_support::editor_state();

    let error = create_and_open(&state, &mut editor_state).unwrap_err();
    assert!(!error.is_empty());
    assert!(editor_state.project.is_none());
}

/// A pair no extension scaffolds is a real possibility now that the targets
/// come from the registry — it has to fail with a message rather than
/// writing a half-made project.
#[test]
fn create_and_open_refuses_a_target_no_extension_scaffolds() {
    let dir = tempfile::tempdir().unwrap();
    let state = NewProjectWizardState {
        group_id: "com.example".to_string(),
        artifact_id: "my-app".to_string(),
        location: dir.path().display().to_string(),
        runtime_version: 17,
        build_tool_id: "maven".to_string(),
        language_id: "yaml".to_string(),
        ..Default::default()
    };
    let mut editor_state = test_support::editor_state();

    let error = create_and_open(&state, &mut editor_state).unwrap_err();
    assert!(!error.is_empty());
    assert!(!dir.path().join("my-app").exists());
    assert!(editor_state.project.is_none());
}

#[test]
fn runtime_versions_are_those_of_the_matching_target_only() {
    let scaffolds = [("anvil", "khuzdul", "", &[2u32, 7][..]), ("anvil", "elvish", "", &[][..]), ("anvil", "khuzdul", "grove", &[3][..])];
    assert_eq!(runtime_versions_for(scaffolds, "anvil", "khuzdul", ""), vec![2, 7]);
    assert_eq!(runtime_versions_for(scaffolds, "anvil", "khuzdul", "grove"), vec![3]);
    assert!(runtime_versions_for(scaffolds, "anvil", "elvish", "").is_empty());
    assert!(runtime_versions_for(scaffolds, "kiln", "khuzdul", "").is_empty());
    assert!(runtime_versions_for(scaffolds, "anvil", "khuzdul", "missing").is_empty());
}

#[test]
fn a_pair_lists_its_templates_naming_the_ordinary_one() {
    let option = |language: &str, template_id: &str, template_name: &str| ScaffoldOption {
        build_tool_id: "gradle".to_string(),
        build_tool_name: "Gradle".to_string(),
        language_id: language.to_string(),
        language_name: language.to_string(),
        template_id: template_id.to_string(),
        template_name: template_name.to_string(),
        has_namespace: true,
        runtime_versions: Vec::new(),
        note: None,
        runtime_label: None,
    };
    let options = [option("kotlin", "", ""), option("java", "", ""), option("kotlin", "multiplatform", "Kotlin Multiplatform")];
    assert_eq!(
        templates_for(&options, "gradle", "kotlin", "Standard"),
        [("".to_string(), "Standard".to_string()), ("multiplatform".to_string(), "Kotlin Multiplatform".to_string())]
    );
    assert_eq!(templates_for(&options, "gradle", "java", "Standard").len(), 1);
    assert!(templates_for(&options, "maven", "kotlin", "Standard").is_empty());
}

#[test]
fn sync_runtime_version_keeps_the_pick_among_the_offered_versions() {
    let mut state = NewProjectWizardState {
        runtime_version: 8,
        ..Default::default()
    };
    sync_runtime_version(&mut state, &[8, 11, 17]);
    assert_eq!(state.runtime_version, 8, "an offered pick is kept");

    sync_runtime_version(&mut state, &[17, 21]);
    assert_eq!(state.runtime_version, 21);

    sync_runtime_version(&mut state, &[]);
    assert_eq!(state.runtime_version, 0);
}

/// A version the chosen target does not offer reaches neither the extension
/// nor the saved project config.
#[test]
fn create_and_open_drops_a_runtime_version_the_target_does_not_offer() {
    let dir = tempfile::tempdir().unwrap();
    let state = NewProjectWizardState {
        group_id: "com.example".to_string(),
        artifact_id: "my-app".to_string(),
        location: dir.path().display().to_string(),
        runtime_version: 0,
        build_tool_id: "maven".to_string(),
        language_id: "java".to_string(),
        ..Default::default()
    };
    let mut editor_state = test_support::editor_state();

    create_and_open(&state, &mut editor_state).expect("scaffolds and opens");

    let root = dir.path().join("my-app");
    assert_eq!(fg_core::load_project_config(&root).runtime_release, None);
    let pom = std::fs::read_to_string(root.join("pom.xml")).unwrap();
    assert!(!pom.contains(">0<"), "{pom}");
}

/// The artifact id names the project's folder under Location; anything that
/// would land the scaffold outside it keeps Create disabled.
#[test]
fn form_is_valid_rejects_an_artifact_id_that_escapes_the_location() {
    for artifact_id in ["../other", "/etc/x", "a/b", "a\\b", "..", "."] {
        let state = NewProjectWizardState {
            group_id: "com.example".to_string(),
            artifact_id: artifact_id.to_string(),
            location: "/home/dev".to_string(),
            build_tool_id: "maven".to_string(),
            language_id: "java".to_string(),
            ..Default::default()
        };
        assert!(!form_is_valid(&state, true), "{artifact_id:?} must be refused");
    }
}

#[test]
fn project_root_ignores_surrounding_whitespace_in_the_artifact_id() {
    let state = NewProjectWizardState {
        location: "/home/dev".to_string(),
        artifact_id: " my-app ".to_string(),
        ..Default::default()
    };
    assert_eq!(project_root(&state), Path::new("/home/dev/my-app"));
}

#[test]
fn create_and_open_with_the_multiplatform_template_scaffolds_source_sets() {
    let dir = tempfile::tempdir().unwrap();
    let state = NewProjectWizardState {
        group_id: "com.example".to_string(),
        artifact_id: "shared".to_string(),
        location: dir.path().display().to_string(),
        runtime_version: 21,
        build_tool_id: "gradle".to_string(),
        language_id: "kotlin".to_string(),
        template_id: "multiplatform".to_string(),
        ..Default::default()
    };
    let mut editor_state = test_support::editor_state();

    create_and_open(&state, &mut editor_state).expect("scaffolds and opens");

    let root = dir.path().join("shared");
    assert!(root.join("src/commonMain/kotlin/com/example/Platform.kt").exists());
    assert!(root.join("src/jvmMain/kotlin/com/example/Main.kt").exists());
    assert!(!root.join("src/main").exists(), "not the ordinary Kotlin project");
    assert_eq!(editor_state.project.as_ref().map(|p| p.root.clone()), Some(root));
}

#[test]
fn the_registry_offers_the_ordinary_kotlin_project_first_and_multiplatform_beside_it() {
    let options = scaffold_options(test_support::languages());
    let templates = templates_for(&options, "gradle", "kotlin", "Standard");
    assert_eq!(
        templates,
        [("".to_string(), "Standard".to_string()), ("multiplatform".to_string(), "Kotlin Multiplatform".to_string())]
    );
    assert_eq!(templates_for(&options, "gradle", "java", "Standard").len(), 1);
    assert_eq!(templates_for(&options, "maven", "kotlin", "Standard").len(), 1);
}

#[test]
fn a_gradle_target_shows_the_extensions_note_in_the_interface_language_and_a_maven_one_none() {
    let options = scaffold_options(test_support::languages());
    let note_of = |tool: &str, language: &str, template: &str| {
        options
            .iter()
            .find(|o| o.build_tool_id == tool && o.language_id == language && o.template_id == template)
            .and_then(|o| o.note.clone())
    };
    let expected = fg_i18n::lang();
    let note = note_of("gradle", "java", "").expect("a Gradle project says no wrapper is generated");
    assert!(note.contains("Gradle Wrapper"), "{note} ({})", expected.tag());
    assert!(note_of("gradle", "kotlin", "multiplatform").is_some(), "the multiplatform template builds with Gradle too");
    assert_eq!(note_of("maven", "java", ""), None);
}

#[test]
fn the_runtime_picker_is_labelled_by_the_extension_and_a_target_without_one_gets_the_generic_label() {
    let options = scaffold_options(test_support::languages());
    let label = options
        .iter()
        .find(|o| o.build_tool_id == "maven" && o.language_id == "java")
        .and_then(|o| o.runtime_label.clone());
    assert!(label.is_some_and(|l| l.contains("Java")), "the JVM extension names its own picker");
    assert!(options.iter().any(|o| o.runtime_label.is_none()), "the multiplatform template offers no version and no label");
}
