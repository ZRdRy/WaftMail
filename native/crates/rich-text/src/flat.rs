//! The document as one plain string, for the platform's text input (IME, dictation, the
//! character viewer), which addresses text by UTF-16 offsets. Each textblock contributes its
//! text, with hard breaks as `"\n"`, and textblocks are separated by `"\n"` — what a browser's
//! text input client sees in a `contenteditable`. Positions between textblocks (around a
//! horizontal rule) map to the nearest textblock edge.

use crate::model::Node;

#[derive(Clone, Debug)]
struct FlatBlock {
    /// Document position of the textblock's content start.
    doc_start: usize,
    /// Document position of the textblock's content end.
    doc_end: usize,
    /// Byte offset of the block's text in [`FlatText::text`].
    byte_start: usize,
    /// UTF-16 offset of the block's text in [`FlatText::text`].
    utf16_start: usize,
}

/// A document flattened to text, with the mapping between document positions and UTF-16
/// offsets.
#[derive(Clone, Debug)]
pub struct FlatText {
    pub text: String,
    blocks: Vec<FlatBlock>,
    utf16_len: usize,
}

impl FlatText {
    pub fn new(doc: &Node) -> FlatText {
        let mut text = String::new();
        let mut blocks = Vec::new();
        let mut utf16 = 0;
        doc.descendants(&mut |node, pos, _, _| {
            if node.is_textblock() {
                if !blocks.is_empty() {
                    text.push('\n');
                    utf16 += 1;
                }
                let size = node.content().size();
                let block_text = node.text_between(0, size, None, Some("\n"));
                blocks.push(FlatBlock { doc_start: pos + 1, doc_end: pos + 1 + size, byte_start: text.len(), utf16_start: utf16 });
                utf16 += block_text.encode_utf16().count();
                text.push_str(&block_text);
                return false;
            }
            true
        });
        FlatText { text, blocks, utf16_len: utf16 }
    }

    /// The text's length in UTF-16 code units.
    pub fn len_utf16(&self) -> usize {
        self.utf16_len
    }

    fn block_text(&self, i: usize) -> &str {
        let b = &self.blocks[i];
        &self.text[b.byte_start..b.byte_start + (b.doc_end - b.doc_start)]
    }

    /// The UTF-16 offset of a document position.
    pub fn utf16_for_pos(&self, pos: usize) -> usize {
        if self.blocks.is_empty() {
            return 0;
        }
        // The last block starting at or before `pos`.
        let i = self.blocks.partition_point(|b| b.doc_start <= pos);
        if i == 0 {
            return 0;
        }
        let b = &self.blocks[i - 1];
        let text = self.block_text(i - 1);
        let offset = (pos.min(b.doc_end) - b.doc_start).min(text.len());
        let mut offset = offset;
        while !text.is_char_boundary(offset) {
            offset -= 1;
        }
        b.utf16_start + text[..offset].encode_utf16().count()
    }

    /// The document position of a UTF-16 offset (offsets on a block separator map to the end
    /// of the block before it; offsets inside a surrogate pair round down).
    pub fn pos_for_utf16(&self, offset: usize) -> usize {
        if self.blocks.is_empty() {
            return 0;
        }
        let i = self.blocks.partition_point(|b| b.utf16_start <= offset).max(1) - 1;
        let b = &self.blocks[i];
        let text = self.block_text(i);
        let mut units = b.utf16_start;
        for (byte, ch) in text.char_indices() {
            let next = units + ch.len_utf16();
            if next > offset {
                return b.doc_start + byte;
            }
            units = next;
        }
        b.doc_end
    }

    /// The byte offset in [`FlatText::text`] of a UTF-16 offset (rounded down to a character).
    pub fn byte_for_utf16(&self, offset: usize) -> usize {
        let mut units = 0;
        for (byte, ch) in self.text.char_indices() {
            let next = units + ch.len_utf16();
            if next > offset {
                return byte;
            }
            units = next;
        }
        self.text.len()
    }

    /// The text between two UTF-16 offsets, with the range actually used (rounded to
    /// characters and clamped to the text).
    pub fn text_for_utf16_range(&self, start: usize, end: usize) -> (String, std::ops::Range<usize>) {
        let end = end.min(self.utf16_len);
        let start = start.min(end);
        let (bs, be) = (self.byte_for_utf16(start), self.byte_for_utf16(end));
        let s = &self.text[bs..be];
        let real_start = self.text[..bs].encode_utf16().count();
        (s.to_string(), real_start..real_start + s.encode_utf16().count())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::html::parse_html;

    #[test]
    fn maps_positions_and_utf16() {
        // <p>a😀b</p><hr><ul><li><p>中<br>x</p></li></ul>
        let doc = parse_html("<p>a😀b</p><hr><ul><li><p>中<br>x</p></li></ul>");
        let flat = FlatText::new(&doc);
        assert_eq!(flat.text, "a😀b\n中\nx");
        assert_eq!(flat.len_utf16(), 1 + 2 + 1 + 1 + 1 + 1 + 1);
        // First paragraph content starts at 1; "a" is 1 byte, the emoji 4 bytes.
        assert_eq!(flat.utf16_for_pos(1), 0);
        assert_eq!(flat.utf16_for_pos(2), 1);
        assert_eq!(flat.utf16_for_pos(6), 3);
        assert_eq!(flat.utf16_for_pos(7), 4);
        assert_eq!(flat.pos_for_utf16(3), 6);
        assert_eq!(flat.pos_for_utf16(2), 2); // inside the surrogate pair: rounds down
        // <p>a😀b</p> is 1 + 6 + 1 = 8; <hr> 8..9; <ul> 9, <li> 10, <p> 11, content 12.
        assert_eq!(flat.pos_for_utf16(5), 12);
        assert_eq!(flat.utf16_for_pos(12), 5);
        assert_eq!(flat.utf16_for_pos(15), 6); // after 中 (3 bytes)
        assert_eq!(flat.pos_for_utf16(7), 16); // after the hard break
        assert_eq!(flat.pos_for_utf16(8), 17);
        // The hr sits between blocks: it maps to the end of the first paragraph.
        assert_eq!(flat.utf16_for_pos(8), 4);
        let (s, r) = flat.text_for_utf16_range(1, 4);
        assert_eq!(s, "😀b");
        assert_eq!(r, 1..4);
    }
}
