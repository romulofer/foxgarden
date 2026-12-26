use fg_extension::MemberKind;
use serde_json::json;

use super::*;

fn signature(params: &[(&str, &str)]) -> Signature {
    let member = TypeMember {
        name: "find".to_string(),
        kind: MemberKind::Method,
        type_text: String::new(),
        params: params.iter().map(|(type_, name)| (type_.to_string(), name.to_string())).collect(),
        read_only: false,
        is_common: false,
        lambda: None,
    };
    Signature::of_member(Language::Java, &member)
}

fn shown(source: Source, index: usize) -> Shown {
    Shown { editor: egui::Id::new("editor"), at: (0, 0), call: CallArguments { start: 0, index, argument: 0 }, name: None, source }
}

/// Each row with the parameter being written.
fn written(shown: &Shown) -> Vec<(String, Option<String>)> {
    let rows = shown.rows().into_iter();
    rows.map(|(signature, active)| (signature.label.clone(), active.map(|at| signature.label[signature.parameters[at].clone()].to_string()))).collect()
}

#[test]
fn a_signature_is_written_with_its_parameters() {
    test_support::install_grammars();
    let find = signature(&[("Long", "id"), ("String...", "names")]);
    assert_eq!(find.label, "find(Long id, String... names)");
    let parameters: Vec<&str> = find.parameters.iter().map(|range| &find.label[range.clone()]).collect();
    assert_eq!(parameters, ["Long id", "String... names"]);
    assert_eq!([0, 1, 5].map(|index| find.parameter_of(index, None)), [Some(0), Some(1), Some(1)], "the last takes the rest");
    assert_eq!(signature(&[]).label, "find()");
    assert_eq!(signature(&[("Long", "id")]).parameter_of(1, None), None);
}

#[test]
fn an_argument_that_names_its_parameter_is_for_that_one() {
    test_support::install_grammars();
    let signatures = vec![signature(&[("int", "a")]), signature(&[("int", "a"), ("int", "b"), ("int", "c")])];
    let mut shown = shown(Source::Files { signatures, library: None }, 0);
    shown.name = Some("c".to_string());
    assert_eq!(written(&shown)[0], ("find(int a, int b, int c)".to_string(), Some("int c".to_string())));
    shown.name = Some("d".to_string());
    assert_eq!(written(&shown)[0].1, None);
}

#[test]
fn the_signatures_that_can_have_the_argument_come_first() {
    test_support::install_grammars();
    let signatures = vec![signature(&[]), signature(&[("int", "a")]), signature(&[("int", "a"), ("int", "b")])];
    let files = |index| shown(Source::Files { signatures: signatures.clone(), library: None }, index);
    let first = |index| written(&files(index)).swap_remove(0);
    assert_eq!(first(0), ("find()".to_string(), None), "as declared while nothing is written");
    assert_eq!(first(1), ("find(int a, int b)".to_string(), Some("int b".to_string())));
    assert_eq!(written(&files(1)).len(), 3);
}

#[test]
fn a_servers_answer_tells_what_is_meant_and_written() {
    let reply = json!({
        "activeSignature": 1,
        "activeParameter": 0,
        "signatures": [
            { "label": "put(int a, int ab) : void", "parameters": [{ "label": "int a" }, { "label": "int ab" }] },
            { "label": "put(é: String, b: Int)", "parameters": [{ "label": [4, 13] }, { "label": [15, 21] }], "activeParameter": 1 },
            { "label": "put()", "activeParameter": -1 },
        ],
    });
    let source = |index| Source::Server { pending: None, index, answer: answer_from(&reply).unwrap() };
    let rows = written(&shown(source(0), 0));
    assert_eq!(rows[0], ("put(é: String, b: Int)".to_string(), Some("b: Int".to_string())));
    assert_eq!(rows[1], ("put(int a, int ab) : void".to_string(), Some("int a".to_string())));
    assert_eq!(rows[2], ("put()".to_string(), None));
    // The caret has gone on since it was asked.
    assert_eq!(written(&shown(source(0), 1))[0], ("put(int a, int ab) : void".to_string(), Some("int ab".to_string())));
}

#[test]
fn a_reply_without_signatures_is_no_answer() {
    for reply in [json!(null), json!({}), json!({ "signatures": [] }), json!({ "signatures": null }), json!({ "signatures": [{}] })] {
        assert_eq!(answer_from(&reply), None, "{reply}");
    }
    let odd = json!({ "signatures": [{ "label": "f(a)", "parameters": [{ "label": [9, 2] }, { "label": "gone" }, {}] }] });
    assert_eq!(answer_from(&odd).unwrap().signatures[0].parameters.len(), 3);
}

/// Without an answer from the server the project's files are looked in.
#[test]
fn a_server_that_says_nothing_leaves_it_to_the_files() {
    let (tx, rx) = std::sync::mpsc::channel();
    let mut source = Source::Server { pending: Some(rx), index: 0, answer: Answer::default() };
    source.poll();
    assert!(matches!(source, Source::Server { pending: Some(_), .. }));
    tx.send(Ok(Value::Null)).unwrap();
    source.poll();
    assert!(matches!(source, Source::Wanted));
}

#[test]
fn a_call_nothing_is_known_of_is_looked_up_again_with_another_library() {
    test_support::install_grammars();
    let mut state = ParameterInfoState { shown: Some(shown(Source::Wanted, 0)) };
    assert_eq!(state.wanted(None), Some(0));
    state.set_found(Vec::new(), None);
    assert_eq!(state.wanted(None), None);
    assert_eq!(state.wanted(Some(1)), Some(0));
    state.set_found(vec![signature(&[])], Some(1));
    assert_eq!(state.wanted(Some(2)), None);
}

#[test]
fn the_popup_stays_clear_of_the_row_and_the_completion_popup() {
    let pane = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
    let size = egui::vec2(200.0, 40.0);
    let row = |y: f32| egui::Rect::from_min_size(egui::pos2(100.0, y), egui::vec2(1.0, 20.0));
    let rect = |y: f32| egui::Rect::from_min_size(egui::pos2(100.0, y), egui::vec2(200.0, 200.0));
    assert_eq!(position(row(300.0), 100.0, size, pane, None), Some(egui::pos2(100.0, 258.0)));
    assert_eq!(position(row(300.0), 750.0, size, pane, None), Some(egui::pos2(600.0, 258.0)), "inside the pane");
    assert_eq!(position(row(10.0), 100.0, size, pane, None), Some(egui::pos2(100.0, 32.0)), "no room over the first row");
    assert_eq!(position(row(300.0), 100.0, size, pane, Some(rect(320.0))), Some(egui::pos2(100.0, 258.0)));
    assert_eq!(position(row(500.0), 100.0, size, pane, Some(rect(300.0))), Some(egui::pos2(100.0, 522.0)), "the list is over the row");
    assert_eq!(position(row(10.0), 100.0, size, pane, Some(rect(30.0))), None);
}
