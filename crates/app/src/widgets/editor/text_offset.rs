//! Byte↔char offset conversion for editor text. Generic across everything
//! in `widgets::editor` that needs to translate between the byte offsets a
//! syntax tree deals in and the char offsets egui's `TextEdit` cursor API
//! expects — promoted out of `auto_edit` (which is about specific edit
//! transforms, not this) once a second and third file started importing
//! from it for something that had nothing to do with auto-pair/auto-indent.

/// The byte offset of `char_idx`, i.e. the char at that index's first byte.
/// `char_idx == text.chars().count()` (one past the last char) is a valid
/// query and returns `text.len()`, matching how a cursor position can
/// legitimately sit at the end of the buffer.
pub(super) fn char_to_byte(text: &str, char_idx: usize) -> usize {
    // Counts UTF-8 *lead* bytes rather than decoding characters
    // (`char_indices().nth()`): a lead byte is any byte that isn't a
    // `0b10xxxxxx` continuation, so finding the n-th character is a byte
    // scan with no decoding, no `char` construction, and no branch per
    // scalar value. Same answer, several times faster on the long spans
    // these conversions routinely cover — this is called from edit and
    // completion paths that hand it whole-document text.
    let bytes = text.as_bytes();
    let mut seen = 0;
    // Whole blocks first: counting a block's lead bytes vectorizes, looking
    // for one of them does not.
    let mut skipped = 0;
    for block in bytes.as_chunks::<BLOCK>().0 {
        let leads = leads_in_block(block);
        if seen + leads > char_idx {
            break;
        }
        seen += leads;
        skipped += BLOCK;
    }
    for (index, &byte) in bytes.iter().enumerate().skip(skipped) {
        if is_char_boundary_byte(byte) {
            if seen == char_idx {
                return index;
            }
            seen += 1;
        }
    }
    text.len()
}

/// How many bytes `char_to_byte` counts at a time.
const BLOCK: usize = 128;

/// `char_idx` limited to the length of `text`, and the byte it starts at.
pub(super) fn clamped_char_to_byte(text: &str, char_idx: usize) -> (usize, usize) {
    let byte = char_to_byte(text, char_idx);
    let char_idx = if byte == text.len() { byte_to_char(text, byte) } else { char_idx };
    (char_idx, byte)
}

/// Whether `byte` starts a UTF-8 character (i.e. isn't a `10xxxxxx`
/// continuation byte).
fn is_char_boundary_byte(byte: u8) -> bool {
    (byte as i8) >= -0x40
}

/// Inverse of `char_to_byte`: the char offset of whatever byte offset
/// `byte` falls on. Used to turn a byte position found by walking a syntax
/// tree (which only ever deals in bytes) into the char position
/// `codegen::insert_generated`/`TextEdit`'s cursor API expect.
pub(super) fn byte_to_char(text: &str, byte: usize) -> usize {
    // Same lead-byte counting as `char_to_byte`, for the same reason.
    char_count(&text.as_bytes()[..byte])
}

/// How many characters start in `bytes`.
pub(super) fn char_count(bytes: &[u8]) -> usize {
    let (blocks, rest) = bytes.as_chunks::<BLOCK>();
    let in_blocks: usize = blocks.iter().map(leads_in_block).sum();
    in_blocks + rest.iter().filter(|&&b| is_char_boundary_byte(b)).count()
}

/// The same of a block. Counted in single bytes, which one is short enough for,
/// so that the processor adds sixteen of them at once.
fn leads_in_block(block: &[u8; BLOCK]) -> usize {
    usize::from(block.iter().map(|&b| u8::from(is_char_boundary_byte(b))).sum::<u8>())
}

#[cfg(test)]
#[path = "text_offset_test.rs"]
mod text_offset_test;
