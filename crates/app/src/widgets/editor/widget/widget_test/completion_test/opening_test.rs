//! What typed characters open the popup.

use fg_core::Language;

use super::{type_in_foo_java, visible_labels};
use crate::widgets::editor::code_action::CodeActionGutter;
use crate::widgets::editor::completion::CompletionState;
use crate::widgets::editor::references::FindReferencesState;
use crate::widgets::editor::rename::RenameBox;
use crate::widgets::editor::widget::widget_test::common_test::*;

#[test]
fn java_typing_super_dot_one_character_at_a_time_opens_dot_completion_immediately() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("Base.java"),
        "public class Base {\n    public void run() {\n    }\n}\n",
    )
    .unwrap();
    let before = "public class Foo extends Base {\n    void go() {\n        ";
    let after = "\n    }\n}\n";
    let source = format!("{before}{after}");
    let (_dir2, mut doc) = open_fixture(&source, "Foo.java");
    let mut parser = parsed(Language::Java, &source);
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let mut completion = None;

    let initial_caret = before.len();
    let frames: Vec<Vec<egui::Event>> = "super."
        .chars()
        .map(|c| vec![egui::Event::Text(c.to_string())])
        .collect();

    typing_session(
        &mut doc,
        &mut parser,
        Some(&project),
        &mut completion,
        &mut crate::panels::config_properties::ConfigPropertiesState::default(),
        &mut crate::lsp_state::LspState::default(),
        &mut FindReferencesState::default(),
        &mut RenameBox::default(),
        &mut CodeActionGutter::default(),
        initial_caret,
        frames,
    );

    let state = completion.expect(
        "typing \"super.\" one character at a time, with nothing else in between, should leave dot-completion open",
    );
    let text = doc.buffer.to_string();
    let cursor_byte = initial_caret + "super.".len();
    assert_eq!(visible_labels(&state, &text, cursor_byte), vec!["run"]);
}

#[test]
fn kotlin_typing_super_dot_one_character_at_a_time_opens_dot_completion_immediately() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("Base.kt"),
        "open class Base {\n    fun run() {\n    }\n}\n",
    )
    .unwrap();
    let before = "class Foo : Base() {\n    fun go() {\n        ";
    let after = "\n    }\n}\n";
    let source = format!("{before}{after}");
    let (_dir2, mut doc) = open_fixture(&source, "Foo.kt");
    let mut parser = parsed(Language::Kotlin, &source);
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let mut completion = None;

    let initial_caret = before.len();
    let frames: Vec<Vec<egui::Event>> = "super."
        .chars()
        .map(|c| vec![egui::Event::Text(c.to_string())])
        .collect();

    typing_session(
        &mut doc,
        &mut parser,
        Some(&project),
        &mut completion,
        &mut crate::panels::config_properties::ConfigPropertiesState::default(),
        &mut crate::lsp_state::LspState::default(),
        &mut FindReferencesState::default(),
        &mut RenameBox::default(),
        &mut CodeActionGutter::default(),
        initial_caret,
        frames,
    );

    let state = completion.expect(
        "typing \"super.\" one character at a time, with nothing else in between, should leave dot-completion open",
    );
    let text = doc.buffer.to_string();
    let cursor_byte = initial_caret + "super.".len();
    assert_eq!(visible_labels(&state, &text, cursor_byte), vec!["run"]);
}

#[test]
fn kotlin_typing_a_single_char_receiver_then_dot_opens_dot_completion() {
    // `b` is one character, so word-completion's own 2+-char trigger
    // never opens while typing it — isolates whether a bare `b.` needs
    // the same fix as `super.` above, or fails for an unrelated reason.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("Bar.kt"), "class Bar {\n    fun baz() {\n    }\n}\n").unwrap();
    let before = "class Foo {\n    fun go() {\n        val b: Bar = Bar()\n        b";
    let after = "\n    }\n}\n";
    let source = format!("{before}{after}");
    let (_dir2, mut doc) = open_fixture(&source, "Foo.kt");
    let mut parser = parsed(Language::Kotlin, &source);
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let mut completion = None;

    let initial_caret = before.len();
    let frames = vec![vec![egui::Event::Text(".".to_string())]];

    typing_session(
        &mut doc,
        &mut parser,
        Some(&project),
        &mut completion,
        &mut crate::panels::config_properties::ConfigPropertiesState::default(),
        &mut crate::lsp_state::LspState::default(),
        &mut FindReferencesState::default(),
        &mut RenameBox::default(),
        &mut CodeActionGutter::default(),
        initial_caret,
        frames,
    );

    let state = completion.expect("typing \".\" right after an already-present \"b\" should open dot-completion");
    let text = doc.buffer.to_string();
    let cursor_byte = initial_caret + 1;
    assert_eq!(visible_labels(&state, &text, cursor_byte), vec!["baz"]);
}

#[test]
fn java_typing_a_single_char_receiver_then_dot_opens_dot_completion() {
    // Java counterpart of the Kotlin test above.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("Bar.java"),
        "public class Bar {\n    public void baz() {\n    }\n}\n",
    )
    .unwrap();
    let before = "class Foo {\n    void go() {\n        Bar b = new Bar();\n        b";
    let after = "\n    }\n}\n";
    let source = format!("{before}{after}");
    let (_dir2, mut doc) = open_fixture(&source, "Foo.java");
    let mut parser = parsed(Language::Java, &source);
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let mut completion = None;

    let initial_caret = before.len();
    let frames = vec![vec![egui::Event::Text(".".to_string())]];

    typing_session(
        &mut doc,
        &mut parser,
        Some(&project),
        &mut completion,
        &mut crate::panels::config_properties::ConfigPropertiesState::default(),
        &mut crate::lsp_state::LspState::default(),
        &mut FindReferencesState::default(),
        &mut RenameBox::default(),
        &mut CodeActionGutter::default(),
        initial_caret,
        frames,
    );

    let state = completion.expect("typing \".\" right after an already-present \"b\" should open dot-completion");
    let text = doc.buffer.to_string();
    let cursor_byte = initial_caret + 1;
    assert_eq!(visible_labels(&state, &text, cursor_byte), vec!["baz"]);
}

fn spring_prop(name: &str) -> fg_core::ConfigProperty {
    fg_core::ConfigProperty {
        name: name.to_string(),
        type_name: None,
        description: None,
        default_value: None,
    }
}

#[test]
fn typing_a_partial_key_in_application_properties_opens_config_completion() {
    let (_dir, mut doc) = open_fixture("", "application.properties");
    let mut parser = parsed(Language::Properties, "");
    let mut completion = None;
    let mut config_properties = crate::panels::config_properties::ConfigPropertiesState::with_properties(vec![
        spring_prop("server.port"),
        spring_prop("server.address"),
        spring_prop("spring.application.name"),
    ]);

    let initial_caret = 0;
    let frames: Vec<Vec<egui::Event>> = "server.po"
        .chars()
        .map(|c| vec![egui::Event::Text(c.to_string())])
        .collect();

    typing_session(
        &mut doc,
        &mut parser,
        None,
        &mut completion,
        &mut config_properties,
        &mut crate::lsp_state::LspState::default(),
        &mut FindReferencesState::default(),
        &mut RenameBox::default(),
        &mut CodeActionGutter::default(),
        initial_caret,
        frames,
    );

    let state =
        completion.expect("typing a partial dotted key in a .properties file should open Config completion");
    let text = doc.buffer.to_string();
    let cursor_byte = "server.po".len();
    assert_eq!(
        visible_labels(&state, &text, cursor_byte),
        vec!["server.port"],
        "filtered against the whole typed line, offering the full dotted name"
    );
}

#[test]
fn typing_past_the_equals_sign_in_application_properties_does_not_open_completion() {
    let (_dir, mut doc) = open_fixture("server.port=", "application.properties");
    let mut parser = parsed(Language::Properties, "server.port=");
    let mut completion = None;
    let mut config_properties =
        crate::panels::config_properties::ConfigPropertiesState::with_properties(vec![spring_prop("server.port")]);

    let initial_caret = "server.port=".len();
    let frames = vec![
        vec![egui::Event::Text("8".to_string())],
        vec![egui::Event::Text("0".to_string())],
    ];

    typing_session(
        &mut doc,
        &mut parser,
        None,
        &mut completion,
        &mut config_properties,
        &mut crate::lsp_state::LspState::default(),
        &mut FindReferencesState::default(),
        &mut RenameBox::default(),
        &mut CodeActionGutter::default(),
        initial_caret,
        frames,
    );

    assert!(
        completion.is_none(),
        "typing a value after '=' must not open key completion"
    );
}

#[test]
fn typing_a_nested_key_in_a_yaml_file_offers_the_next_segment_under_its_ancestor() {
    let before = "server:\n  ";
    let (_dir, mut doc) = open_fixture(before, "application.yml");
    let mut parser = parsed(Language::Yaml, before);
    let mut completion = None;
    let mut config_properties = crate::panels::config_properties::ConfigPropertiesState::with_properties(vec![
        spring_prop("server.port"),
        spring_prop("server.servlet.jsp.class-name"),
        spring_prop("spring.application.name"),
    ]);

    let initial_caret = before.len();
    let frames: Vec<Vec<egui::Event>> = "po".chars().map(|c| vec![egui::Event::Text(c.to_string())]).collect();

    typing_session(
        &mut doc,
        &mut parser,
        None,
        &mut completion,
        &mut config_properties,
        &mut crate::lsp_state::LspState::default(),
        &mut FindReferencesState::default(),
        &mut RenameBox::default(),
        &mut CodeActionGutter::default(),
        initial_caret,
        frames,
    );

    let state = completion.expect("typing a partial key nested under server: in a .yml file should open completion");
    let text = doc.buffer.to_string();
    let cursor_byte = before.len() + "po".len();
    assert_eq!(
        visible_labels(&state, &text, cursor_byte),
        vec!["port"],
        "only the next segment under the reconstructed server. ancestor, not the full dotted name"
    );
}

/// The popup of a word already finished, still waiting for the server, used
/// to keep the `@` one from opening until the reply landed.
#[test]
fn an_at_sign_opens_its_popup_over_one_still_waiting_for_the_server() {
    let source = "package a;\n\nclass Foo {\n    int abc;|\n}\n";
    let mut waiting = CompletionState::open(source.find("abc").unwrap(), Vec::new());
    let (_tx, rx) = std::sync::mpsc::channel();
    waiting.set_pending_lsp(rx, source.find(';').unwrap());

    let (text, completion) = type_in_foo_java(source, " @RequestMapp", &[], Some(waiting));

    let state = completion.expect("the annotation popup is open");
    let caret = text.find("@RequestMapp").unwrap() + "@RequestMapp".len();
    assert_eq!(visible_labels(&state, &text, caret), ["RequestMapping"]);
}

/// The same for a `.` typed right after a word, before the reply its own
/// popup asked for.
#[test]
fn a_dot_opens_its_popup_over_one_still_waiting_for_the_server() {
    let source = "class Foo {\n    int count;\n    void a() {\n        this|;\n    }\n}\n";
    let caret = source.find('|').unwrap();
    let mut waiting = CompletionState::open(caret - "this".len(), Vec::new());
    let (_tx, rx) = std::sync::mpsc::channel();
    waiting.set_pending_lsp(rx, caret);

    let (text, completion) = type_in_foo_java(source, ".", &[], Some(waiting));

    let state = completion.expect("the member popup is open");
    assert!(visible_labels(&state, &text, caret + 1).iter().any(|label| label == "count"));
}

/// Opening the popup gathers all there is, so it is not done again for each
/// letter of a word that already had nothing to offer.
#[test]
fn a_word_nothing_starts_like_opens_no_popup_until_another_is_typed() {
    let source = "class Foo {\n    int name;\n    // counter\n    void go() {\n        |\n    }\n}\n";
    assert!(type_in_foo_java(source, "zqxnam", &[], None).1.is_none());

    // The same place, another word.
    let caret = source.find('|').unwrap();
    let text = source.replace('|', "");
    let (_dir, mut doc) = open_fixture(&text, "Foo.java");
    let mut parser = parsed(Language::Java, &text);
    let mut completion = None;
    let mut frames = typed_frames("zqxn");
    frames.extend((0..4).map(|_| vec![key_event(egui::Key::Backspace)]));
    frames.extend(typed_frames("nam"));
    typing_session(
        &mut doc,
        &mut parser,
        None,
        &mut completion,
        &mut crate::panels::config_properties::ConfigPropertiesState::default(),
        &mut crate::lsp_state::LspState::default(),
        &mut FindReferencesState::default(),
        &mut RenameBox::default(),
        &mut CodeActionGutter::default(),
        caret,
        frames,
    );
    let text = doc.buffer.to_string();
    assert_eq!(visible_labels(&completion.expect("`name` starts like it"), &text, caret + 3), ["name"]);

    // Members that do not fit say nothing of the words of the file.
    let (text, completion) = type_in_foo_java(source, "this.coun", &[], None);
    let labels = visible_labels(&completion.expect("`counter` is in the file"), &text, caret + "this.coun".len());
    assert!(labels.iter().any(|label| label == "counter"), "{labels:?}");
}
