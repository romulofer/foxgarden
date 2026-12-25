//! Format Selection: a formatter lays out a whole file, and of that only what
//! became of the selected lines is taken. Any formatter and any language server
//! will do this way, also those that format nothing less than a file, and the
//! lines keep the place in it that a formatter shown only them would not know.

use std::ops::{Range, RangeInclusive};

use fg_core::Language;
use syntax::{IncrementalParser, Tree};

/// Lines of the text as it was, and the lines of the formatted one they became.
/// One of the two may be empty.
type Unit = (Range<usize>, Range<usize>);

/// `asked` with its 0-based `lines` laid out as they are in `formatted`, what
/// the whole of it becomes. Lines that cannot be told apart from their
/// neighbors bring those along: a call that now fits on one line, or, where the
/// result would not hold together, the code around them. `None` where that is
/// the whole file.
pub(super) fn format_lines(asked: &str, formatted: &str, lines: RangeInclusive<usize>, language: Option<Language>) -> Option<String> {
    let rewrite = Rewrite::new(asked, formatted, language);
    let tree = language.and_then(|language| parse(language, asked));
    let errors = [asked, formatted].map(|text| rewrite.errors_in(text)).into_iter().max().unwrap_or_default();
    let last_line = rewrite.old.len().saturating_sub(1);
    let mut lines = *lines.start().min(&last_line)..=*lines.end().min(&last_line);
    let mut around = rewrite.bytes_of(&lines);
    loop {
        let merged = rewrite.merged(&lines);
        if merged == asked || merged == formatted {
            return Some(merged);
        }
        if rewrite.keeps_blocks(&lines, tree.as_ref()) && rewrite.keeps_text(&merged) && rewrite.errors_in(&merged) <= errors {
            return Some(merged);
        }
        let before = lines.clone();
        while lines == before {
            around = syntax::expand_selection(tree.as_ref()?, around.start, around.end)?;
            lines = rewrite.lines_of(&around);
        }
        if lines == (0..=last_line) {
            return None;
        }
    }
}

struct Rewrite<'a> {
    asked: &'a str,
    formatted: &'a str,
    language: Option<Language>,
    /// The lines of either text, with their line breaks.
    old: Vec<&'a str>,
    new: Vec<&'a str>,
    units: Vec<Unit>,
}

impl<'a> Rewrite<'a> {
    fn new(asked: &'a str, formatted: &'a str, language: Option<Language>) -> Self {
        let old: Vec<&str> = asked.split_inclusive('\n').collect();
        let new: Vec<&str> = formatted.split_inclusive('\n').collect();
        let units = units(&old, &new);
        Self { asked, formatted, language, old, new, units }
    }

    /// Whether `unit` is formatted when `lines` are. Lines that are new belong
    /// to those on both sides of them.
    fn is_taken((from, _): &Unit, lines: &RangeInclusive<usize>, line_count: usize) -> bool {
        if from.is_empty() {
            let has_line_above = from.start == 0 || lines.contains(&(from.start - 1));
            return has_line_above && (from.start == line_count || lines.contains(&from.start));
        }
        from.start <= *lines.end() && *lines.start() < from.end
    }

    fn merged(&self, lines: &RangeInclusive<usize>) -> String {
        let mut merged = String::with_capacity(self.asked.len().max(self.formatted.len()));
        for unit in &self.units {
            let (from, to) = unit.clone();
            let kept = if Self::is_taken(unit, lines, self.old.len()) { &self.new[to] } else { &self.old[from] };
            merged.extend(kept.iter().copied());
        }
        merged
    }

    /// Whether what is left as it was still is outside of the block the
    /// formatted lines are in, where a block is what is indented alike: Python's.
    fn keeps_blocks(&self, lines: &RangeInclusive<usize>, tree: Option<&Tree>) -> bool {
        if !self.language.is_some_and(syntax::blocks_are_indented) {
            return true;
        }
        let is_changed = |unit: &&Unit| Self::is_taken(unit, lines, self.old.len()) && self.old[unit.0.clone()] != self.new[unit.1.clone()];
        let changed: Vec<&Unit> = self.units.iter().filter(is_changed).collect();
        let (Some((first, _)), Some((last, _))) = (changed.first(), changed.last()) else { return true };
        let (start, end) = (first.start, last.end);
        if tree.is_some_and(|tree| self.is_inside_a_token(tree, start) || self.is_inside_a_token(tree, end)) {
            return false;
        }
        let least = |lines: &[&str]| lines.iter().filter_map(|line| indentation(line)).min();
        let moved = changed.iter().filter_map(|(from, to)| {
            let (old, new) = (least(&self.old[from.clone()])?, least(&self.new[to.clone()])?);
            (old != new).then_some((from, (old, new)))
        });
        let moved: Vec<(&Range<usize>, (usize, usize))> = moved.collect();
        let Some((old, new)) = moved.iter().map(|(_, indentations)| *indentations).min() else { return true };
        let above = self.old[..moved[0].0.start].iter().rev().find_map(|line| indentation(line));
        let below = self.old[moved[moved.len() - 1].0.end..].iter().find_map(|line| indentation(line));
        [above, below].into_iter().flatten().all(|around| around < old && around < new)
    }

    /// Whether 0-based `line` goes on with something that began above it and has
    /// no parts: a text of several lines.
    fn is_inside_a_token(&self, tree: &Tree, line: usize) -> bool {
        let Some(text) = self.old.get(line) else { return false };
        let start: usize = self.old[..line].iter().map(|line| line.len()).sum();
        let byte = start + text.len() - text.trim_start().len();
        tree.root_node().descendant_for_byte_range(byte, byte + 1).is_some_and(|node| node.start_position().row < line && node.parent().is_some())
    }

    /// Whether `merged` has all the text there was, and none of it twice: a
    /// formatter that sorts the imports takes one line from here to there. What
    /// the whole file loses or gains is the formatter's doing.
    fn keeps_text(&self, merged: &str) -> bool {
        let (asked, formatted, merged) = (letters(self.asked), letters(self.formatted), letters(merged));
        let count = |of: &std::collections::HashMap<char, isize>, letter: &char| of.get(letter).copied().unwrap_or_default();
        asked.keys().chain(merged.keys()).all(|letter| {
            let there_was = count(&asked, letter);
            let difference = count(&formatted, letter) - there_was;
            (difference.min(0)..=difference.max(0)).contains(&(count(&merged, letter) - there_was))
        })
    }

    fn errors_in(&self, text: &str) -> usize {
        self.language.and_then(|language| parse(language, text)).map_or(0, |tree| syntax::syntax_errors(&tree).len())
    }

    /// The bytes of `lines` without the whitespace around them.
    fn bytes_of(&self, lines: &RangeInclusive<usize>) -> Range<usize> {
        let start: usize = self.old[..*lines.start()].iter().map(|line| line.len()).sum();
        let end = start + self.old.iter().take(lines.end() + 1).skip(*lines.start()).map(|line| line.len()).sum::<usize>();
        let text = &self.asked[start..end];
        let end = start + text.trim_end().len();
        (start + text.len() - text.trim_start().len()).min(end)..end
    }

    fn lines_of(&self, bytes: &Range<usize>) -> RangeInclusive<usize> {
        let line_of = |byte: usize| self.asked[..byte].matches('\n').count();
        // A node may end behind its line's break.
        let end = bytes.start + self.asked[bytes.clone()].trim_end().len();
        line_of(bytes.start)..=line_of(end)
    }
}

/// What became of which lines of `old`, in as small units as can be told, in
/// their order. Lines are the same ones where only their whitespace changed.
fn units(old: &[&str], new: &[&str]) -> Vec<Unit> {
    let keys = |lines: &[&str]| -> Vec<String> { lines.iter().map(|line| line.split_whitespace().collect()).collect() };
    let (old, new) = (keys(old), keys(new));
    let mut units = Vec::new();
    for op in similar::capture_diff_slices(similar::Algorithm::Patience, &old, &new) {
        let (from, to) = (op.old_range(), op.new_range());
        if op.tag() == similar::DiffTag::Equal {
            units.extend(from.zip(to).map(|(from, to)| (from..from + 1, to..to + 1)));
        } else if from.len() == to.len() && from.clone().zip(to.clone()).all(|(from, to)| is_respelled(&old[from], &new[to])) {
            units.extend(from.zip(to).map(|(from, to)| (from..from + 1, to..to + 1)));
        } else {
            split_by_text(&old, &new, (from, to), &mut units);
        }
    }
    units
}

/// Whether a line of `new` is `old` with other quotes, a `;` at its end and the
/// like. Where they begin otherwise, something may have come from the line
/// above: `;[1].map(f)` gives its `;` to that one.
fn is_respelled(old: &str, new: &str) -> bool {
    let begins = |line: &str| line.chars().next().map(|c| if c == '\'' { '"' } else { c });
    let text = |line: &str| -> String { line.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect() };
    begins(old) == begins(new) && text(old) == text(new)
}

/// Splits a rewritten `unit` after each line that ends with the same text in
/// `old` and `new`, for as long as only the line breaks differ.
fn split_by_text(old: &[String], new: &[String], unit: Unit, units: &mut Vec<Unit>) {
    let (mut from, mut to) = unit;
    while !from.is_empty() && !to.is_empty() {
        let (mut old_end, mut new_end) = (from.start + 1, to.start + 1);
        let (mut old_text, mut new_text) = (old[from.start].clone(), new[to.start].clone());
        while old_text != new_text {
            if new_text.starts_with(&old_text) && old_end < from.end {
                old_text.push_str(&old[old_end]);
                old_end += 1;
            } else if old_text.starts_with(&new_text) && new_end < to.end {
                new_text.push_str(&new[new_end]);
                new_end += 1;
            } else {
                units.push((from, to));
                return;
            }
        }
        units.push((from.start..old_end, to.start..new_end));
        (from.start, to.start) = (old_end, new_end);
    }
    if !from.is_empty() || !to.is_empty() {
        units.push((from, to));
    }
}

/// How many characters of whitespace `line` begins with. `None` for a blank one.
fn indentation(line: &str) -> Option<usize> {
    line.chars().position(|c| !c.is_whitespace())
}

/// How often `text` has each letter and digit.
fn letters(text: &str) -> std::collections::HashMap<char, isize> {
    let mut letters = std::collections::HashMap::new();
    for letter in text.chars().filter(|c| c.is_alphanumeric()) {
        *letters.entry(letter).or_default() += 1;
    }
    letters
}

fn parse(language: Language, text: &str) -> Option<Tree> {
    let mut parser = IncrementalParser::new(language)?;
    Some(parser.parse(text).clone())
}

#[cfg(test)]
#[path = "selected_lines_test.rs"]
mod selected_lines_test;
