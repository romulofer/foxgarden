use super::*;

#[test]
fn a_place_is_a_line_with_or_without_a_column() {
    assert_eq!(Place::read("12"), Some(Place { line: 12, column: 1 }));
    assert_eq!(Place::read(" 12:5 "), Some(Place { line: 12, column: 5 }));
    assert_eq!(Place::read(":7"), Some(Place { line: 7, column: 1 }));
    assert_eq!(Place::read("3:"), Some(Place { line: 3, column: 1 }));
    assert_eq!(Place::read("0"), None);
    assert_eq!(Place::read(""), None);
    assert_eq!(Place::read("main"), None);
}

#[test]
fn a_place_past_the_end_is_the_nearest_there_is() {
    let (_dir, doc) = test_support::temp_document("a.txt", "one\ncafé two\n");
    let offset = |written: &str| Place::read(written).unwrap().offset_in(&doc);
    assert_eq!(offset("2"), 4);
    assert_eq!(offset("2:6"), 9);
    assert_eq!(offset("1:99"), 3);
    assert_eq!(offset("99"), 13);
}
