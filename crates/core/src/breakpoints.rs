//! A document's breakpoints: which lines have one, what each does when it is
//! reached, and how they follow the text as it is edited.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// What one breakpoint of a file does when its line is reached.
///
/// One thing only, although DAP lets a breakpoint carry a condition, a count
/// and a message at once: java-debug drops the condition of one with a message,
/// and counts hits before it looks at the condition.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Breakpoint {
    /// Pauses.
    #[default]
    Always,
    /// Pauses if this expression, in the debugged language, holds.
    When(String),
    /// Pauses the nth time, counted from 1, and no other.
    OnHit(u32),
    /// Prints this message, with each `{expression}` in it replaced by its
    /// value, and never pauses.
    Log(String),
}

/// The breakpoints of one file by 0-based line.
pub type Breakpoints = BTreeMap<usize, Breakpoint>;

/// Which lines an edit replaced, all 0-based.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditedLines {
    pub start: usize,
    pub old_end: usize,
    pub new_end: usize,
    /// Only whitespace precedes the edit on its first line, so a line break
    /// typed there pushes that line's code down rather than splitting it.
    pub at_line_start: bool,
}

/// Moves `breakpoints` along with the code they are on. One on a line the edit
/// removed goes with it, except on the edit's own first line, which survives.
pub fn move_breakpoints(breakpoints: &mut Breakpoints, edit: EditedLines) {
    if breakpoints.is_empty() || edit.old_end == edit.new_end {
        return;
    }
    let moved = |line: usize| {
        if line > edit.old_end {
            Some(line - edit.old_end + edit.new_end)
        } else if line == edit.old_end && (line > edit.start || edit.at_line_start) {
            // What followed the edit on its last line now follows it here.
            Some(edit.new_end)
        } else if line <= edit.start || line < edit.new_end {
            Some(line)
        } else {
            None
        }
    };
    *breakpoints = std::mem::take(breakpoints)
        .into_iter()
        .filter_map(|(line, breakpoint)| Some((moved(line)?, breakpoint)))
        .collect();
}

#[cfg(test)]
#[path = "breakpoints_test.rs"]
mod breakpoints_test;
