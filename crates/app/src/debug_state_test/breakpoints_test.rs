//! Breakpoints an adapter is sent, and when.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use fg_core::{Breakpoint, Breakpoints};

use super::plain;
use crate::debug_state::attaching::set_breakpoints_args;
use crate::debug_state::*;

fn conditional(line: usize, condition: &str) -> Breakpoints {
    Breakpoints::from([(line, Breakpoint::When(condition.to_string()))])
}

#[test]
fn each_kind_of_breakpoint_is_told_to_the_adapter_and_changing_one_sends_the_file_again() {
    let mut breakpoints = conditional(4, "i == 3");
    breakpoints.extend(plain([2]));
    breakpoints.insert(5, Breakpoint::OnHit(3));
    breakpoints.insert(6, Breakpoint::Log("i is {i}".to_string()));
    assert_eq!(
        set_breakpoints_args(Path::new("/a/Main.java"), &breakpoints, &|message| format!("<{message}>")),
        json!({ "source": { "path": "/a/Main.java" }, "breakpoints": [
            { "line": 3 },
            { "line": 5, "condition": "i == 3" },
            { "line": 6, "hitCondition": "3" },
            { "line": 7, "logMessage": "<i is {i}>" },
        ] })
    );

    let last_sent = HashMap::from([(PathBuf::from("/a/Main.java"), conditional(4, "i == 3"))]);
    let resent = |now: Breakpoints| breakpoints_to_resend(&last_sent, [(Path::new("/a/Main.java"), &now)].into_iter()).len();
    assert_eq!(resent(conditional(4, "i == 3")), 0);
    assert_eq!(resent(conditional(4, "i == 4")), 1);
    assert_eq!(resent(plain([4])), 1);
}

#[test]
fn a_breakpoint_with_another_hit_count_is_taken_away_before_it_is_sent_again() {
    let counted = |line, count| Breakpoints::from([(line, Breakpoint::OnHit(count))]);
    let with_plain = |mut breakpoints: Breakpoints| {
        breakpoints.extend(plain([9]));
        breakpoints
    };
    let sent = with_plain(counted(4, 2));
    assert_eq!(without_recounted(&sent, &with_plain(counted(4, 3))), Some(plain([9])));
    assert_eq!(without_recounted(&sent, &plain([4, 9])), Some(plain([9])));
    assert_eq!(without_recounted(&plain([4]), &counted(4, 3)), Some(plain([])));
    // Another line, or a change of anything else, needs nothing of the sort.
    assert_eq!(without_recounted(&sent, &with_plain(counted(5, 2))), None);
    assert_eq!(without_recounted(&plain([4]), &conditional(4, "true")), None);
}

#[test]
fn breakpoints_to_resend_includes_a_file_with_a_new_or_changed_set() {
    let mut last_sent = HashMap::new();
    last_sent.insert(PathBuf::from("/a/Main.java"), plain([3]));
    let unchanged = plain([3]);
    let changed = plain([5, 6]);
    let brand_new = plain([1]);
    let current = vec![
        (Path::new("/a/Main.java"), &unchanged),
        (Path::new("/a/Other.java"), &changed),
        (Path::new("/a/New.java"), &brand_new),
    ];
    let mut to_send = breakpoints_to_resend(&last_sent, current.into_iter());
    to_send.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        to_send,
        vec![
            (PathBuf::from("/a/New.java"), plain([1])),
            (PathBuf::from("/a/Other.java"), plain([5, 6])),
        ]
    );
}

#[test]
fn breakpoints_to_resend_excludes_a_file_that_never_had_breakpoints_and_still_doesnt() {
    let last_sent = HashMap::new();
    let empty = Breakpoints::new();
    let current = vec![(Path::new("/a/Untouched.java"), &empty)];
    assert!(breakpoints_to_resend(&last_sent, current.into_iter()).is_empty());
}

#[test]
fn breakpoints_to_resend_includes_a_file_whose_breakpoints_were_all_cleared() {
    let mut last_sent = HashMap::new();
    last_sent.insert(PathBuf::from("/a/Main.java"), plain([3]));
    let empty = Breakpoints::new();
    let current = vec![(Path::new("/a/Main.java"), &empty)];
    assert_eq!(
        breakpoints_to_resend(&last_sent, current.into_iter()),
        vec![(PathBuf::from("/a/Main.java"), Breakpoints::new())]
    );
}
