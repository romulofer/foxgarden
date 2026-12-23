use super::*;

/// The lines breakpoints on `lines` end up on after an edit.
fn after(lines: &[usize], start: usize, old_end: usize, new_end: usize, at_line_start: bool) -> Vec<usize> {
    let mut breakpoints = lines.iter().map(|line| (*line, Breakpoint::default())).collect();
    move_breakpoints(&mut breakpoints, EditedLines { start, old_end, new_end, at_line_start });
    breakpoints.into_keys().collect()
}

#[test]
fn lines_added_above_push_a_breakpoint_down_with_its_condition() {
    let conditional = Breakpoint::When("i == 3".to_string());
    let mut breakpoints = Breakpoints::from([(5, conditional.clone())]);
    move_breakpoints(&mut breakpoints, EditedLines { start: 1, old_end: 1, new_end: 3, at_line_start: false });
    assert_eq!(breakpoints, Breakpoints::from([(7, conditional)]));
}

#[test]
fn an_edit_below_or_within_a_line_moves_nothing() {
    assert_eq!(after(&[2, 5], 6, 6, 9, false), [2, 5]);
    assert_eq!(after(&[2, 5], 5, 5, 5, false), [2, 5]);
}

#[test]
fn a_line_break_before_a_lines_code_takes_its_breakpoint_along_and_one_inside_it_does_not() {
    assert_eq!(after(&[4], 4, 4, 5, true), [5]);
    assert_eq!(after(&[4], 4, 4, 5, false), [4]);
}

#[test]
fn deleted_lines_take_their_breakpoints_and_pull_up_the_ones_below() {
    assert_eq!(after(&[1, 3, 4, 6, 9], 2, 6, 2, true), [1, 2, 5]);
}

/// The lines, by their text, that breakpoints on `on` end up on once `old`
/// says `new`. Lines are separated by spaces here.
fn found<'a>(on: &[&str], old: &str, new: &'a str) -> Vec<&'a str> {
    let line = |wanted: &&str| old.split(' ').position(|line| line == *wanted).unwrap();
    let breakpoints = on.iter().map(|wanted| (line(wanted), Breakpoint::default())).collect();
    let after = follow_breakpoints(&breakpoints, &old.replace(' ', "\n"), &new.replace(' ', "\n"));
    after.into_keys().map(|line| new.split(' ').nth(line).unwrap()).collect()
}

#[test]
fn breakpoints_between_two_changes_stay_on_their_code() {
    assert_eq!(found(&["b", "d", "f"], "a b c d e f", "x y a b d z e f"), ["b", "d", "f"]);
    assert_eq!(found(&["c"], "a b c d e", "a c d new e"), ["c"], "as many lines, but not where they were");
}

#[test]
fn a_rewritten_line_keeps_its_breakpoint_and_a_removed_one_loses_it() {
    assert_eq!(found(&["b", "c"], "a b c d", "a B C d"), ["B", "C"]);
    assert_eq!(found(&["b", "d"], "a b c d", "a c d"), ["d"]);
    assert_eq!(found(&["d"], "a b c d", "a B D"), ["D"]);
}

#[test]
fn a_moved_line_takes_its_breakpoint_along_unless_there_are_two_like_it() {
    assert_eq!(found(&["b"], "a b c d", "a c d b"), ["b"]);
    assert_eq!(found(&["c"], "a b c d", "a c b d"), ["c"]);
    assert_eq!(found(&["b"], "a b c d", "b1 a c b d b"), ["b"; 0]);
}

#[test]
fn only_indentation_changing_moves_nothing() {
    let breakpoints = Breakpoints::from([(1, Breakpoint::default())]);
    assert_eq!(follow_breakpoints(&breakpoints, "a\n  b\nb", "a\r\n\tb\r\nb"), breakpoints);
}

#[test]
fn a_closed_files_breakpoints_come_back_with_its_text() {
    let breakpoints = Breakpoints::from([(1, Breakpoint::OnHit(3)), (2, Breakpoint::default())]);
    let mut closed = ClosedBreakpoints::new(breakpoints.clone(), "a\nb\nc");
    // As a file is for a moment while another program writes it.
    closed.follow("");
    assert!(closed.current().is_empty());
    closed.follow("new\na\nc");
    assert_eq!(*closed.current(), Breakpoints::from([(2, Breakpoint::default())]));
    closed.follow("new\na\nb\nc");
    assert_eq!(*closed.current(), Breakpoints::from([(2, Breakpoint::OnHit(3)), (3, Breakpoint::default())]));
    closed.follow("a\nb\nc");
    assert_eq!(*closed.current(), breakpoints);
}
