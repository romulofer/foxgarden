//! Find in files (Ctrl+Shift+F): every match of a query in the project's
//! files, searched on a background thread so the window never waits on the
//! disk. `panels::search_panel` draws the query and the results.
//!
//! The files are the project tree's (so `SKIPPED_DIR_NAMES` already left out
//! `.git`, `target`, `node_modules`, ...). An open tab is searched in its
//! buffer rather than on disk, so unsaved edits are found where they are.
//! Binary files (a NUL in the first 8 KB, as `Document::open` sniffs), files
//! that are not UTF-8 and files over `MAX_FILE_BYTES` are skipped, and the
//! search stops after `MAX_MATCHES`. The include and exclude fields
//! (`Scope`) narrow the files on the search's thread.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use regex::{Regex, RegexBuilder};

use crate::glob::PathFilter;
use crate::lsp_client::Waker;

/// Past this many matches the search stops and says so: a query such as
/// `e` in a large project would otherwise fill memory with rows nobody reads.
pub const MAX_MATCHES: usize = 5_000;

/// Files larger than this are skipped (generated bundles, logs, dumps).
const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;

/// How much of a long line a result row keeps around its match.
const CONTEXT_BEFORE: usize = 60;
const SHOWN_LINE_BYTES: usize = 300;

/// What to look for, with the find bar's three toggles.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchQuery {
    pub text: String,
    pub case_sensitive: bool,
    pub whole_word: bool,
    /// `regex` crate syntax; `^`/`$` match at every line.
    pub regex: bool,
}

/// A query compiled once for the whole search.
#[derive(Clone, Debug)]
pub struct Matcher {
    regex: Regex,
    whole_word: bool,
    /// A regex query: a replacement may use its groups (`$1`, `${name}`).
    expand: bool,
}

impl Matcher {
    /// `None` for an empty query or a regex that does not compile.
    pub fn new(query: &SearchQuery) -> Option<Self> {
        if query.text.is_empty() {
            return None;
        }
        let pattern = if query.regex {
            query.text.clone()
        } else {
            regex::escape(&query.text)
        };
        let regex = RegexBuilder::new(&pattern)
            .case_insensitive(!query.case_sensitive)
            .multi_line(true)
            .build()
            .ok()?;
        Some(Self {
            regex,
            whole_word: query.whole_word,
            expand: query.regex,
        })
    }

    /// Whether `m`, a match of the regex in `text`, counts: an empty match
    /// (`^`, `a*`) points at nothing, and whole word wants no word character
    /// on either side.
    fn accepts(&self, text: &str, m: &regex::Match) -> bool {
        !m.is_empty()
            && !(self.whole_word
                && (text[..m.start()].chars().next_back().is_some_and(is_word)
                    || text[m.end()..].chars().next().is_some_and(is_word)))
    }

    /// `text` with every match `matches_in` finds replaced (with no
    /// `MAX_MATCHES` cap), and how many were. With a regex query
    /// `replacement` may use its groups; otherwise it is taken as typed.
    pub fn replace_in(&self, text: &str, replacement: &str) -> (String, usize) {
        self.replace_where(text, replacement, |_| true)
    }

    /// `text` with only the match listed at `line` and `column` (0-based, a
    /// character column, as `LineMatch` gives them) replaced, and 1; or the
    /// text as it was and 0 when no match starts there any more (the file
    /// changed since the search listed it).
    pub fn replace_one_in(&self, text: &str, replacement: &str, line: usize, column: usize) -> (String, usize) {
        match byte_offset(text, line, column) {
            Some(at) => self.replace_where(text, replacement, |start| start == at),
            None => (text.to_string(), 0),
        }
    }

    /// `replace_in` for the matches whose start byte `keep` accepts.
    fn replace_where(&self, text: &str, replacement: &str, keep: impl Fn(usize) -> bool) -> (String, usize) {
        let mut out = String::with_capacity(text.len());
        let mut last = 0;
        let mut count = 0;
        for captures in self.regex.captures_iter(text) {
            let m = captures.get_match();
            if !keep(m.start()) || !self.accepts(text, &m) {
                continue;
            }
            out.push_str(&text[last..m.start()]);
            if self.expand {
                captures.expand(replacement, &mut out);
            } else {
                out.push_str(replacement);
            }
            last = m.end();
            count += 1;
        }
        out.push_str(&text[last..]);
        (out, count)
    }

    /// Every match in `text`, one per row, in order.
    pub fn matches_in(&self, text: &str) -> Vec<LineMatch> {
        let mut found = Vec::new();
        // Lines are counted once, from one match to the next.
        let mut line = 0;
        let mut line_start = 0;
        let mut counted_to = 0;
        for m in self.regex.find_iter(text) {
            if !self.accepts(text, &m) {
                continue;
            }
            let between = &text[counted_to..m.start()];
            line += between.bytes().filter(|&b| b == b'\n').count();
            if let Some(at) = between.rfind('\n') {
                line_start = counted_to + at + 1;
            }
            counted_to = m.start();
            let line_end = text[m.start()..].find('\n').map_or(text.len(), |at| m.start() + at);
            let line_text = text[line_start..line_end].trim_end_matches('\r');
            let start_in_line = (m.start() - line_start).min(line_text.len());
            // A match running past its line is shown up to the line's end.
            let end_in_line = (m.end() - line_start).min(line_text.len());
            let mut found_match = LineMatch::new(
                line,
                text[line_start..m.start()].chars().count(),
                line_text,
                start_in_line..end_in_line,
            );
            found_match.length = m.as_str().chars().count();
            found.push(found_match);
            if found.len() >= MAX_MATCHES {
                break;
            }
        }
        found
    }
}

/// The byte where 0-based `line`'s character `column` is, if the line is
/// that long.
fn byte_offset(text: &str, line: usize, column: usize) -> Option<usize> {
    let line_start = match line {
        0 => 0,
        _ => text.match_indices('\n').nth(line - 1)?.0 + 1,
    };
    let (at, _) = text[line_start..].char_indices().nth(column)?;
    (!text[line_start..line_start + at].contains('\n')).then_some(line_start + at)
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// One match, as a result row shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineMatch {
    /// 0-based line of the match's start.
    pub line: usize,
    /// 0-based character column of the match's start.
    pub column: usize,
    /// The line, or the part of a long one around the match, without its
    /// leading indentation.
    pub text: String,
    /// The match's bytes within `text`.
    pub highlight: Range<usize>,
    /// The whole match's length in characters (it may run past its line),
    /// selected when its row is clicked.
    pub length: usize,
}

impl LineMatch {
    fn new(line: usize, column: usize, line_text: &str, matched: Range<usize>) -> Self {
        // The indentation is left out, unless the match is in it.
        let indent = line_text.len() - line_text.trim_start().len();
        let mut start = if indent <= matched.start { indent } else { 0 };
        let mut prefix = "";
        if matched.start - start > CONTEXT_BEFORE && line_text.len() - start > SHOWN_LINE_BYTES {
            start = floor_char_boundary(line_text, matched.start - CONTEXT_BEFORE);
            prefix = "\u{2026}";
        }
        // `matched.end` is a char boundary, so this never cuts the match.
        let end = floor_char_boundary(line_text, (start + SHOWN_LINE_BYTES).max(matched.end));
        let shift = prefix.len();
        Self {
            line,
            column,
            text: format!("{prefix}{}", &line_text[start..end]),
            highlight: matched.start - start + shift..matched.end - start + shift,
            length: 0,
        }
    }
}

fn floor_char_boundary(text: &str, mut index: usize) -> usize {
    index = index.min(text.len());
    while !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

/// The matches found in one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileMatches {
    pub path: PathBuf,
    pub matches: Vec<LineMatch>,
}

/// What a running search sends back.
#[derive(Debug)]
pub enum SearchEvent {
    File(FileMatches),
    /// The search is over; `capped` when it stopped at `MAX_MATCHES`.
    Done { capped: bool },
}

/// A search in progress. Dropping it stops the search after the file it is
/// reading.
pub struct SearchHandle {
    rx: Receiver<SearchEvent>,
    cancel: Arc<AtomicBool>,
}

impl SearchHandle {
    /// Whatever arrived since the last call, without waiting.
    pub fn poll(&self) -> Vec<SearchEvent> {
        let mut events = Vec::new();
        loop {
            match self.rx.try_recv() {
                Ok(event) => events.push(event),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => break,
            }
        }
        events
    }
}

impl Drop for SearchHandle {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// Which of the project's files a search reads: the include field's (all
/// when empty) less the exclude field's, by their path under `root`.
#[derive(Clone, Debug, Default)]
pub struct Scope {
    pub root: PathBuf,
    pub include: Option<PathFilter>,
    pub exclude: Option<PathFilter>,
}

impl Scope {
    pub fn contains(&self, path: &Path) -> bool {
        if self.include.is_none() && self.exclude.is_none() {
            return true;
        }
        let relative = path.strip_prefix(&self.root).unwrap_or(path);
        let relative = relative
            .components()
            .map(|part| part.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        self.include.as_ref().is_none_or(|include| include.matches(&relative))
            && !self.exclude.as_ref().is_some_and(|exclude| exclude.matches(&relative))
    }
}

/// Searches `files` in `scope` for `matcher` on a new thread. `open_buffers` holds the
/// text of open tabs, searched instead of their file on disk. `wake` is
/// called whenever something was sent, so the panel repaints.
pub fn start(
    files: Vec<PathBuf>,
    scope: Scope,
    open_buffers: HashMap<PathBuf, String>,
    matcher: Matcher,
    wake: Waker,
) -> SearchHandle {
    let (tx, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let stop = cancel.clone();
    std::thread::Builder::new()
        .name("project-search".to_string())
        .spawn(move || {
            let mut total = 0;
            let mut capped = false;
            for path in files {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                if !scope.contains(&path) {
                    continue;
                }
                let text = match open_buffers.get(&path) {
                    Some(text) => text.clone(),
                    None => match read_text(&path) {
                        Some(text) => text,
                        None => continue,
                    },
                };
                let mut matches = matcher.matches_in(&text);
                if matches.is_empty() {
                    continue;
                }
                if total + matches.len() >= MAX_MATCHES {
                    matches.truncate(MAX_MATCHES - total);
                    capped = true;
                }
                total += matches.len();
                if tx.send(SearchEvent::File(FileMatches { path, matches })).is_err() {
                    return;
                }
                wake();
                if capped {
                    break;
                }
            }
            let _ = tx.send(SearchEvent::Done { capped });
            wake();
        })
        .expect("spawning the search thread");
    SearchHandle { rx, cancel }
}

/// The file's text, or `None` for one too large, binary or not UTF-8.
fn read_text(path: &std::path::Path) -> Option<String> {
    let metadata = std::fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_FILE_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes[..bytes.len().min(8 * 1024)].contains(&0) {
        return None;
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
#[path = "project_search_test.rs"]
mod project_search_test;
