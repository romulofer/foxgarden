use fg_core::{Breakpoint, Breakpoints};

use super::*;

const JAVA: &str = "class A {\n    void f() {\n        one();\n        two();\n    }\n}\n";

/// The code under the breakpoint that was on `two();`, once `JAVA` became
/// `new`; `None` when the breakpoint is gone.
fn follows_to(new: &str) -> Option<String> {
    let (_dir, mut doc) = test_support::temp_document("A.java", JAVA);
    doc.breakpoints = Breakpoints::from([(3, Breakpoint::When("ok".to_string()))]);
    move_breakpoints(&mut doc, JAVA, &syntax::diff_edit(JAVA, new));
    let (line, breakpoint) = doc.breakpoints.first_key_value()?;
    assert_eq!(*breakpoint, Breakpoint::When("ok".to_string()));
    Some(new.lines().nth(*line).unwrap().trim().to_string())
}

#[test]
fn a_breakpoint_stays_on_its_code_as_lines_come_and_go_around_it() {
    let two = Some("two();".to_string());
    for (from, to) in [
        // Enter at the end of the line above, and before the line's own code.
        ("one();\n", "one();\n        \n"),
        ("one();\n        two();", "one();\n        \n        two();"),
        ("class A", "import x;\n\nclass A"),
        ("        one();\n", ""),
        ("two();\n", "two();\n        three();\n"),
        ("two();\n", "two();\n        two();\n"),
    ] {
        assert_eq!(follows_to(&JAVA.replacen(from, to, 1)), two, "{from:?} to {to:?}");
    }
}

#[test]
fn a_breakpoint_goes_with_the_block_it_was_in() {
    assert_eq!(follows_to("class A {\n}\n"), None);
}
