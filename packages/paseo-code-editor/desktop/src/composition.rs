//! What an input method types. JS puts it in the text, a moment later. An input
//! method asks what the text is at once, so until JS has answered, this keeps
//! what it typed since.

use std::collections::VecDeque;
use std::ops::Range;

use crate::document::Document;
use crate::rope::units;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Step {
    /// The number of the input that JS answers.
    input: u64,
    /// What it replaces instead of the composed text or the selection.
    replaces: Option<Range<usize>>,
    text: String,
    /// Whether the text is final, or still being composed.
    typed: bool,
}

#[derive(Debug, Default)]
pub struct Composition {
    steps: VecDeque<Step>,
    /// What is selected in the text being composed, while there is any.
    selected: Option<Range<usize>>,
}

/// The text as the input method takes it to be: `replaced` of the document is
/// `text` instead.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Composed {
    pub replaced: Range<usize>,
    pub text: String,
    pub marked: Option<Range<usize>>,
    pub selected: Range<usize>,
    pub reversed: bool,
}

impl Composition {
    pub fn is_active(&self) -> bool {
        self.selected.is_some()
    }

    pub fn mark(
        &mut self,
        input: u64,
        replaces: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
    ) {
        let end = units(text);
        self.selected = (end > 0).then(|| selected.unwrap_or(end..end));
        self.steps.push_back(Step {
            input,
            replaces,
            text: text.to_string(),
            typed: false,
        });
    }

    pub fn commit(&mut self, input: u64, replaces: Option<Range<usize>>, text: &str) {
        self.selected = None;
        self.steps.push_back(Step {
            input,
            replaces,
            text: text.to_string(),
            typed: true,
        });
    }

    /// Forgets the composition: what was typed stays.
    pub fn finish(&mut self) {
        self.selected = None;
    }

    pub fn marked(&self, document: &Document) -> Option<Range<usize>> {
        self.after(document).marked
    }

    pub fn read(&mut self, document: &Document) -> Composed {
        self.steps.retain(|step| step.input > document.answered);
        self.after(document)
    }

    /// The document after the steps that JS has not taken yet.
    fn after(&self, document: &Document) -> Composed {
        let steps = || {
            self.steps
                .iter()
                .filter(|step| step.input > document.answered)
        };
        let main = document.selection.first().copied().unwrap_or_default();
        let composed = document.composed.clone();
        let replaces = steps().find_map(|step| step.replaces.clone());
        if steps().next().is_none() {
            let marked = composed.filter(|_| self.selected.is_some());
            let selected = match (&marked, &self.selected) {
                (Some(marked), Some(selected)) => {
                    marked.start + selected.start..marked.start + selected.end
                }
                _ => main.range(),
            };
            return Composed {
                replaced: 0..0,
                text: String::new(),
                marked,
                selected,
                reversed: main.head < main.anchor,
            };
        }
        let mut current = composed
            .clone()
            .map(|range| document.rope().slice(range))
            .unwrap_or_default();
        let replaced = replaces.or(composed).unwrap_or(main.range());
        let mut typed = String::new();
        for step in steps() {
            if step.typed {
                typed.push_str(&step.text);
                current.clear();
            } else {
                current.clone_from(&step.text);
            }
        }
        let start = replaced.start + units(&typed);
        let marked = self
            .selected
            .is_some()
            .then(|| start..start + units(&current));
        let selected = match &self.selected {
            Some(selected) => start + selected.start..start + selected.end,
            None => start..start,
        };
        Composed {
            replaced,
            text: typed + &current,
            marked,
            selected,
            reversed: false,
        }
    }
}

impl Composed {
    /// The text in a range, and that range within what there is.
    pub fn slice(&self, document: &Document, range: Range<usize>) -> (String, Range<usize>) {
        let inserted = units(&self.text);
        let length = document.rope().len() - self.replaced.len() + inserted;
        let range = range.start.min(length)..range.end.clamp(range.start.min(length), length);
        if self.replaced.is_empty() && self.text.is_empty() {
            return (document.rope().slice(range.clone()), range);
        }
        let mut text = String::new();
        let start = self.replaced.start;
        if range.start < start {
            text += &document.rope().slice(range.start..range.end.min(start));
        }
        let within = range.start.clamp(start, start + inserted) - start
            ..range.end.clamp(start, start + inserted) - start;
        text += &self.text[crate::rope::byte_at(&self.text, within.start)
            ..crate::rope::byte_at(&self.text, within.end)];
        if range.end > start + inserted {
            let shift = |offset: usize| offset - inserted + self.replaced.len();
            text += &document
                .rope()
                .slice(shift(range.start.max(start + inserted))..shift(range.end));
        }
        (text, range)
    }

    /// Where an offset of this text is in the document, as it is now.
    pub fn in_document(&self, offset: usize) -> usize {
        let inserted = units(&self.text);
        if offset <= self.replaced.start {
            offset
        } else if offset >= self.replaced.start + inserted {
            offset - inserted + self.replaced.len()
        } else {
            offset.min(self.replaced.end)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Update;

    fn document(text: &str, at: usize) -> Document {
        let mut document = Document::open(text);
        document.update(Update {
            selection: Some(vec![(at, at, 0)]),
            ..Update::default()
        });
        document
    }

    fn answer(document: &mut Document, input: u64, change: (usize, usize, &str), marked: bool) {
        let (from, to, text) = change;
        let end = from + units(text);
        document.update(Update {
            changes: vec![(from, to, text.to_string())],
            selection: Some(vec![(end, end, 0)]),
            answer: Some(input),
            composed: marked.then_some((from, end)),
            ..Update::default()
        });
    }

    #[test]
    fn hangul_is_read_back_before_js_has_answered() {
        let mut document = document("ab", 1);
        let mut composition = Composition::default();
        composition.mark(1, None, "ㅎ", None);
        composition.mark(2, None, "하", None);

        let composed = composition.read(&document);
        assert_eq!(composed.marked, Some(1..2));
        assert_eq!(composed.selected, 2..2);
        assert_eq!(composed.slice(&document, 0..9), ("a하b".to_string(), 0..3));

        answer(&mut document, 1, (1, 1, "ㅎ"), true);
        let composed = composition.read(&document);
        assert_eq!(composed.slice(&document, 0..9).0, "a하b");
        assert_eq!(composed.marked, Some(1..2));

        answer(&mut document, 2, (1, 2, "하"), true);
        let composed = composition.read(&document);
        assert_eq!(composed.marked, Some(1..2));
        assert_eq!(composed.selected, 2..2);
        assert_eq!(composed.slice(&document, 0..9).0, "a하b");
    }

    #[test]
    fn a_syllable_is_followed_by_the_next_one() {
        let mut document = document("", 0);
        let mut composition = Composition::default();
        composition.mark(1, None, "한", None);
        answer(&mut document, 1, (0, 0, "한"), true);
        composition.commit(2, None, "하");
        composition.mark(3, None, "나", None);

        let composed = composition.read(&document);
        assert_eq!(composed.slice(&document, 0..9).0, "하나");
        assert_eq!(composed.marked, Some(1..2));

        answer(&mut document, 2, (0, 1, "하"), false);
        assert_eq!(composition.read(&document).slice(&document, 0..9).0, "하나");
        answer(&mut document, 3, (1, 1, "나"), true);
        let composed = composition.read(&document);
        assert_eq!(composed.slice(&document, 0..9).0, "하나");
        assert_eq!(composed.marked, Some(1..2));
        composition.finish();
        assert_eq!(composition.read(&document).marked, None);
    }

    #[test]
    fn a_letter_is_replaced_by_the_accented_one() {
        let document = document("cafe", 4);
        let mut composition = Composition::default();
        composition.commit(1, Some(3..4), "é");

        let composed = composition.read(&document);

        assert_eq!(composed.slice(&document, 0..9).0, "café");
        assert_eq!(composed.selected, 4..4);
        assert_eq!(composed.in_document(4), 4);
    }
}
