//! The keys every editor has: by word, by page, whole lines, and from tab to
//! tab.

use egui::{Event, Key, Modifiers};
use fg_i18n::t;

use super::common_test::E2e;

const CTRL: Modifiers = Modifiers::COMMAND;
const CTRL_SHIFT: Modifiers = Modifiers { shift: true, ..Modifiers::COMMAND };

/// What goes by word is held with Option on macOS.
const BY_WORD: Modifiers = if cfg!(target_os = "macos") { Modifiers::ALT } else { CTRL };

/// `text` open with the caret at the `|` in it.
fn editing(text: &str) -> E2e {
    let caret = text.chars().position(|c| c == '|').expect("a caret");
    let mut app = E2e::launch(&[("a.txt", &text.replace('|', ""))]);
    app.click_tree("a.txt");
    app.type_into_active_tab(caret, "");
    app
}

/// What is there after `key`, with a `|` typed where it leaves the caret.
fn after(text: &str, held: Modifiers, key: Key) -> String {
    let mut app = editing(text);
    app.press(held, key);
    app.type_text("|");
    app.active_tab_text()
}

#[test]
fn ctrl_moves_and_deletes_by_word() {
    let text = "one two| three";
    assert_eq!(after(text, BY_WORD, Key::ArrowLeft), "one |two three");
    assert_eq!(after(text, BY_WORD, Key::ArrowRight), "one two three|");
    assert_eq!(after(text, BY_WORD | Modifiers::SHIFT, Key::ArrowLeft), "one | three", "typed over the selected word");
    assert_eq!(after(text, BY_WORD, Key::Backspace), "one | three");
    assert_eq!(after(text, BY_WORD, Key::Delete), "one two|");
}

#[test]
fn a_word_is_deleted_at_every_caret() {
    let mut app = editing("t|wo a\ntwo b\n");
    app.press(CTRL, Key::D);
    app.press(CTRL, Key::D);
    app.type_text("x y");
    app.press(BY_WORD, Key::Backspace);
    assert_eq!(app.active_tab_text(), "x  a\nx  b\n");
    app.press(BY_WORD, Key::Delete);
    assert_eq!(app.active_tab_text(), "x \nx \n");
}

#[test]
fn whole_lines_are_deleted_begun_and_indented() {
    let text = "one\n  t|wo\nthree\n";
    assert_eq!(after(text, CTRL_SHIFT, Key::K), "one\nthr|ee\n");
    assert_eq!(after(text, CTRL, Key::Enter), "one\n  two\n  |\nthree\n");
    assert_eq!(after(text, CTRL_SHIFT, Key::Enter), "one\n  |\n  two\nthree\n");
    assert_eq!(after(text, CTRL, Key::L), "one\n|three\n");
    assert_eq!(after("one\nt|wo\n", CTRL, Key::CloseBracket), "one\n    t|wo\n");
    assert_eq!(after("one\n    t|wo\n", CTRL, Key::OpenBracket), "one\nt|wo\n");
}

#[test]
fn a_deleted_line_comes_back_with_one_undo() {
    let mut app = editing("one\nt|wo\nthree\n");
    app.press(CTRL_SHIFT, Key::K);
    app.press(CTRL, Key::Z);
    assert_eq!(app.active_tab_text(), "one\ntwo\nthree\n");
}

#[test]
fn cut_and_paste_without_a_selection_move_the_line() {
    let mut app = editing("one\nt|wo\nthree\n");
    app.send(Event::Cut);
    assert_eq!(app.active_tab_text(), "one\nthree\n");

    app.press(CTRL, Key::Home);
    app.press(Modifiers::NONE, Key::ArrowRight);
    app.send(Event::Paste("two\n".to_string()));
    app.type_text("|");
    assert_eq!(app.active_tab_text(), "two\no|ne\nthree\n");

    app.send(Event::Paste("x\n".to_string()));
    assert_eq!(app.active_tab_text(), "two\no|x\nne\nthree\n", "another text goes in at the caret");
}

#[test]
fn a_read_only_file_is_copied_from_but_not_cut() {
    let mut app = editing("one\nt|wo\n");
    app.menu(t().menu.tools, t().menu.read_only);
    app.type_into_active_tab(5, "");
    for (held, key) in [(CTRL_SHIFT, Key::K), (CTRL, Key::Enter), (CTRL, Key::Backspace), (CTRL, Key::CloseBracket)] {
        app.press(held, key);
    }
    app.send(Event::Cut);
    app.send(Event::Copy);
    assert_eq!(app.active_tab_text(), "one\ntwo\n");
}

#[test]
fn page_down_and_up_move_by_a_screen_and_come_back() {
    let text: String = (0..300).map(|line| format!("line {line}\n")).collect();
    let mut app = editing(&format!("|{text}"));
    let line = |app: &mut E2e| {
        app.type_text("|");
        let text = app.active_tab_text();
        app.press(Modifiers::NONE, Key::Backspace);
        text[..text.find('|').unwrap()].matches('\n').count()
    };
    let top = app.caret_rect().top();
    app.press(Modifiers::NONE, Key::PageDown);
    let page = line(&mut app);
    assert!((5..100).contains(&page), "{page} lines");
    assert!((app.caret_rect().top() - top).abs() < 1.0, "the text moved, not the caret");
    app.press(Modifiers::NONE, Key::PageDown);
    assert_eq!(line(&mut app), 2 * page);
    app.press(Modifiers::NONE, Key::PageUp);
    app.press(Modifiers::NONE, Key::PageUp);
    assert_eq!(line(&mut app), 0);
}

#[test]
fn ctrl_g_goes_to_a_line_and_gives_the_keyboard_back() {
    let mut app = editing("|one\ntwo\nthree\n");
    app.press(CTRL, Key::G);
    app.type_text("3:3");
    app.press(Modifiers::NONE, Key::Enter);
    app.type_text("|");
    assert_eq!(app.active_tab_text(), "one\ntwo\nth|ree\n");

    app.press(CTRL, Key::G);
    app.press(Modifiers::NONE, Key::Escape);
    app.type_text("!");
    assert_eq!(app.active_tab_text(), "one\ntwo\nth|!ree\n");
}

#[test]
fn keys_go_from_tab_to_tab_with_the_keyboard() {
    let files = ["a.txt", "b.txt", "c.txt"];
    let mut app = E2e::launch(&files.map(|name| (name, "text\n")));
    for name in files {
        app.click_tree(name);
        app.type_into_active_tab(0, "");
    }
    let steps = [
        (CTRL, Key::Tab, "a.txt"),
        (CTRL_SHIFT, Key::Tab, "c.txt"),
        (CTRL, Key::PageUp, "b.txt"),
        (CTRL, Key::PageDown, "c.txt"),
        (Modifiers::ALT, Key::Num1, "a.txt"),
        (Modifiers::ALT, Key::Num9, "a.txt"),
    ];
    for (held, key, shown) in steps {
        app.press(held, key);
        assert_eq!(app.active_tab_name().as_deref(), Some(shown), "{key:?}");
        assert_eq!(app.active_tab_text(), "text\n", "{key:?} writes nothing");
    }
    app.type_text("|");
    assert_eq!(app.active_tab_text(), "|text\n", "typing goes on in the tab shown");
}

#[test]
fn ctrl_1_and_2_go_from_pane_to_pane() {
    let mut app = editing("|text\n");
    app.press(CTRL, Key::Num2);
    assert!(!app.app().state.is_split());
    app.press(CTRL, Key::Backslash);
    for (key, pane) in [(Key::Num1, 0), (Key::Num2, 1)] {
        app.press(CTRL, key);
        assert_eq!(app.app().state.focused_pane(), pane);
    }
}

#[test]
fn ctrl_comma_opens_the_settings_menu() {
    let mut app = editing("|text\n");
    app.press(Modifiers::NONE, Key::F11);
    app.press(CTRL, Key::Comma);
    assert!(app.shows(t().menu.keyboard_shortcuts));
}
