use super::*;

fn manifest(version: &str) -> String {
    format!(
        "id = \"ini-lang\"\nname = \"INI\"\nversion = \"{version}\"\nschema_version = 1\n\n\
         [[languages]]\nid = \"ini\"\ndisplay_name = \"INI\"\nfile_extensions = [\"ini\"]\n"
    )
}

fn offered(version: &str) -> IndexedExtension {
    IndexedExtension {
        id: "ini-lang".to_string(),
        name: "INI files".to_string(),
        version: version.to_string(),
        description: String::new(),
        url: "https://example.org/ini.zip".to_string(),
        sha256: "0".repeat(64),
    }
}

/// Fills the folder as an archive of `version` would, in a folder of its own.
fn archive(version: &str) -> impl FnOnce(&Path) -> Result<(), String> {
    let manifest = manifest(version);
    move |dir| {
        std::fs::create_dir(dir.join("ini-lang-main")).unwrap();
        std::fs::write(dir.join("ini-lang-main").join(MANIFEST_FILE), manifest).unwrap();
        Ok(())
    }
}

fn names_in(root: &Path) -> Vec<String> {
    let mut names: Vec<String> =
        std::fs::read_dir(root).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

fn installed_version(root: &Path) -> String {
    crate::installed_extensions(root)[0].info.as_ref().unwrap().manifest.version.clone()
}

#[test]
fn an_index_is_read_and_a_wrong_entry_costs_only_itself() {
    let sha = "a".repeat(64);
    let good = format!(r#"{{"id": "a", "version": "1.0", "url": "https://x/a.zip", "sha256": "{sha}", "later": 1}}"#);
    let escaping = good.replace(r#""a""#, r#""../a""#);
    let text = format!(
        r#"{{"extensions": [{good}, {{"id": "b", "version": "1.0"}}, {escaping}, {good},
            {{"id": "c", "version": "1.0", "url": "https://x/c.zip", "sha256": "12"}}]}}"#
    );

    let (extensions, problems) = read_index(&text).unwrap();

    assert_eq!(extensions.len(), 1);
    assert_eq!(extensions[0].name, "a", "named by its id");
    assert_eq!(problems.len(), 4, "{problems:?}");
    assert!(problems[0].starts_with("b: ") && problems[0].contains("url"), "{problems:?}");
    assert!(read_index("<html>").is_err());
    assert!(read_index("{}").is_err());
}

#[test]
fn versions_are_compared_by_their_numbers() {
    assert!(offered("1.10.0").is_newer_than("1.9.3"));
    assert!(offered("1.10").is_newer_than("1.10.0-beta"));
    assert!(offered("v2").is_newer_than("1.9"));
    assert!(!offered("1.0").is_newer_than("1.0.0"));
    assert!(!offered("1.0.0+5").is_newer_than("1.0.0"));
    assert!(!offered("0.9").is_newer_than("1.0"));
}

#[test]
fn an_archives_folder_is_installed_under_the_id() {
    let root = tempfile::tempdir().unwrap();
    let entry = install_indexed(&offered("0.2.0"), root.path(), None, archive("0.2.0")).unwrap();

    assert_eq!(entry.dir, root.path().join("ini-lang"));
    assert_eq!(names_in(root.path()), ["ini-lang"]);
    assert_eq!(installed_version(root.path()), "0.2.0");
}

#[test]
fn a_new_version_takes_the_place_of_the_one_before() {
    let root = tempfile::tempdir().unwrap();
    install_indexed(&offered("0.2.0"), root.path(), None, archive("0.2.0")).unwrap();
    // One put there by hand may have any name.
    let by_hand = root.path().join("mine");
    std::fs::rename(root.path().join("ini-lang"), &by_hand).unwrap();

    install_indexed(&offered("0.3.0"), root.path(), Some(&by_hand), archive("0.3.0")).unwrap();

    assert_eq!(names_in(root.path()), ["ini-lang"]);
    assert_eq!(installed_version(root.path()), "0.3.0");
}

#[test]
fn what_is_not_the_extension_named_leaves_everything_as_it_was() {
    let root = tempfile::tempdir().unwrap();
    install_indexed(&offered("0.2.0"), root.path(), None, archive("0.2.0")).unwrap();
    let dir = root.path().join("ini-lang");

    let other_version = install_indexed(&offered("0.3.0"), root.path(), Some(&dir), archive("0.4.0"));
    assert!(matches!(other_version, Err(ManageError::NotAnExtension(why)) if why.contains("0.4.0")));
    let nothing = install_indexed(&offered("0.3.0"), root.path(), Some(&dir), |_| Ok(()));
    assert!(matches!(nothing, Err(ManageError::NotAnExtension(_))));
    let torn = install_indexed(&offered("0.3.0"), root.path(), Some(&dir), |_| Err("torn".to_string()));
    assert_eq!(torn.unwrap_err(), ManageError::Io("torn".to_string()));
    let unasked = install_indexed(&offered("0.3.0"), root.path(), None, archive("0.3.0"));
    assert_eq!(unasked.unwrap_err(), ManageError::AlreadyInstalled("ini-lang".to_string()));

    assert_eq!(names_in(root.path()), ["ini-lang"]);
    assert_eq!(installed_version(root.path()), "0.2.0");
}

#[test]
fn an_install_cut_short_is_not_loaded() {
    let root = tempfile::tempdir().unwrap();
    let left = root.path().join(".ini-lang.installing");
    std::fs::create_dir(&left).unwrap();
    std::fs::write(left.join(MANIFEST_FILE), manifest("0.2.0")).unwrap();

    assert!(crate::installed_extensions(root.path()).is_empty());
    install_indexed(&offered("0.2.0"), root.path(), None, archive("0.2.0")).unwrap();
    assert_eq!(names_in(root.path()), ["ini-lang"]);
}

#[test]
fn only_an_installed_extension_is_replaced() {
    let root = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    std::fs::write(elsewhere.path().join(MANIFEST_FILE), manifest("0.1.0")).unwrap();

    let error = install_indexed(&offered("0.2.0"), root.path(), Some(elsewhere.path()), archive("0.2.0")).unwrap_err();

    assert!(matches!(error, ManageError::NotInstalled(_)));
    assert!(elsewhere.path().join(MANIFEST_FILE).is_file());
}

#[cfg(unix)]
#[test]
fn an_archive_with_a_symbolic_link_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let error = install_indexed(&offered("0.2.0"), root.path(), None, |dir| {
        archive("0.2.0")(dir)?;
        std::os::unix::fs::symlink("/etc", dir.join("ini-lang-main").join("etc")).map_err(|error| error.to_string())
    })
    .unwrap_err();

    assert!(matches!(error, ManageError::SymbolicLink(_)));
    assert!(names_in(root.path()).is_empty());
}
