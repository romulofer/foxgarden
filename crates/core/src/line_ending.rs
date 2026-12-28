//! The line breaks of a file. The editor's text has `\n` alone, whatever the
//! file has: a caret could otherwise stand between a `\r` and its `\n`, and an
//! edit there would tear the two apart. A save writes them back.

use std::borrow::Cow;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineEnding {
    #[default]
    Lf,
    CrLf,
}

impl LineEnding {
    /// What most lines of `text` end with.
    pub fn of(text: &str) -> Self {
        let (crlf, all) = count(text);
        if crlf * 2 > all { Self::CrLf } else { Self::Lf }
    }

    /// The same, only where every line ends alike.
    pub fn of_all(text: &str) -> Option<Self> {
        let (crlf, all) = count(text);
        (crlf == 0 || crlf == all).then(|| Self::of(text))
    }

    /// `text`, which has `\n` alone, as the file is to have it.
    pub fn written(self, text: &str) -> Cow<'_, str> {
        match self {
            Self::Lf => Cow::Borrowed(text),
            Self::CrLf => Cow::Owned(text.replace('\n', "\r\n")),
        }
    }
}

/// How many lines end with `\r\n`, and how many end at all.
fn count(text: &str) -> (usize, usize) {
    let bytes = text.as_bytes();
    let ends = bytes.iter().enumerate().filter(|(_, byte)| **byte == b'\n').map(|(at, _)| at);
    ends.fold((0, 0), |(crlf, all), at| (crlf + usize::from(at > 0 && bytes[at - 1] == b'\r'), all + 1))
}

/// `text` with `\n` for every `\r\n`.
pub fn with_lf(text: String) -> String {
    if text.contains("\r\n") { text.replace("\r\n", "\n") } else { text }
}

/// A file's text as the editor holds it, and what its lines ended with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileText {
    pub text: String,
    pub line_ending: LineEnding,
}

impl FileText {
    pub fn read(path: &Path) -> std::io::Result<Self> {
        std::fs::read_to_string(path).map(Self::from)
    }
}

impl From<String> for FileText {
    fn from(text: String) -> Self {
        let line_ending = LineEnding::of(&text);
        Self { text: with_lf(text), line_ending }
    }
}

/// `path`'s text as a tab holding it would have it: what is read for the sake
/// of a position in it, or to compare it with a tab, has to be read this way.
pub fn read_text(path: &Path) -> std::io::Result<String> {
    FileText::read(path).map(|file| file.text)
}

#[cfg(test)]
#[path = "line_ending_test.rs"]
mod line_ending_test;
