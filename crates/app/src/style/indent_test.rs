
use super::*;

#[test]
fn unit_is_a_single_tab_when_use_tabs_is_set() {
    let settings = IndentSettings {
        use_tabs: true,
        width: 4,
        detect: true,
    };
    assert_eq!(settings.unit(), "\t");
}

#[test]
fn unit_is_width_spaces_when_use_tabs_is_unset() {
    let settings = IndentSettings {
        use_tabs: false,
        width: 2,
        detect: true,
    };
    assert_eq!(settings.unit(), "  ");
}

#[test]
fn width_zero_still_produces_at_least_one_space() {
    // A zero-width "indent" would make Tab a visible no-op, which reads
    // as broken rather than as a deliberate user choice — floor it at 1.
    let settings = IndentSettings {
        use_tabs: false,
        width: 0,
        detect: true,
    };
    assert_eq!(settings.unit(), " ");
}

fn document(contents: &str) -> (tempfile::TempDir, fg_core::Document) {
    test_support::temp_document("sample.yml", contents)
}

const GLOBAL: IndentSettings = IndentSettings {
    use_tabs: false,
    width: 4,
    detect: true,
};

#[test]
fn a_file_written_with_two_spaces_is_edited_with_two() {
    let (_dir, doc) = document("a:\n  b: 1\n");
    let settings = GLOBAL.for_document(&doc);
    assert_eq!((settings.use_tabs, settings.width), (false, 2));
}

#[test]
fn a_tab_indented_file_is_edited_with_tabs_at_the_global_width() {
    let (_dir, doc) = document("a:\n\tb\n");
    let settings = GLOBAL.for_document(&doc);
    assert_eq!((settings.use_tabs, settings.width), (true, 4));
}

#[test]
fn a_file_that_shows_no_indentation_gets_the_global_setting() {
    let (_dir, doc) = document("a=1\nb=2\n");
    assert_eq!(GLOBAL.for_document(&doc), GLOBAL);
}

#[test]
fn with_detection_off_every_file_gets_the_global_setting() {
    let (_dir, doc) = document("a:\n  b: 1\n");
    let off = IndentSettings { detect: false, ..GLOBAL };
    assert_eq!(off.for_document(&doc), off);
}
