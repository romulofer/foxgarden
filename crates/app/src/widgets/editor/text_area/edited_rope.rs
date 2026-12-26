//! The buffer after an edit, made from the one before it: building it anew takes
//! longer the larger the file is, and every keystroke needs it twice.

use ropey::Rope;
use syntax::InputEdit;

/// `new` as a rope. `rope` holds `old`, which `edit` (`syntax::diff_edit`) made
/// into `new`; one that holds something else is not built on.
pub(in crate::widgets::editor) fn edited_rope(rope: &Rope, old: &str, new: &str, edit: &InputEdit) -> Rope {
    if *rope != *old {
        return Rope::from_str(new);
    }
    let mut edited = rope.clone();
    let start = edited.byte_to_char(edit.start_byte);
    edited.remove(start..edited.byte_to_char(edit.old_end_byte));
    edited.insert(start, &new[edit.start_byte..edit.new_end_byte]);
    edited
}

#[cfg(test)]
#[path = "edited_rope_test.rs"]
mod edited_rope_test;
