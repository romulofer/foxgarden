//! What an adapter's replies are read as.

use std::path::Path;

use super::on_disk;
use crate::debug_state::replies::{parse_call_stack, parse_scopes, parse_stopped_thread_id, parse_variables};

#[test]
fn parse_stopped_thread_id_reads_a_real_stopped_event_body() {
    let body = serde_json::json!({ "reason": "breakpoint", "threadId": 7, "allThreadsStopped": true });
    assert_eq!(parse_stopped_thread_id(&body), Some(7));
}

#[test]
fn parse_stopped_thread_id_is_none_without_one() {
    assert_eq!(
        parse_stopped_thread_id(&serde_json::json!({ "reason": "breakpoint" })),
        None
    );
}

#[test]
fn parse_call_stack_keeps_every_frame_including_ones_without_a_file() {
    let main = test_support::absolute("/projects/demo-app/src/main/java/com/example/Main.java");
    let body = serde_json::json!({
        "stackFrames": [
            { "id": 1, "name": "main", "line": 12, "column": 1, "source": { "name": "Main.java", "path": main } },
            { "id": 2, "name": "decompiled", "line": 3, "column": 1, "source": { "name": "Foo.class", "sourceReference": 42 } },
            { "id": 3, "name": "<module>", "line": 1, "column": 1, "source": { "path": "/projects/app.py", "sourceReference": 0 } },
            { "id": 4, "name": "priceOf", "line": 3, "column": 1, "source": { "name": "/projects/src/price.js", "path": "/projects/src/price.js" } },
        ],
    });
    let stack = parse_call_stack(&body, test_support::languages());
    assert_eq!(stack.len(), 4);
    assert_eq!(stack[2].source_name, "app.py", "as its file is, where the adapter does not say");
    assert_eq!(stack[3].source_name, "price.js", "js-debug says the whole path");
    assert_eq!(stack[0].id, 1);
    assert_eq!(stack[0].name, "main");
    assert_eq!(stack[0].source_name, "Main.java");
    assert_eq!(stack[0].location, Some(on_disk(Path::new(&main), 11)));
    assert_eq!(stack[1].id, 2);
    assert_eq!(stack[1].location, None);
}

#[test]
fn parse_call_stack_is_empty_for_no_frames() {
    assert!(parse_call_stack(&serde_json::json!({ "stackFrames": [] }), test_support::languages()).is_empty());
}

#[test]
fn parse_scopes_drops_empty_scopes_and_expensive_ones_that_are_nowhere_in_the_source() {
    let body = serde_json::json!({
        "scopes": [
            { "name": "Locals", "variablesReference": 100, "expensive": false },
            { "name": "Arguments", "variablesReference": 101, "expensive": false },
            { "name": "Static", "variablesReference": 102, "expensive": true },
            { "name": "Empty", "variablesReference": 0, "expensive": false },
            { "name": "Module", "variablesReference": 103, "expensive": true, "line": 1, "endLine": 9 },
        ],
    });
    assert_eq!(
        parse_scopes(&body),
        vec![("Locals".to_string(), 100), ("Arguments".to_string(), 101), ("Module".to_string(), 103)]
    );
}

#[test]
fn parse_variables_reads_name_value_and_type() {
    let body = serde_json::json!({
        "variables": [
            { "name": "count", "value": "3", "type": "int", "variablesReference": 0 },
            { "name": "self", "value": "Foo@1 (id=2)", "type": "Foo", "variablesReference": 5 },
        ],
    });
    let variables = parse_variables(&body);
    assert_eq!(variables.len(), 2);
    assert_eq!(variables[0].name, "count");
    assert_eq!(variables[0].value, "3");
    assert_eq!(variables[0].kind, "int");
    assert_eq!(variables[1].name, "self");
    assert_eq!(variables[1].value, "Foo@1 (id=2)");
    assert_eq!((variables[0].reference, variables[1].reference), (0, 5));
}

#[test]
fn a_library_frame_is_where_its_fetched_source_is_saved_and_a_native_one_nowhere() {
    let uri = "jdt://contents/java.base/java.util/ArrayList.class?=x";
    let body = serde_json::json!({
        "stackFrames": [
            { "id": 1, "name": "ArrayList.add(E)", "line": 10, "source": { "name": "ArrayList.java", "path": uri } },
            { "id": 2, "name": "Object.wait0(long)", "line": -1, "presentationHint": "subtle" },
            { "id": 3, "name": "Other.f()", "line": 2, "source": { "name": "Other", "path": "unknown://contents/Other" } },
        ],
    });
    let stack = parse_call_stack(&body, test_support::languages());
    let library = stack[0].location.as_ref().unwrap();
    assert_eq!((library.virtual_uri.as_deref(), library.line), (Some(uri), 9));
    assert_eq!(library.path, crate::goto_definition::virtual_cache_path(uri, "java").unwrap());
    assert!(stack[1..].iter().all(|frame| frame.location.is_none()));
    assert_eq!(stack.len(), 3);
}
