use super::*;

/// Into a trash of the test's own, never the user's.
fn trashed(dir: &Path, name: &str) -> (PathBuf, PathBuf) {
    let path = dir.join(name);
    let trash = dir.join("Trash");
    move_into(&trash, &path, &path).unwrap();
    assert!(path.symlink_metadata().is_err(), "it is gone from where it was");
    (trash.join("files"), trash.join("info"))
}

#[test]
fn a_file_goes_to_the_trash_with_a_note_of_where_it_was() {
    let dir = test_support::tempdir();
    std::fs::write(dir.path().join("Olá mundo.txt"), "text").unwrap();

    let (files, infos) = trashed(dir.path(), "Olá mundo.txt");

    assert_eq!(std::fs::read_to_string(files.join("Olá mundo.txt")).unwrap(), "text");
    let note = std::fs::read_to_string(infos.join("Olá mundo.txt.trashinfo")).unwrap();
    let lines: Vec<&str> = note.lines().collect();
    assert_eq!(lines[0], "[Trash Info]");
    assert_eq!(lines[1], format!("Path={}/Ol%C3%A1%20mundo.txt", escaped(dir.path())));
    let date = lines[2].strip_prefix("DeletionDate=").unwrap();
    assert!(date.len() == 19 && date.starts_with("20") && date.as_bytes()[10] == b'T', "{date}");
}

#[test]
fn a_folder_with_the_name_of_an_earlier_one_goes_beside_it() {
    let dir = test_support::tempdir();
    for content in ["first", "second"] {
        std::fs::create_dir(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src/a.txt"), content).unwrap();
        trashed(dir.path(), "src");
    }
    let trash = dir.path().join("Trash");
    assert_eq!(std::fs::read_to_string(trash.join("files/src/a.txt")).unwrap(), "first");
    assert_eq!(std::fs::read_to_string(trash.join("files/src 2/a.txt")).unwrap(), "second");
    assert!(trash.join("info/src 2.trashinfo").exists());
}

#[test]
fn a_link_goes_there_and_not_what_it_leads_to() {
    let dir = test_support::tempdir();
    std::fs::write(dir.path().join("real.txt"), "kept").unwrap();
    std::os::unix::fs::symlink(dir.path().join("real.txt"), dir.path().join("link.txt")).unwrap();

    trashed(dir.path(), "link.txt");

    assert_eq!(std::fs::read_to_string(dir.path().join("real.txt")).unwrap(), "kept");
}

#[test]
fn what_is_not_there_leaves_no_note() {
    let dir = test_support::tempdir();
    let trash = dir.path().join("Trash");
    assert!(move_into(&trash, &dir.path().join("none"), Path::new("none")).is_err());
    assert_eq!(std::fs::read_dir(trash.join("info")).unwrap().count(), 0);
}

#[test]
fn the_top_of_a_disk_is_a_folder_above_the_file() {
    let dir = test_support::tempdir();
    let path = dir.path().join("a.txt");
    std::fs::write(&path, "").unwrap();
    let top = top_of_disk(&path).unwrap();
    assert!(path.starts_with(&top));
    let above = top.parent().map(|above| above.metadata().unwrap().dev());
    assert_ne!(above, Some(path.metadata().unwrap().dev()));
}
