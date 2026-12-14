use super::*;

#[test]
fn edits_apply_in_file_order_whatever_order_they_come_in() {
    let edits = vec![SaveEdit::insert(7, ";"), SaveEdit::insert(1, ";")];
    assert_eq!(apply_save_edits("a\nfoo()", &edits).as_deref(), Some("a;\nfoo();"));
}

#[test]
fn a_replacement_and_an_insert_at_the_same_byte_both_apply() {
    let edits = vec![
        SaveEdit::insert(0, "x"),
        SaveEdit {
            start: 0,
            end: 1,
            text: "B".to_string(),
        },
    ];
    assert_eq!(apply_save_edits("abc", &edits).as_deref(), Some("xBbc"));
}

#[test]
fn overlapping_or_out_of_range_edits_change_nothing() {
    let overlapping = vec![
        SaveEdit {
            start: 0,
            end: 2,
            text: String::new(),
        },
        SaveEdit::insert(1, ";"),
    ];
    assert_eq!(apply_save_edits("abc", &overlapping), None);
    assert_eq!(apply_save_edits("abc", &[SaveEdit::insert(4, ";")]), None);
    assert_eq!(apply_save_edits("é", &[SaveEdit::insert(1, ";")]), None);
}

#[test]
fn a_label_falls_back_to_another_language_then_to_the_id() {
    let mut action = SaveActionContribution {
        id: "x.semicolons".to_string(),
        language_ids: Vec::new(),
        label: vec![LocalizedText {
            language_tag: "en-US".to_string(),
            text: "Add semicolons".to_string(),
        }],
        enabled_by_default: false,
    };
    assert_eq!(action.label("pt-BR"), "Add semicolons");
    action.label.clear();
    assert_eq!(action.label("pt-BR"), "x.semicolons");
}
