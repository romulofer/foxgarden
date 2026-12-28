use super::*;

fn draft_of(root: &Path) -> Option<String> {
    std::fs::read_to_string(root.join(".foxgarden/drafts/a.txt.draft")).ok()
}

#[test]
fn a_draft_is_written_once_for_each_change_and_goes_with_the_save() {
    let dir = tempfile::tempdir().unwrap();
    let (root, path) = (dir.path(), dir.path().join("a.txt"));
    let mut buffer = TextBuffer::new(ropey::Rope::from_str("one"));
    let mut writer = DraftWriter::default();
    writer.write(root, &path, &buffer);
    writer.finish();
    assert_eq!(draft_of(root).as_deref(), Some("one"));

    writer.write(root, &path, &buffer);
    assert!(writer.thread.is_none(), "the draft has that text already");

    buffer.insert(3, " two");
    writer.write(root, &path, &buffer);
    writer.keep_only(|_| true);
    writer.finish();
    assert_eq!(draft_of(root).as_deref(), Some("one two"));

    writer.write(root, &path, &buffer);
    writer.keep_only(|_| false);
    writer.finish();
    assert_eq!(draft_of(root), None);
}
