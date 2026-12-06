//! Guessing a file's indentation from its own text, so a 2-space YAML file
//! or a tab-indented Makefile is edited the way it is written rather than
//! with the one global setting (Settings > Indentation).
//!
//! Done once when a file is opened or reloaded, never per keystroke: the
//! scan is bounded by `MAX_LINES`, and the answer is kept on the
//! `Document`.

/// How a file's lines are indented: with tabs, or with `width` spaces per
/// level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DetectedIndent {
    pub use_tabs: bool,
    /// Spaces per level; meaningless when `use_tabs` is true.
    pub width: usize,
}

/// Lines looked at. Enough for any file to have shown its style many times
/// over, and keeps opening a huge generated file from paying for a full
/// scan.
const MAX_LINES: usize = 10_000;

/// The narrowest and widest space step counted as one indent level. A step
/// of one space is left out on purpose: that is a Javadoc ` * ` line under
/// its `/**`, or alignment, almost never a level.
const STEPS: std::ops::RangeInclusive<usize> = 2..=8;

/// The indentation `text` uses, or `None` when it shows none (an empty or
/// entirely flat file), which leaves the global setting in charge.
///
/// Tabs win when more lines start with a tab than with a space. Otherwise
/// the width is the step seen most often between one line and the next
/// (blank lines skipped), in or out, ties going to the narrower step.
/// Counting steps rather than absolute indents is what keeps a 4-space file
/// with a few deeply nested lines from reading as 8, or a 2-space file whose
/// lines happen to sit at 4 from reading as 4.
///
/// Steps out count as well as steps in: each closing `}` steps back one
/// level, while a continuation (`new Task(` and its arguments 8 deeper)
/// steps in two at once and often back out in one go elsewhere. And a
/// narrower step that divides the winner wins when seen at least half as
/// often: a 4-space Java file with a few continuations read as 8, so Enter
/// after `{` indented 4 spaces too far.
pub fn detect_indent(text: &str) -> Option<DetectedIndent> {
    let mut tab_lines = 0usize;
    let mut space_lines = 0usize;
    let mut steps = [0usize; 9];
    let mut previous_spaces = 0usize;

    for line in text.lines().take(MAX_LINES) {
        let content = line.trim_start_matches([' ', '\t']);
        if content.is_empty() {
            continue;
        }
        let lead = &line[..line.len() - content.len()];
        if lead.starts_with('\t') {
            tab_lines += 1;
            continue;
        }
        let spaces = lead.len() - lead.trim_start_matches(' ').len();
        if spaces != lead.len() {
            // Spaces then a tab: no consistent style to learn from.
            continue;
        }
        if spaces > 0 {
            space_lines += 1;
        }
        let step = spaces.abs_diff(previous_spaces);
        if STEPS.contains(&step) {
            steps[step] += 1;
        }
        previous_spaces = spaces;
    }

    if tab_lines > space_lines {
        return Some(DetectedIndent {
            use_tabs: true,
            width: 0,
        });
    }
    // `max_by_key` keeps the last of equal maxima, so walking from the
    // widest step down leaves the narrowest one.
    let (widest, &count) = steps
        .iter()
        .enumerate()
        .filter(|(step, _)| STEPS.contains(step))
        .rev()
        .max_by_key(|(_, count)| **count)?;
    if count == 0 {
        return None;
    }
    let width = STEPS
        .take_while(|&step| step < widest)
        .find(|&step| widest % step == 0 && steps[step] * 2 >= count)
        .unwrap_or(widest);
    Some(DetectedIndent { use_tabs: false, width })
}

#[cfg(test)]
#[path = "indent_test.rs"]
mod indent_test;
