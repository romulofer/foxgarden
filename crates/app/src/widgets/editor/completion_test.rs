
use super::*;

use crate::widgets::editor::completion::popup::{list_max_height, show_list};
use crate::widgets::editor::completion::server_items::bare_label_and_has_params;
use crate::widgets::editor::text_offset::char_to_byte;

fn rect(x: f32, y: f32, w: f32, h: f32) -> egui::Rect {
    egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h))
}

fn item(label: &str) -> CompletionItem {
    CompletionItem {
        label: label.to_string(),
        kind: CompletionKind::Word,
        detail: None,
        has_params: false,
        is_common: false,
        lambda: None,
        import: None,
        written: None,
    }
}

fn method_item(label: &str, has_params: bool) -> CompletionItem {
    CompletionItem {
        label: label.to_string(),
        kind: CompletionKind::Method,
        detail: None,
        has_params,
        is_common: false,
        lambda: None,
        import: None,
        written: None,
    }
}

fn labels<'a>(items: &[&'a CompletionItem]) -> Vec<&'a str> {
    items.iter().map(|i| i.label.as_str()).collect()
}

#[test]
fn filter_and_rank_narrows_by_prefix() {
    let candidates = [item("foo"), item("foobar"), item("bar")];
    let result = filter_and_rank(&candidates, "foo");
    assert_eq!(labels(&result), vec!["foo", "foobar"]);
}

#[test]
fn filter_and_rank_is_case_insensitive() {
    let candidates = [item("Foo"), item("bar")];
    let result = filter_and_rank(&candidates, "fo");
    assert_eq!(labels(&result), vec!["Foo"]);
}

#[test]
fn a_label_fits_by_the_starts_of_its_words_after_those_that_start_alike() {
    let candidates = [item("getOrderBuyer"), item("goBack"), item("gOB"), item("gobble")];
    assert_eq!(labels(&filter_and_rank(&candidates, "gOB")), vec!["gOB", "goBack", "gobble", "getOrderBuyer"]);
    assert_eq!(labels(&filter_and_rank(&candidates, "gob")), vec!["gobble", "gOB", "goBack"]);
}

#[test]
fn filter_and_rank_exact_case_sorts_before_case_insensitive_match() {
    let candidates = [item("Foo"), item("foo")];
    let result = filter_and_rank(&candidates, "foo");
    assert_eq!(labels(&result), vec!["foo", "Foo"]);
}

#[test]
fn filter_and_rank_shorter_labels_sort_before_longer_ones() {
    let candidates = [item("foobar"), item("foo")];
    let result = filter_and_rank(&candidates, "foo");
    assert_eq!(labels(&result), vec!["foo", "foobar"]);
}

#[test]
fn filter_and_rank_ties_break_alphabetically() {
    let candidates = [item("fooz"), item("fooa")];
    let result = filter_and_rank(&candidates, "foo");
    assert_eq!(labels(&result), vec!["fooa", "fooz"]);
}

#[test]
fn filter_and_rank_empty_prefix_returns_everything_unfiltered() {
    let candidates = [item("foo"), item("bar"), item("baz")];
    let result = filter_and_rank(&candidates, "");
    assert_eq!(result.len(), 3);
}

#[test]
fn visible_filters_against_the_anchor_to_cursor_slice() {
    let state = CompletionState::open(5, vec![item("foo"), item("foobar"), item("bar")]);
    // "text_"[5..8] == "foo", the run typed so far after the anchor.
    let result = state.visible("text_foo", 8);
    assert_eq!(labels(&result), vec!["foo", "foobar"]);
}

#[test]
fn move_selection_down_advances_and_clamps_at_the_last_row() {
    let mut state = CompletionState::open(0, vec![item("a"), item("b")]);
    state.move_selection(1, 2);
    assert_eq!(state.selected(), 1);
    state.move_selection(1, 2);
    assert_eq!(state.selected(), 1);
}

#[test]
fn move_selection_up_clamps_at_the_first_row() {
    let mut state = CompletionState::open(0, vec![item("a"), item("b")]);
    state.move_selection(-1, 2);
    assert_eq!(state.selected(), 0);
}

#[test]
fn move_selection_with_no_visible_candidates_resets_to_zero() {
    let mut state = CompletionState::open(0, vec![item("a")]);
    state.move_selection(1, 1);
    state.move_selection(1, 0);
    assert_eq!(state.selected(), 0);
}

#[test]
fn popup_position_at_start_of_a_line_sits_one_row_below_unclamped() {
    let char_rect = rect(0.0, 100.0, 1.0, 18.0);
    let pane = rect(0.0, 0.0, 800.0, 600.0);
    let pos = popup_position(char_rect, egui::vec2(200.0, 80.0), pane);
    assert_eq!(pos, egui::pos2(0.0, 118.0));
}

#[test]
fn popup_position_mid_line_sits_directly_under_the_caret_unclamped() {
    let char_rect = rect(340.0, 100.0, 1.0, 18.0);
    let pane = rect(0.0, 0.0, 800.0, 600.0);
    let pos = popup_position(char_rect, egui::vec2(200.0, 80.0), pane);
    assert_eq!(pos, egui::pos2(340.0, 118.0));
}

#[test]
fn popup_position_near_right_edge_clamps_x_to_stay_inside_the_pane() {
    let char_rect = rect(750.0, 100.0, 1.0, 18.0);
    let pane = rect(0.0, 0.0, 800.0, 600.0);
    let pos = popup_position(char_rect, egui::vec2(200.0, 80.0), pane);
    assert_eq!(pos.x, 600.0); // pane_rect.right() - popup width
    assert_eq!(pos.y, 118.0); // y unaffected by the x clamp
}

#[test]
fn popup_position_near_bottom_edge_goes_above_the_row_instead_of_covering_it() {
    let char_rect = rect(0.0, 550.0, 1.0, 18.0);
    let pane = rect(0.0, 0.0, 800.0, 600.0);
    let pos = popup_position(char_rect, egui::vec2(200.0, 80.0), pane);
    assert_eq!(pos.x, 0.0); // x unaffected by the flip
    assert_eq!(pos.y, 470.0); // char_rect.top() - popup height
}

#[test]
fn popup_position_taller_than_the_room_below_but_with_less_room_above_stays_below() {
    let char_rect = rect(0.0, 100.0, 1.0, 18.0);
    let pane = rect(0.0, 0.0, 800.0, 300.0);
    let pos = popup_position(char_rect, egui::vec2(200.0, 250.0), pane);
    assert_eq!(pos.y, 50.0); // clamped to pane bottom, as before
}

#[test]
fn list_max_height_caps_at_twelve_rows() {
    let char_rect = rect(0.0, 100.0, 1.0, 18.0);
    let pane = rect(0.0, 0.0, 800.0, 2000.0);
    assert_eq!(list_max_height(char_rect, pane, 20.0, 10.0), 240.0);
}

#[test]
fn list_max_height_fits_the_larger_side_of_the_row_without_covering_it() {
    // 100 points above the row, 82 below: the list (plus its 10-point
    // frame) fits the 100 above.
    let char_rect = rect(0.0, 100.0, 1.0, 18.0);
    let pane = rect(0.0, 0.0, 800.0, 200.0);
    let height = list_max_height(char_rect, pane, 20.0, 10.0);
    assert_eq!(height, 90.0);
    let pos = popup_position(char_rect, egui::vec2(200.0, height + 10.0), pane);
    assert_eq!(pos.y, 0.0);
    assert!(pos.y + height + 10.0 <= char_rect.top());
}

#[test]
fn popup_position_oversized_popup_stays_flush_with_the_near_edge_instead_of_going_negative() {
    // Popup (200x80) is bigger than the pane (100x50) in both
    // dimensions — "one row below the caret" (y=18) can't be honored
    // at all here, so the y clamp wins and pins it flush to the pane's
    // top edge instead of pushing it off-screen.
    let char_rect = rect(0.0, 0.0, 1.0, 18.0);
    let pane = rect(0.0, 0.0, 100.0, 50.0);
    let pos = popup_position(char_rect, egui::vec2(200.0, 80.0), pane);
    assert_eq!(pos, egui::pos2(0.0, 0.0));
}

#[test]
fn insert_completion_replaces_the_typed_prefix_with_the_label() {
    let (text, cursor) = insert_completion("foo.ba", 4, 6, &item("bar"));
    assert_eq!(text, "foo.bar");
    assert_eq!(cursor, 7);
}

#[test]
fn insert_completion_with_no_prefix_typed_yet_just_inserts_the_label() {
    let (text, cursor) = insert_completion("foo.", 4, 4, &item("bar"));
    assert_eq!(text, "foo.bar");
    assert_eq!(cursor, 7);
}

#[test]
fn insert_completion_a_zero_arg_method_places_the_cursor_after_the_closing_paren() {
    let (text, cursor) = insert_completion("foo.ru", 4, 6, &method_item("run", false));
    assert_eq!(text, "foo.run()");
    assert_eq!(cursor, text.chars().count());
}

#[test]
fn what_an_item_is_written_as_goes_in_for_its_label() {
    let item = CompletionItem { written: Some("Mappers.toDto".to_string()), ..method_item("toDto", true) };
    assert_eq!(insert_completion("x = toD", 4, 7, &item), ("x = Mappers.toDto()".to_string(), 18));
}

#[test]
fn insert_completion_a_parameterized_method_places_the_cursor_between_the_parens() {
    let (text, cursor) = insert_completion("foo.co", 4, 6, &method_item("compute", true));
    assert_eq!(text, "foo.compute()");
    assert_eq!(&text[..cursor], "foo.compute(");
}

#[test]
fn a_method_given_a_lambda_goes_in_with_one() {
    let accepted = |text: &str, names: &[&str], after_others: bool| {
        let names = names.iter().map(|name| name.to_string()).collect();
        let item = CompletionItem { lambda: Some(TakenLambda { names, after_others, told_by: String::new() }), ..method_item("csrf", true) };
        let (typed, after) = text.split_once('|').unwrap();
        let end = typed.chars().count();
        let (text, cursor) = insert_completion(&format!("{typed}{after}"), end - 2, end, &item);
        let at = char_to_byte(&text, cursor);
        format!("{}|{}", &text[..at], &text[at..])
    };
    let alone = |text: &str| accepted(text, &[], false);
    assert_eq!(alone("http.cs|"), "http.csrf { | }");
    assert_eq!(alone("cs|\n}"), "csrf { | }\n}");
    // One that has its function already keeps it.
    assert_eq!(alone("cs| { disable() }"), "csrf| { disable() }");
    assert_eq!(alone("cs|{ }"), "csrf|{ }");
    assert_eq!(alone("cs|(by)"), "csrf|(by)");
    // More than one parameter has to be named.
    assert_eq!(accepted("cs|", &["at", "order"], false), "csrf { at, order -> | }");
    // Other values come first.
    assert_eq!(accepted("cs|", &[], true), "csrf(|) { }");
    assert_eq!(accepted("cs|", &["sum", "order"], true), "csrf(|) { sum, order -> }");
    assert_eq!(accepted("cs| { it }", &[], true), "csrf(|) { it }");
    assert_eq!(accepted("cs|(1) { it }", &[], true), "csrf|(1) { it }");
}

#[test]
fn a_method_that_is_called_already_keeps_its_arguments() {
    for has_params in [true, false] {
        let (text, cursor) = insert_completion("foo.co(1)", 4, 6, &method_item("compute", has_params));
        assert_eq!((text.as_str(), cursor), ("foo.compute(1)", 11));
    }
    // Another block's brace is not the call's.
    let (text, _) = insert_completion("if (co) { }", 4, 6, &method_item("isOpen", false));
    assert_eq!(text, "if (isOpen()) { }");
    let (text, _) = insert_completion("for (a in co {", 10, 12, &method_item("all", false));
    assert_eq!(text, "for (a in all() {");
}

#[test]
fn bare_label_and_has_params_strips_a_signature_decorated_label() {
    let (name, has_params) = bare_label_and_has_params("add(E e) : boolean");
    assert_eq!(name, "add");
    assert!(has_params);
}

#[test]
fn bare_label_and_has_params_a_zero_arg_method_has_no_params() {
    let (name, has_params) = bare_label_and_has_params("run() : void");
    assert_eq!(name, "run");
    assert!(!has_params);
}

#[test]
fn bare_label_and_has_params_a_plain_field_label_is_unchanged() {
    let (name, has_params) = bare_label_and_has_params("length");
    assert_eq!(name, "length");
    assert!(!has_params);
}

#[test]
fn from_lsp_response_maps_kind_strips_signatures_and_reads_detail() {
    let value = serde_json::json!([
        { "label": "add(E e) : boolean", "kind": 2, "detail": "boolean" },
        { "label": "length", "kind": 5, "detail": "int" },
        { "label": "class", "kind": 14 },
        { "label": "SomeInterface", "kind": 8 }
    ]);
    let items: Vec<CompletionItem> = from_lsp_response(value).items.into_iter().map(|c| c.item).collect();
    assert_eq!(items[0].label, "add");
    assert_eq!(items[0].kind, CompletionKind::Method);
    assert!(items[0].has_params);
    assert_eq!(items[0].detail.as_deref(), Some("boolean"));
    assert_eq!(items[1].label, "length");
    assert_eq!(items[1].kind, CompletionKind::Field);
    assert_eq!(items[2].kind, CompletionKind::Keyword);
    // CLASS (7)/INTERFACE (8)/... aren't in the explicit mapping table —
    // fall back to the neutral `Word` kind rather than inventing a new
    // `CompletionKind` variant for every LSP kind this popup has no
    // special insertion/rendering behavior for.
    assert_eq!(items[3].kind, CompletionKind::Word);
}

#[test]
fn from_lsp_response_never_trusts_a_snippet_formatted_insert_text() {
    // A real server may send `insertText: "add($0)"`/`insertTextFormat:
    // Snippet` for a method; this decode step must never use that
    // field at all (only `label`, which the protocol never allows to
    // be a snippet itself) — otherwise raw `$0` tab-stop syntax would
    // land in the user's own buffer.
    let value = serde_json::json!([
        { "label": "add(E e) : boolean", "kind": 2, "insertText": "add($0)", "insertTextFormat": 2 }
    ]);
    let items: Vec<CompletionItem> = from_lsp_response(value).items.into_iter().map(|c| c.item).collect();
    assert_eq!(items[0].label, "add");
    assert!(!items[0].label.contains('$'));
}

#[test]
fn from_lsp_response_handles_the_completion_list_wrapper_shape() {
    let value = serde_json::json!({
        "isIncomplete": false,
        "items": [{ "label": "size", "kind": 2 }]
    });
    let items: Vec<CompletionItem> = from_lsp_response(value).items.into_iter().map(|c| c.item).collect();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].label, "size");
}

#[test]
fn from_lsp_response_a_null_response_is_an_empty_list() {
    assert!(from_lsp_response(serde_json::Value::Null).items.is_empty());
}

fn lsp_item(label: &str, detail: Option<&str>) -> LspCandidate {
    LspCandidate {
        item: CompletionItem {
            label: label.to_string(),
            kind: CompletionKind::Word,
            detail: detail.map(str::to_string),
            has_params: false,
            is_common: false,
            lambda: None,
            import: None,
            written: None,
        },
        additional_edits: Vec::new(),
        unresolved: None,
        insertion: None,
        asks_again: false,
    }
}

#[test]
fn a_server_item_replaces_the_local_word_with_its_label() {
    let mut state = CompletionState::open(0, vec![item("Task"), item("size")]);
    state.merge_candidates(vec![lsp_item("Task", Some("com.example.Task")), lsp_item("get", None)]);
    let rows: Vec<(&str, Option<&str>)> =
        state.candidates.iter().map(|c| (c.label.as_str(), c.detail.as_deref())).collect();
    assert_eq!(rows, vec![("size", None), ("Task", Some("com.example.Task")), ("get", None)]);
}

#[test]
fn server_items_sharing_a_name_but_not_a_detail_both_show() {
    let mut state = CompletionState::open(0, Vec::new());
    state.merge_candidates(vec![
        lsp_item("List", Some("java.util.List")),
        lsp_item("List", Some("java.awt.List")),
        lsp_item("List", Some("java.util.List")),
    ]);
    let details: Vec<Option<&str>> = state.candidates.iter().map(|c| c.detail.as_deref()).collect();
    assert_eq!(details, vec![Some("java.util.List"), Some("java.awt.List")]);
}

#[test]
fn a_later_reply_replaces_the_earlier_one_and_keeps_local_templates() {
    let template = CompletionItem {
        label: "sout".to_string(),
        kind: CompletionKind::Template,
        detail: None,
        has_params: false,
        is_common: false,
        lambda: None,
        import: None,
        written: None,
    };
    let mut state = CompletionState::open(0, vec![template]);
    state.merge_candidates(vec![lsp_item("ArrayDeque", None), lsp_item("sout", None)]);
    state.merge_candidates(vec![lsp_item("ArrayList", None)]);
    let labels: Vec<&str> = state.candidates.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, vec!["sout", "ArrayList"]);
}

#[test]
fn an_incomplete_reply_asks_for_a_refresh_until_one_is_in_flight() {
    let (tx, rx) = std::sync::mpsc::channel();
    let mut state = CompletionState::open(0, Vec::new());
    state.set_pending_lsp(rx, 0);
    tx.send(Ok(serde_json::json!({ "isIncomplete": true, "items": [{ "label": "ArrayList" }] })))
        .unwrap();
    state.poll_lsp();
    assert!(!state.wants_lsp_refresh(0), "it was the answer for this prefix");
    assert!(state.wants_lsp_refresh(1));
    let (_tx2, rx2) = std::sync::mpsc::channel();
    state.set_pending_lsp(rx2, 0);
    assert!(!state.wants_lsp_refresh(1), "one request at a time");
}

fn annotation(path: &str) -> CompletionItem {
    CompletionItem {
        label: path.rsplit('.').next().unwrap().to_string(),
        kind: CompletionKind::Annotation,
        detail: Some(path.to_string()),
        has_params: false,
        is_common: false,
        lambda: None,
        import: None,
        written: None,
    }
}

#[test]
fn a_known_annotation_is_not_listed_again_for_the_server_and_its_namesakes_are_kept() {
    let mut state = CompletionState::open(0, vec![annotation("lombok.Data"), annotation("lombok.Value")]);
    state.merge_candidates(vec![
        lsp_item("Data", Some("lombok.Data")),
        lsp_item("Value", None),
        lsp_item("Value", Some("com.example.Value")),
        lsp_item("DataAmount", Some("jdk.jfr.DataAmount")),
    ]);
    let details: Vec<&str> = state.visible("", 0).iter().filter_map(|c| c.detail.as_deref()).collect();
    assert_eq!(details, ["lombok.Data", "lombok.Value", "com.example.Value", "jdk.jfr.DataAmount"]);
    assert!(state.server_candidate(&annotation("lombok.Data")).is_none(), "accepted as the annotation it is");
}

#[test]
fn known_annotations_rank_before_the_servers_items_but_after_the_name_typed_in_full() {
    let items = [item("Company"), item("Com"), annotation("a.ComponentScan"), annotation("a.Component")];
    let ranked = |prefix| -> Vec<&str> { filter_and_rank(&items, prefix).iter().map(|c| c.label.as_str()).collect() };
    assert_eq!(ranked("Com"), ["Com", "Component", "ComponentScan", "Company"]);
    assert_eq!(ranked("Comp"), ["Component", "ComponentScan", "Company"]);
}

#[test]
fn additional_edits_come_back_for_the_accepted_server_item_only() {
    let (tx, rx) = std::sync::mpsc::channel();
    let mut state = CompletionState::open(0, vec![item("local")]);
    state.set_pending_lsp(rx, 0);
    tx.send(Ok(serde_json::json!([{
        "label": "ArrayList - java.util",
        "detail": "java.util.ArrayList",
        "additionalTextEdits": [{
            "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 0 } },
            "newText": "import java.util.ArrayList;\n"
        }]
    }])))
    .unwrap();
    state.poll_lsp();
    let array_list = state.candidates.iter().find(|c| c.label == "ArrayList").cloned().unwrap();
    assert_eq!(state.accept("Arr", 3, &array_list).0, "import java.util.ArrayList;\nArrayList");
    assert_eq!(state.accept("lo", 2, &item("local")).0, "local");
}

/// A popup anchored at `anchor`, holding the server's `items`, asked for with
/// the caret at `asked_at`.
fn answered(anchor: usize, asked_at: usize, items: serde_json::Value) -> CompletionState {
    let (tx, rx) = std::sync::mpsc::channel();
    let mut state = CompletionState::open(anchor, Vec::new());
    state.set_pending_lsp(rx, asked_at);
    tx.send(Ok(items)).unwrap();
    state.poll_lsp();
    state
}

#[test]
fn an_attribute_goes_in_with_its_quotes_and_asks_for_its_values() {
    let state = answered(
        7,
        8,
        serde_json::json!([{
            "label": "type",
            "kind": 12,
            "insertTextFormat": 2,
            "textEdit": {
                "range": { "start": { "line": 0, "character": 7 }, "end": { "line": 0, "character": 8 } },
                "newText": "type=\"$1\""
            },
            "command": { "title": "Suggest", "command": "editor.action.triggerSuggest" }
        }]),
    );
    let text = "<input ty>";
    let row = state.visible(text, 9)[0].clone();
    assert_eq!(state.accept(text, 9, &row), ("<input type=\"\">".to_string(), 13));
    assert!(state.asks_again(&row));
}

#[test]
fn names_that_are_not_identifiers_are_listed_whole() {
    let state = answered(
        0,
        0,
        serde_json::json!([
            { "label": "font-size", "kind": 10, "insertText": "font-size: $0;", "insertTextFormat": 2 },
            { "label": "!DOCTYPE", "kind": 10, "insertText": "!DOCTYPE html>" },
            { "label": "linear-gradient", "kind": 3, "insertText": "linear-gradient($0)", "insertTextFormat": 2 },
            { "label": "::before", "kind": 3, "insertText": "::before" },
            { "label": "List<E> - java.util", "kind": 8, "insertText": "List" },
            { "label": "add(E e) : boolean", "kind": 2, "insertText": "add($0)", "insertTextFormat": 2 },
            { "label": "aria-label" }
        ]),
    );
    let labels: Vec<&str> = state.candidates.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, ["font-size", "!DOCTYPE", "linear-gradient", "::before", "List", "add", "aria-label"]);
    let accepted: Vec<(String, usize)> = state.candidates.iter().map(|c| state.accept("", 0, c)).collect();
    assert_eq!(accepted[0], ("font-size: ;".to_string(), 11));
    assert_eq!(accepted[1].0, "!DOCTYPE html>");
    assert_eq!(accepted[2], ("linear-gradient()".to_string(), 16));
    assert_eq!(accepted[3].0, "::before");
    assert_eq!(accepted[4].0, "List");
    assert_eq!(accepted[5], ("add()".to_string(), 4));
}

fn insert_at(line: u32, character: u32, text: &str) -> lsp_types::TextEdit {
    let position = lsp_types::Position { line, character };
    lsp_types::TextEdit {
        range: lsp_types::Range { start: position, end: position },
        new_text: text.to_string(),
    }
}

#[test]
fn apply_additional_edits_adds_the_import_and_moves_the_cursor_past_it() {
    let completed = "class A {\n    ArrayList\n}\n".to_string();
    let anchor = completed.find("ArrayList").unwrap();
    let cursor = completed[..anchor + "ArrayList".len()].chars().count();
    let import = "import java.util.ArrayList;\n";
    let (text, cursor_after) =
        apply_additional_edits(completed, anchor, cursor, &[insert_at(0, 0, import)]);
    assert_eq!(text, format!("{import}class A {{\n    ArrayList\n}}\n"));
    assert_eq!(cursor_after, cursor + import.chars().count());
}

#[test]
fn apply_additional_edits_skips_edits_reaching_past_the_typed_word() {
    let completed = "class A {\n    ArrayList\n}\n".to_string();
    let anchor = completed.find("ArrayList").unwrap();
    let (text, cursor_after) =
        apply_additional_edits(completed.clone(), anchor, 9, &[insert_at(2, 0, "// after\n")]);
    assert_eq!(text, completed);
    assert_eq!(cursor_after, 9);
}

#[test]
fn poll_lsp_merges_a_successful_response_and_clears_the_pending_request() {
    let (tx, rx) = std::sync::mpsc::channel();
    let mut state = CompletionState::open(0, vec![item("add")]);
    state.set_pending_lsp(rx, 0);
    tx.send(Ok(serde_json::json!([{ "label": "size", "kind": 2 }])))
        .unwrap();
    state.poll_lsp();
    assert!(state.pending_lsp.is_none());
    let labels: Vec<&str> = state.candidates.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, vec!["add", "size"]);
}

#[test]
fn poll_lsp_a_disconnected_channel_clears_pending_without_panicking() {
    let mut state = CompletionState::open(0, vec![item("add")]);
    let (tx, rx) = std::sync::mpsc::channel();
    drop(tx);
    state.set_pending_lsp(rx, 0);
    state.poll_lsp();
    assert!(state.pending_lsp.is_none());
    assert_eq!(state.candidates.len(), 1);
}

#[test]
fn has_pending_lsp_is_true_until_a_response_is_polled() {
    // Regression coverage for a real bug this popup's own live-verify
    // hit: a dot-completion popup opened with zero *local* candidates
    // (a JDK/stdlib-typed receiver) stays empty for however many
    // frames a real server takes to reply — `widget.rs`'s own two
    // "close the popup if its filtered list is empty" checks both key
    // off this method specifically so neither one closes a popup an
    // async reply could still populate.
    let mut state = CompletionState::open(0, Vec::new());
    assert!(!state.has_pending_lsp());
    let (tx, rx) = std::sync::mpsc::channel();
    state.set_pending_lsp(rx, 0);
    assert!(state.has_pending_lsp());
    // Still nothing sent — still pending after a poll.
    state.poll_lsp();
    assert!(state.has_pending_lsp());
    tx.send(Ok(serde_json::json!([]))).unwrap();
    state.poll_lsp();
    assert!(!state.has_pending_lsp());
}

#[test]
fn a_words_popup_looks_names_up_once_for_each_word() {
    let named = |label: &str| CompletionItem { kind: CompletionKind::Type, import: Some(format!("shop.{label}")), ..item(label) };
    let labels = |state: &CompletionState, text: &str| -> Vec<(String, bool)> {
        state.visible(text, text.len()).into_iter().map(|item| (item.label.clone(), item.import.is_some())).collect()
    };
    let mut state = CompletionState::open_for_a_word(0, vec![item("Order"), item("Orbit")]);
    state.follow_names("Or", 2, |word, byte| {
        assert_eq!((word, byte), ("Or", 0));
        vec![named("Order"), named("OrderDto")]
    });
    state.follow_names("Or", 2, |_, _| unreachable!("the same word"));
    let expected = [("Orbit", false), ("Order", true), ("OrderDto", true)];
    assert_eq!(labels(&state, "Or"), expected.map(|(label, import)| (label.to_string(), import)), "the word gives way");
    state.follow_names("Orb", 3, |_, _| Vec::new());
    assert_eq!(labels(&state, "Or"), [("Orbit".to_string(), false), ("Order".to_string(), false)]);

    let mut members = CompletionState::open(0, vec![item("id")]);
    members.follow_names("Or", 2, |_, _| unreachable!("not a word's"));
}

#[test]
fn a_words_popup_has_the_members_it_may_name() {
    let member = |label: &str, kind| CompletionItem { kind, detail: Some("Order".to_string()), ..item(label) };
    let rows = |state: &CompletionState, prefix: &str| -> Vec<(String, CompletionKind)> {
        state.visible(prefix, prefix.len()).into_iter().map(|item| (item.label.clone(), item.kind)).collect()
    };
    let text = "or order orderBy(1) = this.orderAll + orderBy (2) it::orderAll";
    let words = ["order", "orderBy", "orderAll", "orderly"].map(item).to_vec();
    let mut state = CompletionState::open_for_a_word(0, words);
    let members = || vec![member("order", CompletionKind::Method), member("orderBy", CompletionKind::Method), member("orderAll", CompletionKind::Method)];
    state.follow_members(text, None, |byte| {
        assert_eq!(byte, 0);
        members()
    });
    // `order` is also the name of a value, which the method is not.
    let expected = [
        ("order", CompletionKind::Word),
        ("order", CompletionKind::Method),
        ("orderBy", CompletionKind::Method),
        ("orderly", CompletionKind::Word),
        ("orderAll", CompletionKind::Method),
    ];
    assert_eq!(rows(&state, "or"), expected.map(|(label, kind)| (label.to_string(), kind)));

    state.follow_members(text, None, |_| unreachable!("the same library"));
    state.follow_names("orderA", 6, |_, _| vec![CompletionItem { kind: CompletionKind::Type, ..item("orderAll") }]);
    assert_eq!(rows(&state, "orderA"), [("orderAll".to_string(), CompletionKind::Method)], "a member hides what is declared elsewhere");
    state.follow_members(text, Some(1), |_| Vec::new());
    assert_eq!(rows(&state, "orderB"), [("orderBy".to_string(), CompletionKind::Word)], "another library");

    let mut members_of_value = CompletionState::open(0, vec![item("id")]);
    members_of_value.follow_members(text, None, |_| unreachable!("not a word's"));
}

#[test]
fn a_new_name_is_listed_once_and_first_whatever_the_server_adds() {
    let suggested = CompletionItem { kind: CompletionKind::NewName, ..item("orderService") };
    let mut state = CompletionState::open_for_a_new_name(0, vec![item("Order"), item("order"), suggested]);
    let (tx, rx) = std::sync::mpsc::channel();
    state.set_pending_lsp(rx, 2);
    tx.send(Ok(serde_json::json!([{ "label": "orderService" }, { "label": "Orders" }, { "label": "ordered" }]))).unwrap();
    state.poll_lsp();

    let labels = |typed: &str| state.visible(typed, typed.len()).iter().map(|item| item.label.clone()).collect::<Vec<_>>();
    assert_eq!(labels("or"), ["orderService", "order", "ordered"]);
    assert_eq!(labels(""), ["orderService", "order", "ordered"]);
}

/// The label of a function that extends a type leaves its parameters out.
#[test]
fn a_servers_function_goes_in_with_the_lambda_it_takes() {
    test_support::install_grammars();
    let mut state = CompletionState::open(0, Vec::new());
    state.language = Some(Language::Kotlin);
    let (tx, rx) = std::sync::mpsc::channel();
    state.set_pending_lsp(rx, 0);
    let item = |label: &str, detail: &str| serde_json::json!({ "label": label, "kind": 3, "detail": detail });
    tx.send(Ok(serde_json::json!([
        item("filter", "inline fun <T> Iterable<T>.filter(predicate: (T) -> Boolean): List<T>"),
        item("take", "fun <T> Iterable<T>.take(n: Int): List<T>"),
        item("none()", "fun none(): Unit"),
    ])))
    .unwrap();
    state.poll_lsp();
    let accepted = |label: &str| {
        let item = state.candidates.iter().find(|item| item.label == label).unwrap();
        state.accept("", 0, item)
    };
    assert_eq!(accepted("filter"), ("filter {  }".to_string(), 9));
    assert_eq!(accepted("take"), ("take()".to_string(), 5));
    assert_eq!(accepted("none"), ("none()".to_string(), 6));
}

/// The rows `show_list` lays out of `count`, `selected` chosen, once it has
/// settled, and how wide the popup is.
fn rows_laid_out(ctx: &egui::Context, count: usize, selected: usize) -> (Vec<usize>, f32) {
    let id = egui::Id::new("list");
    let laid_out = std::cell::RefCell::new(Vec::new());
    for _ in 0..30 {
        laid_out.borrow_mut().clear();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))),
            predicted_dt: 0.1,
            ..Default::default()
        };
        let _ = ctx.run_ui(input, |ui| {
            let word = egui::Rect::from_min_size(egui::pos2(100.0, 50.0), egui::vec2(8.0, 16.0));
            let text = |row: usize| {
                laid_out.borrow_mut().push(row);
                egui::text::LayoutJob::single_section(format!("handleOrder{row}"), egui::TextFormat::default())
            };
            show_list(ui, id, word, ui.max_rect(), count, text, selected);
        });
    }
    let width = ctx.memory(|mem| mem.area_rect(id)).expect("shown").width();
    let mut rows = laid_out.into_inner();
    rows.sort_unstable();
    rows.dedup();
    (rows, width)
}

#[test]
fn a_long_list_lays_out_only_the_rows_in_sight() {
    let ctx = egui::Context::default();
    let (top, _) = rows_laid_out(&ctx, 5_000, 0);
    assert!(top.contains(&0) && (5..30).contains(&top.len()), "{top:?}");

    // One chosen from out of sight is scrolled to, and the popup does not
    // narrow on the way back.
    let (bottom, wide) = rows_laid_out(&ctx, 5_000, 4_999);
    assert!(bottom.contains(&4_999) && bottom.len() < 30, "{bottom:?}");
    let (back, width) = rows_laid_out(&ctx, 5_000, 0);
    assert!(back.contains(&0) && width == wide, "{back:?} {width} {wide}");
}

#[test]
fn a_list_shorter_than_the_popup_lays_out_all_its_rows() {
    assert_eq!(rows_laid_out(&egui::Context::default(), 3, 2).0, [0, 1, 2]);
}
