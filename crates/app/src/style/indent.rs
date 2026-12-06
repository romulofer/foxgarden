/// The editor's indentation style, selectable via Settings > Indentation.
/// Drives what one indent level looks like for auto-indent (Enter after
/// `{`), Tab with no selection, and Tab/Shift+Tab block indent/dedent over
/// a selection — every place `widgets::editor` decides "insert one level
/// of indentation" reads from this instead of a hardcoded 4-space string.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct IndentSettings {
    pub use_tabs: bool,
    /// Spaces per indent level when `use_tabs` is false. Ignored when it's
    /// true — a literal tab is always exactly one level regardless of width.
    pub width: usize,
    /// Indent each file the way it is already written (`fg_core::
    /// detect_indent`, kept on the `Document` at open) rather than with the
    /// two fields above, which then only apply to a file whose text shows
    /// no indentation yet. On by default, as in most editors.
    pub detect: bool,
}

impl Default for IndentSettings {
    fn default() -> Self {
        Self {
            use_tabs: false,
            width: 4,
            detect: true,
        }
    }
}

impl IndentSettings {
    /// The settings to edit `doc` with: its own detected indentation when
    /// `detect` is on and the file showed one, these settings otherwise. A
    /// tab-indented file keeps `width`, the only thing it says nothing about.
    pub fn for_document(self, doc: &fg_core::Document) -> Self {
        match doc.detected_indent {
            Some(found) if self.detect => Self {
                use_tabs: found.use_tabs,
                width: if found.use_tabs { self.width } else { found.width },
                detect: true,
            },
            _ => self,
        }
    }

    /// The literal string one indent level inserts.
    pub fn unit(self) -> String {
        if self.use_tabs {
            "\t".to_string()
        } else {
            " ".repeat(self.width.max(1))
        }
    }
}

#[cfg(test)]
#[path = "indent_test.rs"]
mod indent_test;
