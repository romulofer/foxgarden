use super::*;

#[test]
fn a_file_is_held_with_plain_line_breaks_and_written_with_its_own() {
    for text in ["", "one", "a\nb\n", "a\r\nb\r\n", "ação\r\n\r\nfim"] {
        let file = FileText::from(text.to_string());
        assert!(!file.text.contains('\r'), "{text:?}");
        assert_eq!(file.line_ending.written(&file.text), text);
    }
}

#[test]
fn the_line_ending_of_most_lines_is_the_files() {
    assert_eq!(LineEnding::of("a\r\nb\r\nc\n"), LineEnding::CrLf);
    assert_eq!(LineEnding::of("a\r\nb\nc\n"), LineEnding::Lf);
    assert_eq!(LineEnding::of_all("a\r\nb\nc\n"), None);
    assert_eq!(LineEnding::of_all("a\r\nb"), Some(LineEnding::CrLf));
    assert_eq!(LineEnding::of_all("a"), Some(LineEnding::Lf));
}
