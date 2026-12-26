//! The parses of embedded text, remembered: a caret move or a scroll parses
//! nothing, and an edit in a long script parses only what it changed.

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, OnceLock};

use fg_core::Language;
use tree_sitter::{InputEdit, Parser, Point, Range, Tree};

use crate::document_parser::diff_edit;
use crate::grammars::ts_language;

/// From how many bytes on a range is parsed from the tree it had before an edit.
/// A shorter one is parsed whole in less time than an old text is looked for.
const LONG_TEXT: usize = 2 * 1024;

/// How many parses of short ranges are kept. Most files embed a handful, but each
/// paragraph of a Markdown one is a range: the cache has to hold those of a few
/// screens, and is cleared when full.
const SHORT_LIMIT: usize = 512;

/// How many parses of long ranges are kept, the ones used last. They hold their
/// text, and there is one for each letter typed.
const LONG_LIMIT: usize = 32;

/// What makes two parses of a short range the same tree: the language, where the
/// range sits (bytes and rows, since a fold reads the row) and its text.
type ShortKey = (Language, Range, String);

/// The parse of a long range, with the text it was made from.
struct LongParse {
    language: Language,
    range: Range,
    text: String,
    tree: Tree,
}

#[derive(Default)]
struct Parses {
    short: HashMap<ShortKey, Tree>,
    /// The one used last comes first.
    long: VecDeque<LongParse>,
}

fn parses() -> std::sync::MutexGuard<'static, Parses> {
    static PARSES: OnceLock<Mutex<Parses>> = OnceLock::new();
    PARSES.get_or_init(Default::default).lock().expect("embedded parse cache lock")
}

/// `source` parsed as `language`, looking at nothing but `range`. Bracket matching
/// and sticky scroll ask on every frame, so an unchanged range is only looked up.
pub(super) fn parse(source: &str, range: Range, language: Language) -> Option<Tree> {
    let text = source.get(range.start_byte..range.end_byte)?;
    if text.len() < LONG_TEXT {
        let key = (language, range, text.to_owned());
        if let Some(tree) = parses().short.get(&key) {
            return Some(tree.clone());
        }
        let tree = parse_from(source, key.1, language, None)?;
        let mut parses = parses();
        if parses.short.len() >= SHORT_LIMIT {
            parses.short.clear();
        }
        parses.short.insert(key, tree.clone());
        return Some(tree);
    }

    let before = {
        let long = &mut parses().long;
        if let Some(at) = long.iter().position(|parse| parse.language == language && parse.range == range && parse.text == text) {
            let parse = long.remove(at)?;
            let tree = parse.tree.clone();
            long.push_front(parse);
            return Some(tree);
        }
        long.iter().filter(|parse| parse.language == language).find_map(|parse| edited_tree(parse, text, &range))
    };
    let tree = parse_from(source, range, language, before.as_ref())?;
    let long = &mut parses().long;
    long.truncate(LONG_LIMIT - 1);
    long.push_front(LongParse { language, range, text: text.to_owned(), tree: tree.clone() });
    Some(tree)
}

fn parse_from(source: &str, range: Range, language: Language, before: Option<&Tree>) -> Option<Tree> {
    let mut parser = Parser::new();
    parser.set_language(&ts_language(language)?).ok()?;
    parser.set_included_ranges(&[range]).ok()?;
    parser.parse(source, before)
}

/// The tree of `before`, told what became of its text: `text`, now at `range`.
/// `None` if the two have less than half of it in common, being two texts then
/// rather than one that was edited.
fn edited_tree(before: &LongParse, text: &str, range: &Range) -> Option<Tree> {
    let edit = diff_edit(&before.text, text);
    let shared = text.len() - (edit.new_end_byte - edit.start_byte);
    if shared * 2 < text.len().max(before.text.len()) {
        return None;
    }
    let mut tree = before.tree.clone();
    // What comes before the range may have been edited too: it moved then.
    if before.range.start_byte != range.start_byte || before.range.start_point != range.start_point {
        tree.edit(&InputEdit {
            start_byte: 0,
            old_end_byte: before.range.start_byte,
            new_end_byte: range.start_byte,
            start_position: Point::new(0, 0),
            old_end_position: before.range.start_point,
            new_end_position: range.start_point,
        });
    }
    let start = range.start_point;
    let in_file = |point: Point| {
        let column = if point.row == 0 { start.column + point.column } else { point.column };
        Point::new(start.row + point.row, column)
    };
    tree.edit(&InputEdit {
        start_byte: range.start_byte + edit.start_byte,
        old_end_byte: range.start_byte + edit.old_end_byte,
        new_end_byte: range.start_byte + edit.new_end_byte,
        start_position: in_file(edit.start_position),
        old_end_position: in_file(edit.old_end_position),
        new_end_position: in_file(edit.new_end_position),
    });
    Some(tree)
}

#[cfg(test)]
#[path = "embedded_parse_test.rs"]
mod embedded_parse_test;
