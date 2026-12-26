use super::*;

#[test]
fn a_windows_address_gives_the_path_the_project_has() {
    assert_eq!(windows_path("/c:/work/a b/C.java"), r"C:\work\a b\C.java");
    assert_eq!(windows_path("/D:/x"), r"D:\x");
}

#[test]
fn an_address_is_the_same_however_the_server_spells_it() {
    let uri = |text: &str| Uri::from_str(text).unwrap();
    assert!(is_same_file(&uri("file:///p/%28app%29/%2Bpage.svelte"), &uri("file:///p/(app)/+page.svelte")));
    assert!(!is_same_file(&uri("file:///p/a.ts"), &uri("file:///p/b.ts")));
    assert!(!is_same_file(&uri("jdt://contents/a"), &uri("jdt://contents/b")));
}

#[test]
fn the_address_of_a_file_has_nothing_in_front_of_its_path() {
    let dir = tempfile::tempdir().unwrap();
    let uri = file_uri(dir.path()).unwrap();
    assert!(uri.as_str().starts_with("file:///") && !uri.as_str().contains("%3F"), "{}", uri.as_str());
}
