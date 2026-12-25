use super::*;

#[test]
fn comments_and_trailing_commas_go_and_strings_stay() {
    let text = r#"{
        // a line
        "url": "https://a.b/*c*/", /* a "block" */
        "quote": "\\\"//",
        "list": [1, 2, /* last */ ],
    }"#;
    let plain = strip_json_comments(text);
    let gone: String = plain.split_whitespace().collect();
    assert_eq!(gone, r#"{"url":"https://a.b/*c*/","quote":"\\\"//","list":[1,2]}"#);
}

#[test]
fn plain_json_is_left_as_it_is() {
    let text = "{ \"a\": [1, 2], \"b\": {} }\n";
    assert_eq!(strip_json_comments(text), text);
}
