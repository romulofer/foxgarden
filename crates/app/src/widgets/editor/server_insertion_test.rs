use super::*;

fn item(value: serde_json::Value) -> lsp_types::CompletionItem {
    serde_json::from_value(value).expect("a completion item")
}

fn edit(start: u32, end: u32, new_text: &str, format: u32) -> ServerInsertion {
    ServerInsertion::from_item(&item(serde_json::json!({
        "label": "x",
        "insertTextFormat": format,
        "textEdit": {
            "range": { "start": { "line": 0, "character": start }, "end": { "line": 0, "character": end } },
            "newText": new_text
        }
    })))
    .expect("an insertion")
}

/// `marked`'s text with `insertion` accepted at its `|`, the caret marked.
fn accepted(insertion: &ServerInsertion, marked: &str, anchor: usize, asked_at: usize) -> String {
    let cursor = marked.find('|').unwrap();
    let text = marked.replacen('|', "", 1);
    let range = insertion.replaced_range(&text, anchor, asked_at, cursor).expect("a range that fits");
    let (mut new_text, caret) = insertion.apply(&text, range);
    let at = new_text.char_indices().nth(caret).map_or(new_text.len(), |(at, _)| at);
    new_text.insert(at, '|');
    new_text
}

#[test]
fn a_snippet_leaves_the_caret_at_its_first_stop() {
    assert_eq!(expand_snippet("class=\"$1\""), ("class=\"\"".to_string(), 7));
    assert_eq!(expand_snippet("data-$1=\"$2\""), ("data-=\"\"".to_string(), 5));
    assert_eq!(expand_snippet("font-size: $0;"), ("font-size: ;".to_string(), 11));
    assert_eq!(expand_snippet("disabled"), ("disabled".to_string(), 8));
}

#[test]
fn a_snippets_defaults_choices_and_escapes_are_plain_text() {
    assert_eq!(expand_snippet("f(${1:a${2:b}}, c)$0"), ("f(ab, c)".to_string(), 2));
    assert_eq!(expand_snippet("${1|on,off|};"), ("on;".to_string(), 0));
    assert_eq!(expand_snippet("a\\$1 \\} ${1} $x {b}"), ("a$1 }  $x {b}".to_string(), 6));
}

#[test]
fn an_accepted_item_replaces_the_servers_range() {
    // `<div cl>`, asked after `c`, one more letter typed since.
    assert_eq!(accepted(&edit(5, 6, "class=\"$1\"", 2), "<div cl|>", 5, 6), "<div class=\"|\">");
    // A range reaching over the rest of the name replaces that too.
    assert_eq!(accepted(&edit(5, 10, "class", 1), "<div cl|ass=\"x\">", 5, 7), "<div class|=\"x\">");
    // One starting before the anchor takes the character before it.
    assert_eq!(accepted(&edit(1, 3, "[\"a-b\"]", 1), "o.a|", 2, 3), "o[\"a-b\"]|");
    // A letter deleted since the request.
    assert_eq!(accepted(&edit(1, 3, "div", 1), "<d|>", 1, 3), "<div|>");
    // Wide characters before it: the server counts UTF-16 units.
    assert_eq!(accepted(&edit(3, 4, "b-c", 1), "\u{1F98A} b|", 5, 6), "\u{1F98A} b-c|");
}

#[test]
fn a_range_the_text_no_longer_has_is_refused() {
    assert_eq!(edit(40, 41, "x", 1).replaced_range("<d>", 1, 2, 2), None);
}

#[test]
fn the_row_names_what_is_inserted_without_the_servers_decoration() {
    let plain = |text: &str| ServerInsertion { text: text.to_string(), caret: 0, range: None };
    assert_eq!(plain("font-size: ;").row_label("font-size"), Some("font-size"));
    assert_eq!(plain("\"datetime-local\"").row_label("datetime-local"), Some("datetime-local"));
    assert_eq!(plain("\"commonjs\"").row_label("\"commonjs\""), Some("commonjs"));
    assert_eq!(plain("List").row_label("List - java.util"), Some("List"));
    assert_eq!(plain("aria-label").row_label("aria-label?"), Some("aria-label"));
    assert_eq!(plain("List").row_label("List<E> - java.util"), None);
}

#[test]
fn an_item_with_nothing_but_a_label_or_with_several_lines_has_no_insertion() {
    assert_eq!(ServerInsertion::from_item(&item(serde_json::json!({ "label": "a-b" }))), None);
    assert_eq!(ServerInsertion::from_item(&item(serde_json::json!({ "label": "for", "insertText": "for\nend" }))), None);
}
