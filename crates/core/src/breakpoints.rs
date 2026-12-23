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

/// The breakpoints of a file no tab has open. The file may change on disk
/// meanwhile, even with FoxGarden closed, so they are kept with the lines they
/// were set on and found again in whatever the file says now. Those lines stay
/// as they were until the file is opened again: a branch switched away from
/// and back to gives back every breakpoint.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClosedBreakpoints {
    breakpoints: Breakpoints,
    /// The text they belong to, by `line_marks`. Empty when it is not known.
    lines: Vec<u32>,
    /// Where they are in the file as last read from disk (`follow`).
    #[serde(skip)]
    current: Breakpoints,
}

impl ClosedBreakpoints {
    /// Those a file had when its text was `text`.
    pub fn new(breakpoints: Breakpoints, text: &str) -> Self {
        Self { current: breakpoints.clone(), breakpoints, lines: line_marks(text) }
    }

    /// Those of a file whose text at the time was not kept: they stay on their
    /// line numbers.
    pub fn without_text(breakpoints: Breakpoints) -> Self {
        Self { current: breakpoints.clone(), breakpoints, lines: Vec::new() }
    }

    /// Where they are when the file's text is `text`.
    pub fn within(&self, text: &str) -> Breakpoints {
        let now = line_marks(text);
        if self.lines.is_empty() {
            let kept = self.breakpoints.iter().filter(|(line, _)| **line < now.len());
            return kept.map(|(line, breakpoint)| (*line, breakpoint.clone())).collect();
        }
        follow_marks(&self.breakpoints, &self.lines, &now)
    }

    /// The file on disk now says `text`.
    pub fn follow(&mut self, text: &str) {
        self.current = self.within(text);
    }

    /// Where they are in the file as it was last read.
    pub fn current(&self) -> &Breakpoints {
        &self.current
    }
}

/// Where `breakpoints` of a file saying `old` are once it says `new`, whatever
/// changed in between and in however many places. One on a line that is gone
/// goes with it; one on a line that was rewritten or moved stays with it.
pub fn follow_breakpoints(breakpoints: &Breakpoints, old: &str, new: &str) -> Breakpoints {
    follow_marks(breakpoints, &line_marks(old), &line_marks(new))
}

/// A number for each line of `text`, the same for lines that differ only in
/// their indentation. FNV-1a rather than the standard library's hasher: the
/// numbers are stored between sessions, and that one may change with Rust.
fn line_marks(text: &str) -> Vec<u32> {
    let mark = |line: &str| line.trim().bytes().fold(BLANK_LINE, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193));
    text.split('\n').map(mark).collect()
}

/// `line_marks`' number for a line with nothing on it.
const BLANK_LINE: u32 = 0x811c_9dc5;

fn follow_marks(breakpoints: &Breakpoints, old: &[u32], new: &[u32]) -> Breakpoints {
    if breakpoints.is_empty() || old == new {
        return breakpoints.clone();
    }
    let ops = similar::capture_diff_slices(similar::Algorithm::Patience, old, new);
    // The only new line saying what `line` said: that line was moved.
    let moved = |line: usize| {
        let added = ops.iter().filter(|op| op.tag() != similar::DiffTag::Equal).flat_map(|op| op.new_range());
        let mut same = added.filter(|at| old[line] != BLANK_LINE && new[*at] == old[line]);
        same.next().filter(|_| same.next().is_none())
    };
    let place = |line: usize| {
        let op = ops.iter().find(|op| op.old_range().contains(&line))?;
        let (from, to) = (op.old_range(), op.new_range());
        if op.tag() == similar::DiffTag::Equal {
            return Some(to.start + line - from.start);
        }
        moved(line).or_else(|| {
            // Rewritten: line for line, and when fewer are left the last one
            // is what remains of the last one. Nothing remains of one now blank.
            let at = if from.len() > to.len() && line + 1 == from.end {
                to.last()
            } else {
                Some(to.start + line - from.start).filter(|at| to.contains(at))
            };
            at.filter(|at| new[*at] != BLANK_LINE)
        })
    };
    breakpoints.iter().filter_map(|(line, breakpoint)| Some((place(*line)?, breakpoint.clone()))).collect()
}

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
