use super::*;

#[test]
fn a_verbatim_windows_path_becomes_the_one_other_programs_take() {
    assert_eq!(without_verbatim(r"\\?\C:\work\a b"), Some(r"C:\work\a b".to_string()));
    assert_eq!(without_verbatim(r"\\?\UNC\server\share\a"), Some(r"\\server\share\a".to_string()));
    assert_eq!(without_verbatim(r"\\?\Volume{0a}\work"), None, "it has no letter");
    assert_eq!(without_verbatim(r"C:\work"), None);
    assert_eq!(without_verbatim("/work"), None);
}

#[test]
fn a_real_path_exists_and_has_nothing_in_front() {
    let dir = tempfile::tempdir().unwrap();
    let real = real_path(dir.path()).unwrap();
    assert!(real.is_dir() && real.is_absolute());
    assert!(!real.to_string_lossy().starts_with(r"\\?\"), "{real:?}");
    assert!(real_path(&dir.path().join("missing")).is_err());
}
