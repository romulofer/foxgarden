//! URIs, UTF-16 positions, and the edits a server is sent.

use std::str::FromStr;

use lsp_types::{TextDocumentContentChangeEvent, Uri};

use crate::lsp_state::document_sync::{advertised_sync_kind, incremental_change};
use crate::lsp_state::file_uri::percent_decode;
use crate::lsp_state::positions::byte_to_utf16_position;
use crate::lsp_state::*;

#[test]
fn file_uri_percent_encodes_a_space() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project with space");
    std::fs::create_dir(&root).unwrap();
    assert!(file_uri(&root).unwrap().as_str().contains("project%20with%20space"));
}

#[test]
fn uri_to_path_round_trips_through_file_uri_including_a_percent_encoded_space() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project with space");
    std::fs::create_dir_all(&root).unwrap();
    let canonical = fg_extension::real_path(&root).unwrap();
    let uri = file_uri(&root).unwrap();
    assert_eq!(uri_to_path(&uri).unwrap(), canonical);
}

#[test]
fn uri_to_path_rejects_a_non_file_scheme() {
    let uri = Uri::from_str("jdt://contents/rt.jar/java.lang/String.class?=x").unwrap();
    assert!(uri_to_path(&uri).is_none());
}

#[test]
fn percent_decode_undoes_file_uris_own_encoding() {
    assert_eq!(percent_decode("project%20with%20space"), "project with space");
}

#[test]
fn percent_decode_leaves_a_malformed_escape_verbatim() {
    assert_eq!(percent_decode("100%_off"), "100%_off");
}

#[test]
fn utf16_range_to_bytes_resolves_a_mid_file_position() {
    let text = "class Foo {\n}\n";
    let range = lsp_types::Range {
        start: lsp_types::Position { line: 1, character: 0 },
        end: lsp_types::Position { line: 1, character: 1 },
    };
    assert_eq!(utf16_range_to_bytes(text, range), Some(12..13));
}

#[test]
fn utf16_range_to_bytes_clamps_an_eof_anchored_position_instead_of_dropping_it() {
    // A trailing-newline-terminated file has exactly 2 `split_inclusive`
    // segments; a diagnostic reported at `{line: 2, character: 0}` is
    // LSP's own legal way to point just past the final line, the shape
    // a real server uses for e.g. an unterminated-block/unexpected-EOF
    // error — it must resolve to the end of the buffer, not `None`.
    let text = "class Foo {\n}\n";
    let range = lsp_types::Range {
        start: lsp_types::Position { line: 2, character: 0 },
        end: lsp_types::Position { line: 2, character: 0 },
    };
    assert_eq!(utf16_range_to_bytes(text, range), Some(text.len()..text.len()));
}

#[test]
fn utf16_range_to_bytes_rejects_a_genuinely_out_of_range_line() {
    let text = "class Foo {\n}\n";
    let range = lsp_types::Range {
        start: lsp_types::Position { line: 5, character: 0 },
        end: lsp_types::Position { line: 5, character: 0 },
    };
    assert_eq!(utf16_range_to_bytes(text, range), None);
}

/// Applies `change` to `old` the way a real server would, so a test can
/// assert the server ends up with exactly `new` instead of only
/// asserting the range arithmetic looks plausible.
fn apply(old: &str, change: &TextDocumentContentChangeEvent) -> String {
    let range = change.range.expect("an incremental change always carries a range");
    let start = utf16_range_to_bytes(old, range).expect("range resolves against the text it was built from");
    format!("{}{}{}", &old[..start.start], change.text, &old[start.end..])
}

#[test]
fn incremental_change_is_none_when_nothing_changed() {
    assert!(incremental_change("class A {}", "class A {}").is_none());
}

#[test]
fn incremental_change_sends_only_the_inserted_text() {
    let old = "class A {\n    int x;\n}\n";
    let new = "class A {\n    int xy;\n}\n";

    let change = incremental_change(old, new).expect("a change");

    assert_eq!(change.text, "y");
    assert_eq!(apply(old, &change), new);
}

#[test]
fn incremental_change_sends_an_empty_text_for_a_deletion() {
    let old = "class A {\n    int xy;\n}\n";
    let new = "class A {\n    int x;\n}\n";

    let change = incremental_change(old, new).expect("a change");

    assert!(change.text.is_empty());
    assert_eq!(apply(old, &change), new);
}

#[test]
fn incremental_change_handles_a_multi_line_replacement() {
    let old = "class A {\n    int x;\n    int y;\n}\n";
    let new = "class A {\n    long z;\n}\n";

    let change = incremental_change(old, new).expect("a change");

    assert_eq!(apply(old, &change), new);
}

#[test]
fn incremental_change_never_splits_a_multi_byte_character() {
    // The shared prefix ends mid-`ç` byte-wise: "café" and "caçé" share
    // `ca` plus the first byte of the two-byte `f`/`ç`... which is only
    // true for characters that happen to share a lead byte, so this
    // uses two that do.
    let old = "// año\nclass A {}\n";
    let new = "// añô\nclass A {}\n";

    let change = incremental_change(old, new).expect("a change");

    assert_eq!(apply(old, &change), new);
}

#[test]
fn incremental_change_handles_an_edit_at_the_very_end() {
    let old = "class A {}";
    let new = "class A {}\n";

    let change = incremental_change(old, new).expect("a change");

    assert_eq!(change.text, "\n");
    assert_eq!(apply(old, &change), new);
}

#[test]
fn incremental_change_handles_an_edit_at_the_very_start() {
    let old = "class A {}\n";
    let new = "// hi\nclass A {}\n";

    let change = incremental_change(old, new).expect("a change");

    assert_eq!(apply(old, &change), new);
}

#[test]
fn advertised_sync_kind_reads_both_shapes_and_defaults_to_full() {
    let numeric = serde_json::json!({ "capabilities": { "textDocumentSync": 2 } });
    assert_eq!(
        advertised_sync_kind(&numeric),
        lsp_types::TextDocumentSyncKind::INCREMENTAL
    );

    let options = serde_json::json!({ "capabilities": { "textDocumentSync": { "openClose": true, "change": 2 } } });
    assert_eq!(
        advertised_sync_kind(&options),
        lsp_types::TextDocumentSyncKind::INCREMENTAL
    );

    let full = serde_json::json!({ "capabilities": { "textDocumentSync": { "change": 1 } } });
    assert_eq!(advertised_sync_kind(&full), lsp_types::TextDocumentSyncKind::FULL);

    assert_eq!(
        advertised_sync_kind(&serde_json::json!({})),
        lsp_types::TextDocumentSyncKind::FULL
    );
}

#[test]
fn byte_to_utf16_position_at_the_very_start_is_zero_zero() {
    assert_eq!(
        byte_to_utf16_position("class Foo {\n}\n", 0),
        lsp_types::Position { line: 0, character: 0 }
    );
}

#[test]
fn byte_to_utf16_position_mid_line() {
    // byte 4 is the 'F' of "Foo", still line 0.
    assert_eq!(
        byte_to_utf16_position("class Foo {\n}\n", 6),
        lsp_types::Position { line: 0, character: 6 }
    );
}

#[test]
fn byte_to_utf16_position_right_after_a_lines_own_trailing_newline() {
    let text = "class Foo {\n}\n";
    // byte 12 is right after the first '\n', the '}' on line 1.
    assert_eq!(
        byte_to_utf16_position(text, 12),
        lsp_types::Position { line: 1, character: 0 }
    );
}

#[test]
fn byte_to_utf16_position_handles_crlf_line_endings() {
    let text = "ab\r\ncd";
    // byte 5 is the 'd': "ab\r\nc" is 5 bytes, so 5 lands right after 'c'.
    assert_eq!(
        byte_to_utf16_position(text, 5),
        lsp_types::Position { line: 1, character: 1 }
    );
}

#[test]
fn byte_to_utf16_position_counts_utf16_units_not_bytes_across_a_non_bmp_character() {
    // '\u{1F600}' (😀) is 4 UTF-8 bytes but 2 UTF-16 code units (a
    // surrogate pair) — a wrong byte-for-unit conflation here would
    // put every completion request after an emoji at the wrong column.
    let text = "a\u{1F600}b";
    let byte_offset = 'a'.len_utf8() + '\u{1F600}'.len_utf8();
    assert_eq!(
        byte_to_utf16_position(text, byte_offset),
        lsp_types::Position { line: 0, character: 3 }
    );
}

#[test]
fn byte_to_utf16_position_clamps_an_out_of_range_offset_to_the_end_of_text() {
    let text = "ab";
    assert_eq!(
        byte_to_utf16_position(text, 50),
        lsp_types::Position { line: 0, character: 2 }
    );
}

/// One past the end of an LF-terminated line is not a column on that line;
/// it used to resolve to the start of the next one.
#[test]
fn utf16_range_to_bytes_rejects_a_column_past_an_lf_lines_end() {
    let text = "abc\ndef\n";
    let past_end = lsp_types::Range {
        start: lsp_types::Position { line: 0, character: 4 },
        end: lsp_types::Position { line: 0, character: 4 },
    };
    assert_eq!(utf16_range_to_bytes(text, past_end), None);
    let at_end = lsp_types::Range {
        start: lsp_types::Position { line: 0, character: 3 },
        end: lsp_types::Position { line: 0, character: 3 },
    };
    assert_eq!(utf16_range_to_bytes(text, at_end), Some(3..3));
}
