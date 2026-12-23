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
