use std::path::Path;
use std::sync::mpsc::{Sender, channel};

use serde_json::{Value, json};

use super::*;

const SOURCE: &str = "const a = 1;\n\ngetTasks";
const WORD: usize = 14;

type Reply = Sender<Result<Value, ResponseError>>;

fn pending() -> (Reply, PendingResolves) {
    let mut pending = PendingResolves::default();
    (accept(&mut pending, &SOURCE[..WORD]), pending)
}

/// Accepts another item, in place of the word after `before_word`.
fn accept(pending: &mut PendingResolves, before_word: &str) -> Reply {
    let (tx, rx) = channel();
    pending.push(PendingResolve::new(Path::new("/p/main.ts"), before_word, rx));
    tx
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
    assert_eq!(pending.take_resolved(Path::new("/p/main.ts"), &text), None);
    assert!(!pending.0.is_empty(), "still waiting for the reply");

    tx.send(Ok(import_at(0))).unwrap();
    let resolved = pending.take_resolved(Path::new("/p/main.ts"), &text).expect("the reply landed");
    assert_eq!(resolved.new_text, format!("import {{ getTasks }} from './api';\n{text}"));
    assert_eq!(resolved.map_offset(WORD), WORD + 34);
    assert!(pending.0.is_empty());
}

#[test]
fn a_caret_above_the_import_stays() {
    let (tx, mut pending) = pending();
    tx.send(Ok(import_at(1))).unwrap();
    let resolved = pending.take_resolved(Path::new("/p/main.ts"), SOURCE).unwrap();
    assert_eq!(resolved.map_offset(3), 3);
    assert_eq!(resolved.map_offset(WORD), WORD + 34);
}

#[test]
fn another_file_leaves_the_reply_waiting() {
    let (tx, mut pending) = pending();
    tx.send(Ok(import_at(0))).unwrap();
    assert_eq!(pending.take_resolved(Path::new("/p/other.ts"), SOURCE), None);
    assert!(pending.take_resolved(Path::new("/p/main.ts"), SOURCE).is_some());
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
        assert_eq!(pending.take_resolved(Path::new("/p/main.ts"), text), None);
        assert!(pending.0.is_empty());
    }
}

#[test]
fn a_server_that_went_away_is_not_waited_for() {
    let (tx, mut pending) = pending();
    drop(tx);
    assert_eq!(pending.take_resolved(Path::new("/p/main.ts"), SOURCE), None);
    assert!(pending.0.is_empty());
}

fn insertion(line: u32, character: u32, text: &str) -> Value {
    let at = json!({ "line": line, "character": character });
    json!({ "label": "x", "additionalTextEdits": [{ "range": { "start": at, "end": at }, "newText": text }] })
}

/// `SOURCE` with a second item accepted in the first one's arguments, and the
/// two replies applied in the order `first_lands_first` says.
fn two_accepted(replies: [Value; 2], first_lands_first: bool) -> String {
    let (first, mut pending) = pending();
    let second = accept(&mut pending, &format!("{SOURCE}("));
    let mut order = [(first, &replies[0]), (second, &replies[1])];
    if !first_lands_first {
        order.reverse();
    }
    let mut text = format!("{SOURCE}(toDate())");
    for (tx, reply) in order {
        tx.send(Ok(reply.clone())).unwrap();
        while let Some(resolved) = pending.take_resolved(Path::new("/p/main.ts"), &text) {
            text = resolved.new_text;
        }
    }
    assert!(pending.0.is_empty());
    text
}

#[test]
fn an_item_accepted_before_the_last_ones_reply_keeps_both_imports() {
    let imports = [insertion(0, 0, "import a;\n"), insertion(0, 0, "import b;\n")];
    assert_eq!(two_accepted(imports.clone(), true), format!("import a;\nimport b;\n{SOURCE}(toDate())"));
    assert_eq!(two_accepted(imports, false), format!("import b;\nimport a;\n{SOURCE}(toDate())"));
    // The second one's place is past the first one's, on a line that moved.
    let apart = [insertion(0, 0, "import a;\n"), insertion(1, 0, "import b;\n")];
    for first_lands_first in [true, false] {
        assert_eq!(
            two_accepted(apart.clone(), first_lands_first),
            "import a;\nconst a = 1;\nimport b;\n\ngetTasks(toDate())"
        );
    }
}

#[test]
fn both_replies_landed_at_once_are_both_applied() {
    let (first, mut pending) = pending();
    let second = accept(&mut pending, &format!("{SOURCE}("));
    first.send(Ok(insertion(0, 0, "import a;\n"))).unwrap();
    second.send(Ok(insertion(0, 0, "import b;\n"))).unwrap();
    let path = Path::new("/p/main.ts");
    let once = pending.take_resolved(path, &format!("{SOURCE}(b")).unwrap();
    let twice = pending.take_resolved(path, &once.new_text).unwrap();
    assert_eq!(twice.new_text, format!("import a;\nimport b;\n{SOURCE}(b"));
}

#[test]
fn the_same_import_from_two_items_goes_in_once() {
    assert_eq!(two_accepted([import_at(0), import_at(0)], true), format!("import {{ getTasks }} from './api';\n{SOURCE}(toDate())"));
}

#[test]
fn an_edit_of_what_another_import_replaced_is_dropped() {
    let replacing = |text: &str| {
        json!({ "label": "x", "additionalTextEdits": [{
            "range": { "start": { "line": 0, "character": 6 }, "end": { "line": 0, "character": 7 } }, "newText": text
        }] })
    };
    assert_eq!(two_accepted([replacing("{ a, b }"), replacing("{ a, c }")], true), "const { a, b } = 1;\n\ngetTasks(toDate())");
}

#[test]
fn replies_nobody_asks_for_do_not_pile_up() {
    let mut pending = PendingResolves::default();
    let replies: Vec<Reply> = (0..MOST_PENDING + 5).map(|_| accept(&mut pending, "")).collect();
    assert_eq!(pending.0.len(), MOST_PENDING);
    assert!(replies[4].send(Ok(Value::Null)).is_err() && replies[5].send(Ok(Value::Null)).is_ok(), "the oldest go");
}
