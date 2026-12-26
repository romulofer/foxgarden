use fg_core::Language;
use tree_sitter::{InputEdit, Parser, Point, Tree};

use crate::grammars::ts_language;

/// Owns an incremental tree-sitter parse for a single document.
pub struct IncrementalParser {
    parser: Parser,
    language: Language,
    tree: Option<Tree>,
}

impl IncrementalParser {
    /// A parser for `language`, or `None` if this build has no grammar for
    /// it.
    ///
    /// Fallible since `Language` stopped being a closed enum (`PLAN.md`
    /// Track 24 Phase 2): an extension can contribute a language this
    /// build has no grammar for, and that is a normal state rather than an
    /// error. Every caller already had to handle a parser-less document —
    /// `Option<IncrementalParser>` is how the editor has always
    /// represented a file it cannot parse — so `None` here lands on paths
    /// that already exist.
    pub fn new(language: Language) -> Option<Self> {
        let mut parser = Parser::new();
        // `None` rather than a panic on a grammar that refuses to load:
        // since Track 24 Phase 3 the grammar comes from an extension, and
        // an extension's mistake must not be able to take the editor down.
        // `grammars::install` has already ABI-checked whatever is in the
        // store, so this is the residue — a grammar that passed that check
        // and still failed here degrades to an unparsed document.
        parser.set_language(&ts_language(language)?).ok()?;
        Some(Self {
            parser,
            language,
            tree: None,
        })
    }

    pub fn language(&self) -> Language {
        self.language
    }

    pub fn tree(&self) -> Option<&Tree> {
        self.tree.as_ref()
    }

    /// Parses `source` from scratch, discarding any previous tree.
    pub fn parse(&mut self, source: &str) -> &Tree {
        self.tree = self.parser.parse(source, None);
        self.tree.as_ref().expect("parse must succeed")
    }

    /// Applies `edit` to the previous tree, then reparses `source`
    /// incrementally against it (tree-sitter's `edit()` + `parse()` reusing
    /// the old tree).
    pub fn reparse(&mut self, source: &str, edit: InputEdit) -> &Tree {
        if let Some(tree) = self.tree.as_mut() {
            tree.edit(&edit);
        }
        self.tree = self.parser.parse(source, self.tree.as_ref());
        self.tree.as_ref().expect("parse must succeed")
    }

    /// The tree of `source`, a text that differs from the last parsed one by
    /// `edit`, without taking it for the document's: for asking what the file
    /// would hold with something added to it.
    pub fn parse_aside(&mut self, source: &str, edit: InputEdit) -> Tree {
        let mut tree = self.tree.clone();
        if let Some(tree) = tree.as_mut() {
            tree.edit(&edit);
        }
        self.parser.parse(source, tree.as_ref()).expect("parse must succeed")
    }
}

/// Converts a byte offset in `text` into a tree-sitter `Point` (row/column),
/// for building `InputEdit`s from a plain byte-offset edit description.
pub fn byte_to_point(text: &str, byte: usize) -> Point {
    let before = &text.as_bytes()[..byte];
    let line_start = before.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
    Point {
        row: memchr::memchr_iter(b'\n', before).count(),
        column: byte - line_start,
    }
}

/// How many bytes the prefix/suffix scans compare at a time before looking
/// for the exact byte that differs.
const BLOCK: usize = 128;

fn common_prefix_len(a: &str, b: &str) -> usize {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let max = a.len().min(b.len());
    let mut i = 0;
    while i + BLOCK <= max && a[i..i + BLOCK] == b[i..i + BLOCK] {
        i += BLOCK;
    }
    while i < max && a[i] == b[i] {
        i += 1;
    }
    i
}

fn common_suffix_len(a: &str, b: &str, prefix_len: usize) -> usize {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let max = (a.len() - prefix_len).min(b.len() - prefix_len);
    let mut i = 0;
    while i + BLOCK <= max && a[a.len() - i - BLOCK..a.len() - i] == b[b.len() - i - BLOCK..b.len() - i] {
        i += BLOCK;
    }
    while i < max && a[a.len() - 1 - i] == b[b.len() - 1 - i] {
        i += 1;
    }
    i
}

/// Computes the `InputEdit` describing how `old` was changed into `new`, by
/// finding the common prefix/suffix between the two full-text snapshots.
/// Used to feed a plain-`String`-backed text widget's edits into
/// `IncrementalParser::reparse` without the widget needing to track edits
/// itself.
pub fn diff_edit(old: &str, new: &str) -> InputEdit {
    let mut prefix_len = common_prefix_len(old, new);
    // Keep the split on a UTF-8 char boundary in both strings.
    while prefix_len > 0 && (!old.is_char_boundary(prefix_len) || !new.is_char_boundary(prefix_len)) {
        prefix_len -= 1;
    }

    let mut suffix_len = common_suffix_len(old, new, prefix_len);
    while suffix_len > 0
        && (!old.is_char_boundary(old.len() - suffix_len) || !new.is_char_boundary(new.len() - suffix_len))
    {
        suffix_len -= 1;
    }

    let start_byte = prefix_len;
    let old_end_byte = old.len() - suffix_len;
    let new_end_byte = new.len() - suffix_len;
    let start_position = byte_to_point(old, start_byte);
    // The lines before the edit are counted once.
    let end_of = |text: &str, end: usize| {
        let within = byte_to_point(&text[start_byte..], end - start_byte);
        let column = if within.row == 0 { start_position.column + within.column } else { within.column };
        Point { row: start_position.row + within.row, column }
    };

    InputEdit {
        start_byte,
        old_end_byte,
        new_end_byte,
        start_position,
        old_end_position: end_of(old, old_end_byte),
        new_end_position: end_of(new, new_end_byte),
    }
}

#[cfg(test)]
#[path = "document_parser_test.rs"]
mod document_parser_test;
