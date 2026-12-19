use std::path::Path;
use std::sync::mpsc::{Sender, channel};

use serde_json::{Value, json};

use super::*;

const SOURCE: &str = "const a = 1;\n\ngetTasks";
const WORD: usize = 14;

fn pending() -> (Sender<Result<Value, ResponseError>>, Option<PendingResolve>) {
    let (tx, rx) = channel();
    (tx, Some(PendingResolve::new(Path::new("/p/main.ts"), &SOURCE[..WORD], rx)))
}

fn import_at(line: u32) -> Value {
    let at = json!({ "line": line, "character": 0 });
    json!({
        "label": "getTasks",
        "additionalTextEdits": [{ "range": { "start": at, "end": at }, "newText": "import { getTasks } from './api';\n" }]
    })
}

#[test]
fn the_import_goes_in_above_what_was_typed_meanwhile() {
    let (tx, mut pending) = pending();
    let text = format!("{SOURCE}(10)");
    assert_eq!(take_resolved(&mut pending, Path::new("/p/main.ts"), &text), None);
    assert!(pending.is_some(), "still waiting for the reply");

    tx.send(Ok(import_at(0))).unwrap();
    let resolved = take_resolved(&mut pending, Path::new("/p/main.ts"), &text).expect("the reply landed");
    assert_eq!(resolved.new_text, format!("import {{ getTasks }} from './api';\n{text}"));
    assert_eq!(resolved.map_offset(WORD), WORD + 34);
    assert!(pending.is_none());
}

#[test]
fn a_caret_above_the_import_stays() {
    let (tx, mut pending) = pending();
    tx.send(Ok(import_at(1))).unwrap();
    let resolved = take_resolved(&mut pending, Path::new("/p/main.ts"), SOURCE).unwrap();
    assert_eq!(resolved.map_offset(3), 3);
    assert_eq!(resolved.map_offset(WORD), WORD + 34);
}

#[test]
fn another_file_leaves_the_reply_waiting() {
    let (tx, mut pending) = pending();
    tx.send(Ok(import_at(0))).unwrap();
    assert_eq!(take_resolved(&mut pending, Path::new("/p/other.ts"), SOURCE), None);
    assert!(take_resolved(&mut pending, Path::new("/p/main.ts"), SOURCE).is_some());
}

#[test]
fn a_reply_that_no_longer_fits_is_dropped() {
    for (reply, text) in [
        // Text before the word changed since.
        (import_at(0), "const b = 1;\n\ngetTasks"),
        // An edit past the accepted word.
        (json!({ "label": "x", "additionalTextEdits": [{ "range": { "start": { "line": 2, "character": 2 }, "end": { "line": 2, "character": 3 } }, "newText": "y" }] }), SOURCE),
        // Nothing to apply.
        (json!({ "label": "getTasks" }), SOURCE),
    ] {
        let (tx, mut pending) = pending();
        tx.send(Ok(reply)).unwrap();
        assert_eq!(take_resolved(&mut pending, Path::new("/p/main.ts"), text), None);
        assert!(pending.is_none());
    }
}

#[test]
fn a_server_that_went_away_is_not_waited_for() {
    let (tx, mut pending) = pending();
    drop(tx);
    assert_eq!(take_resolved(&mut pending, Path::new("/p/main.ts"), SOURCE), None);
    assert!(pending.is_none());
}
