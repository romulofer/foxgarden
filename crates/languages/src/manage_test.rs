use super::*;

const MANIFEST: &str = r#"
id = "ini-lang"
name = "INI"
version = "0.1.0"
schema_version = 1

[[languages]]
id = "ini"
display_name = "INI"
file_extensions = ["ini"]
"#;

fn source_folder(manifest: &str) -> tempfile::TempDir {
    let source = tempfile::tempdir().unwrap();
    std::fs::write(source.path().join(MANIFEST_FILE), manifest).unwrap();
    std::fs::create_dir(source.path().join("queries")).unwrap();
    std::fs::write(source.path().join("queries").join("highlights.scm"), "(comment) @comment").unwrap();
    source
}

#[test]
fn installing_copies_the_folder_under_its_id_and_describes_it() {
    let source = source_folder(MANIFEST);
    let root = tempfile::tempdir().unwrap();
    let extensions = root.path().join("extensions");

    let entry = install_from(source.path(), &extensions).unwrap();

    assert_eq!(entry.dir, extensions.join("ini-lang"));
    assert_eq!(entry.info.unwrap().languages, ["INI"]);
    assert!(extensions.join("ini-lang").join("queries").join("highlights.scm").is_file());
    let listed = crate::installed_extensions(&extensions);
    assert_eq!(listed.len(), 1);
    assert!(listed[0].info.is_ok());
    assert_eq!(std::fs::read_dir(&extensions).unwrap().count(), 1, "no staging folder is left behind");
}

#[test]
fn a_folder_that_does_not_load_is_not_installed() {
    let source = source_folder("id = ");
    let root = tempfile::tempdir().unwrap();
    assert!(matches!(install_from(source.path(), root.path()), Err(ManageError::NotAnExtension(_))));
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
}

#[test]
fn an_id_that_cannot_name_a_folder_is_refused() {
    let source = source_folder(&MANIFEST.replace("\"ini-lang\"", "\"../escape\""));
    let root = tempfile::tempdir().unwrap();
    assert_eq!(install_from(source.path(), root.path()).unwrap_err(), ManageError::InvalidId("../escape".to_string()));
}

#[test]
fn installing_twice_is_refused_and_keeps_the_first_copy() {
    let source = source_folder(MANIFEST);
    let root = tempfile::tempdir().unwrap();
    install_from(source.path(), root.path()).unwrap();
    assert_eq!(install_from(source.path(), root.path()).unwrap_err(), ManageError::AlreadyInstalled("ini-lang".to_string()));
}

#[test]
fn a_folder_already_in_the_extensions_directory_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let inside = root.path().join("ini-lang");
    std::fs::create_dir(&inside).unwrap();
    std::fs::write(inside.join(MANIFEST_FILE), MANIFEST).unwrap();
    assert_eq!(install_from(&inside, root.path()).unwrap_err(), ManageError::InsideExtensionsDir);
}

#[cfg(unix)]
#[test]
fn a_symbolic_link_is_refused_and_nothing_is_left_behind() {
    let source = source_folder(MANIFEST);
    std::os::unix::fs::symlink("/etc/hostname", source.path().join("queries").join("link")).unwrap();
    let root = tempfile::tempdir().unwrap();
    assert!(matches!(install_from(source.path(), root.path()), Err(ManageError::SymbolicLink(_))));
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
}

#[test]
fn uninstalling_removes_the_extension_folder() {
    let source = source_folder(MANIFEST);
    let root = tempfile::tempdir().unwrap();
    let entry = install_from(source.path(), root.path()).unwrap();
    uninstall(&entry.dir, root.path()).unwrap();
    assert!(!entry.dir.exists());
    assert!(crate::installed_extensions(root.path()).is_empty());
}

#[test]
fn uninstall_touches_nothing_but_a_direct_child_with_a_manifest() {
    let root = tempfile::tempdir().unwrap();
    let outside = source_folder(MANIFEST);
    let plain = root.path().join("not-an-extension");
    std::fs::create_dir(&plain).unwrap();

    for dir in [outside.path(), plain.as_path(), root.path()] {
        assert!(matches!(uninstall(dir, root.path()), Err(ManageError::NotInstalled(_))), "{}", dir.display());
        assert!(dir.exists());
    }
}

#[test]
fn a_broken_manifest_is_listed_with_its_reason() {
    let root = tempfile::tempdir().unwrap();
    let broken = root.path().join("broken");
    std::fs::create_dir(&broken).unwrap();
    std::fs::write(broken.join(MANIFEST_FILE), "id = ").unwrap();

    let listed = crate::installed_extensions(root.path());
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].dir, broken);
    assert!(listed[0].info.as_ref().unwrap_err().contains(MANIFEST_FILE));
}
