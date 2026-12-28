use super::*;

#[test]
fn a_version_begins_with_a_digit() {
    assert!(is_version_of("lua-1.0", "lua"));
    assert!(!is_version_of("lua-extras-1.0", "lua"));
    assert!(!is_version_of("lua", "lua"));
    assert!(!is_version_of("luajit-2.1", "lua"));
    assert_eq!(family("pmd-bin-7.26.0"), Some("pmd-bin"));
    assert_eq!(family("async-profiler-4.5-linux-x64"), Some("async-profiler"));
    assert_eq!(family("tool.jar"), None);
}

#[test]
fn only_what_belongs_is_listed_and_a_link_never_is() {
    let dir = test_support::tempdir();
    let other = test_support::tempdir();
    std::fs::create_dir(dir.path().join("pmd-1")).unwrap();
    std::fs::create_dir(dir.path().join("spotbugs-1")).unwrap();
    std::fs::write(dir.path().join("pmd-2"), "a file").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(other.path(), dir.path().join("pmd-3")).unwrap();

    assert_eq!(entries(dir.path(), true, |name| is_version_of(name, "pmd")), [dir.path().join("pmd-1")]);
    assert_eq!(entries(dir.path(), false, |name| is_version_of(name, "pmd")), [dir.path().join("pmd-2")]);
    assert!(entries(&dir.path().join("missing"), true, |_| true).is_empty());
}

#[test]
fn an_install_replaces_the_copy_there_and_leaves_no_staging_folder() {
    let dir = test_support::tempdir();
    std::fs::create_dir(dir.path().join("tool-1")).unwrap();
    std::fs::write(dir.path().join("tool-1/old"), "").unwrap();
    {
        let staging = Staging::new(dir.path(), "tool").unwrap();
        std::fs::create_dir(staging.path.join("tool-1")).unwrap();
        std::fs::write(staging.path.join("tool-1/new"), "").unwrap();
        assert_eq!(staging.place("tool-1", dir.path(), "tool-1"), Ok(dir.path().join("tool-1")));
    }
    assert!(dir.path().join("tool-1/new").exists());
    assert!(!dir.path().join("tool-1/old").exists());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn the_old_copy_stays_where_the_new_one_cannot_be_put_in_place() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("tool-1.0")).unwrap();
    std::fs::write(dir.path().join("tool-1.0/tool"), "old").unwrap();
    let staging = Staging::new(dir.path(), "tool").unwrap();
    assert!(staging.place("missing", dir.path(), "tool-1.0").is_err());
    assert_eq!(std::fs::read_to_string(dir.path().join("tool-1.0/tool")).unwrap(), "old");

    std::fs::create_dir(staging.path.join("new")).unwrap();
    std::fs::write(staging.path.join("new/tool"), "new").unwrap();
    staging.place("new", dir.path(), "tool-1.0").unwrap();
    drop(staging);
    assert_eq!(std::fs::read_to_string(dir.path().join("tool-1.0/tool")).unwrap(), "new");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "nothing of the old copy is left");
}
