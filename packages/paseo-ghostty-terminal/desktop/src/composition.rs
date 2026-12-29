//! Text an input method is still composing, as the document it edits: offsets are
//! UTF-16 code units from the start of that text, which is all it can read.

use std::ops::Range;

#[derive(Debug, Default)]
pub struct Composition {
    text: String,
    /// What the input method has selected, or where its caret is.
    selected: Range<usize>,
}

impl Composition {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Replaces `range`, or everything, with `text`. `selected` counts from the
    /// start of `text`.
    pub fn replace(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
    ) {
        let range = range.unwrap_or(0..usize::MAX);
        let start = self.byte(range.start);
        let end = self.byte(range.end).max(start);
        self.text.replace_range(start..end, text);
        let before = utf16(&self.text[..start]);
        let selected = selected.unwrap_or_else(|| {
            let end = utf16(text);
            end..end
        });
        self.selected = before + selected.start..before + selected.end;
    }

    /// Ends the composition with the text as it is.
    pub fn take(&mut self) -> Option<String> {
        let text = std::mem::take(self).text;
        (!text.is_empty()).then_some(text)
    }

    pub fn marked(&self) -> Option<Range<usize>> {
        (!self.text.is_empty()).then(|| 0..utf16(&self.text))
    }

    pub fn selected(&self) -> Range<usize> {
        self.selected.clone()
    }

    /// The text of `range`, and the range itself where the text ends first.
    pub fn slice(&self, range: Range<usize>) -> (&str, Range<usize>) {
        let start = self.byte(range.start);
        let end = self.byte(range.end).max(start);
        let text = &self.text[start..end];
        let from = utf16(&self.text[..start]);
        (text, from..from + utf16(text))
    }

    /// The byte offset of a UTF-16 one, at the end of the text at most.
    fn byte(&self, offset: usize) -> usize {
        let mut units = 0;
        self.text
            .char_indices()
            .find(|(_, character)| {
                units += character.len_utf16();
                units > offset
            })
            .map_or(self.text.len(), |(index, _)| index)
    }
}

fn utf16(text: &str) -> usize {
    text.encode_utf16().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_step_replaces_the_text_before_it() {
        let mut composition = Composition::default();
        for text in ["ㅎ", "하", "한"] {
            composition.replace(None, text, Some(1..1));
            assert_eq!(composition.text(), text);
            assert_eq!(composition.marked(), Some(0..1));
            assert_eq!(composition.selected(), 1..1);
        }

        assert_eq!(composition.take().as_deref(), Some("한"));
        assert_eq!(composition.marked(), None);
        assert_eq!(composition.selected(), 0..0);
        assert_eq!(composition.take(), None);
    }

    #[test]
    fn offsets_count_utf16_units() {
        let mut composition = Composition::default();
        composition.replace(None, "a🚀한", None);
        assert_eq!(composition.marked(), Some(0..4));
        assert_eq!(composition.selected(), 4..4);
        assert_eq!(composition.slice(1..3), ("🚀", 1..3));
        assert_eq!(composition.slice(3..9), ("한", 3..4));

        composition.replace(Some(1..3), "b", Some(0..1));
        assert_eq!(composition.text(), "ab한");
        assert_eq!(composition.selected(), 1..2);
    }
}
