use lsp_types::FileChangeType;
use serde_json::json;

use test_support::absolute;

use super::*;

fn registration(id: &str, watchers: serde_json::Value) -> serde_json::Value {
    json!({ "registrations": [{
        "id": id,
        "method": "workspace/didChangeWatchedFiles",
        "registerOptions": { "watchers": watchers },
    }] })
}

#[test]
fn registered_watchers_say_which_changes_are_wanted_until_unregistered() {
    let mut watchers = FileWatchers::default();
    let source = Path::new("/work/src/A.java");
    assert!(!watchers.wants(source, FileChangeType::CHANGED), "nothing registered, nothing wanted");

    watchers.register(&registration(
        "java",
        json!([{ "globPattern": "**/*.java" }, { "globPattern": "**/pom.xml", "kind": 2 }]),
    ));
    watchers.register(&json!({ "registrations": [{ "id": "other", "method": "workspace/didChangeConfiguration" }] }));
    assert!(watchers.wants(source, FileChangeType::CREATED));
    assert!(watchers.wants(source, FileChangeType::DELETED));
    assert!(watchers.wants(Path::new("/work/pom.xml"), FileChangeType::CHANGED));
    assert!(!watchers.wants(Path::new("/work/pom.xml"), FileChangeType::DELETED), "kind 2 is changes only");
    assert!(!watchers.wants(Path::new("/work/README.md"), FileChangeType::CHANGED));

    watchers.unregister(&json!({ "unregisterations": [{ "id": "java", "method": "workspace/didChangeWatchedFiles" }] }));
    assert!(!watchers.wants(source, FileChangeType::CHANGED));
}

#[test]
fn a_relative_pattern_matches_below_its_base() {
    let folder = |path: &str| test_support::address(Path::new(&absolute(path)));
    let is_wanted = |watchers: &FileWatchers, path: &str| watchers.wants(Path::new(&absolute(path)), FileChangeType::CHANGED);
    let mut watchers = FileWatchers::default();
    watchers.register(&registration(
        "rel",
        json!([
            { "globPattern": { "baseUri": folder("/work/web"), "pattern": "*.ts" } },
            { "globPattern": { "baseUri": { "uri": folder("/work/api"), "name": "api" }, "pattern": "**/*.py" } },
        ]),
    ));
    assert!(is_wanted(&watchers, "/work/web/main.ts"));
    assert!(!is_wanted(&watchers, "/work/web/deep/main.ts"));
    assert!(!is_wanted(&watchers, "/work/other/main.ts"));
    assert!(is_wanted(&watchers, "/work/api/pkg/app.py"));
}
