//! Finding text in one Markdown view and painting the occurrence a find bar is on.
//!
//! The app runs the search over a chat and asks each mounted view for its own
//! occurrences, because only the view knows the text it shows. A match lies inside one
//! block, ignores case, and takes any run of white space for the white space of the query.

use crate::inline::{InlineLayout, Rect};
use crate::layout::LaidOutDocument;
use crate::selection::{text_blocks, BlockSource, TextBlock};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex, MutexGuard};

/// What the find bar asked a view to paint.
#[derive(Clone, Debug, PartialEq)]
struct Asked {
    query: String,
    occurrence: usize,
    background: u32,
    color: u32,
}

/// The occurrence each view paints, by tag.
#[derive(Default)]
pub struct FindState {
    asked: Mutex<HashMap<i32, Asked>>,
}

/// One painted occurrence: the block it is in, the block's text with the occurrence in its own
/// color, and what is filled behind it.
pub struct FoundText {
    pub source: BlockSource,
    pub text: Arc<InlineLayout>,
    pub rects: Vec<Rect>,
    pub background: u32,
}

/// The answer to a find command.
#[derive(Debug, Default, PartialEq)]
pub struct Found {
    pub count: usize,
    /// Where the letters of the painted occurrence are in the view, when there is one.
    pub top: f32,
    pub height: f32,
}

impl FindState {
    /// Counts the occurrences of `query` and paints `occurrence` of them, or none.
    pub fn find(
        &self,
        tag: i32,
        doc: &LaidOutDocument,
        query: &str,
        occurrence: Option<usize>,
        (background, color): (u32, u32),
    ) -> Found {
        let blocks = text_blocks(doc);
        let matches = matches(&blocks, query);
        let mut found = Found {
            count: matches.len(),
            ..Found::default()
        };
        let selected = occurrence.and_then(|index| Some((index, matches.get(index)?)));
        let Some((index, (block, range))) = selected else {
            self.clear(tag);
            return found;
        };
        let block = &blocks[*block];
        if let Some(rect) = block
            .text
            .and_then(|text| text.font_rects(range.clone()).first().copied())
        {
            found.top = block.origin.1 + rect.y;
            found.height = rect.height;
        }
        self.lock().insert(
            tag,
            Asked {
                query: query.to_string(),
                occurrence: index,
                background,
                color,
            },
        );
        found
    }

    pub fn clear(&self, tag: i32) {
        self.lock().remove(&tag);
    }

    /// Forgets the views `mounted` does not list.
    pub fn retain(&self, mounted: impl Fn(i32) -> bool) {
        self.lock().retain(|tag, _| mounted(*tag));
    }

    /// What `tag` paints. The text may have grown since the command, so it is found again.
    pub fn painted(&self, tag: i32, doc: &LaidOutDocument) -> Option<FoundText> {
        let asked = self.lock().get(&tag)?.clone();
        let blocks = text_blocks(doc);
        let (block, range) = matches(&blocks, &asked.query)
            .into_iter()
            .nth(asked.occurrence)?;
        let block = &blocks[block];
        let text = block.text?;
        Some(FoundText {
            source: block.source,
            rects: text.font_rects(range.clone()),
            text: text.with_color(&range, asked.color),
            background: asked.background,
        })
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<i32, Asked>> {
        self.asked.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The occurrences of `query`: the block and the byte range in its text, in reading order.
fn matches(blocks: &[TextBlock<'_>], query: &str) -> Vec<(usize, Range<usize>)> {
    let words: Vec<Vec<char>> = query
        .split_whitespace()
        .map(|word| word.chars().map(fold).collect())
        .collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut found = Vec::new();
    for (index, block) in blocks.iter().enumerate() {
        let text = block.text.map_or("", |layout| layout.text.text.as_str());
        let chars: Vec<(usize, char)> = text
            .char_indices()
            .map(|(offset, ch)| (offset, fold(ch)))
            .collect();
        let mut at = 0;
        while at < chars.len() {
            let Some(end) = match_at(&chars, at, &words) else {
                at += 1;
                continue;
            };
            let end_offset = chars.get(end).map_or(text.len(), |(offset, _)| *offset);
            found.push((index, chars[at].0..end_offset));
            at = end;
        }
    }
    found
}

/// Where a match that starts at `at` ends.
fn match_at(chars: &[(usize, char)], mut at: usize, words: &[Vec<char>]) -> Option<usize> {
    for (index, word) in words.iter().enumerate() {
        if index > 0 {
            let spaces = chars[at..]
                .iter()
                .take_while(|(_, ch)| ch.is_whitespace())
                .count();
            if spaces == 0 {
                return None;
            }
            at += spaces;
        }
        let end = at + word.len();
        let same = chars
            .get(at..end)?
            .iter()
            .zip(word)
            .all(|((_, ch), wanted)| ch == wanted);
        if !same {
            return None;
        }
        at = end;
    }
    Some(at)
}

/// The lowercase of `ch`, when that is one character.
fn fold(ch: char) -> char {
    let mut lower = ch.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(only), None) => only,
        _ => ch,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::layout_document;
    use crate::model::MarkdownSnapshot;
    use serde_json::json;

    fn doc_of(paragraphs: &[&str]) -> LaidOutDocument {
        let children: Vec<_> = paragraphs
            .iter()
            .map(|text| json!({"type": "Paragraph", "children": [{"type": "Text", "content": text}]}))
            .collect();
        let snapshot: MarkdownSnapshot = serde_json::from_value(json!({
            "style": {"paragraph": {"fontSize": 15.0, "lineHeight": 21.0}},
            "contentHash": 1,
            "ast": {"type": "Document", "children": children},
        }))
        .expect("snapshot");
        layout_document(&snapshot, Some(400.0), 0.0)
    }

    fn find(state: &FindState, doc: &LaidOutDocument, query: &str, at: Option<usize>) -> Found {
        state.find(1, doc, query, at, (0xFFFF_0000, 0xFF00_00FF))
    }

    #[test]
    fn counts_in_every_block_without_case_and_across_white_space() {
        let doc = doc_of(&["Find me, FIND  me", "nothing", "find\u{a0}me and find you"]);
        let state = FindState::default();
        assert_eq!(find(&state, &doc, " find me ", None).count, 3);
        assert_eq!(find(&state, &doc, "find", None).count, 4);
        assert_eq!(find(&state, &doc, "  ", None).count, 0);
        assert_eq!(find(&state, &doc, "menothing", None).count, 0);
        assert!(state.painted(1, &doc).is_none());
    }

    #[test]
    fn an_occurrence_is_painted_in_its_block_until_it_is_cleared() {
        let doc = doc_of(&["one", "한글 One two"]);
        let state = FindState::default();
        let found = find(&state, &doc, "one", Some(1));
        assert_eq!(found.count, 2);
        assert!(found.top > 0.0, "the second paragraph is lower");

        let painted = state.painted(1, &doc).expect("painted");
        let mut start = 0;
        let runs: Vec<_> = painted
            .text
            .text
            .runs
            .iter()
            .map(|run| {
                start += run.len;
                (
                    &painted.text.text.text[start - run.len..start],
                    run.style.color == 0xFF00_00FF,
                )
            })
            .collect();
        assert_eq!(runs, [("한글 ", false), ("One", true), (" two", false)]);
        // Without fonts every character is half its size wide.
        let [rect] = painted.rects[..] else {
            panic!("{:?}", painted.rects)
        };
        assert_eq!((rect.x, rect.width), (3.0 * 7.5, 3.0 * 7.5));
        assert_eq!(painted.background, 0xFFFF_0000);

        state.clear(1);
        assert!(state.painted(1, &doc).is_none());
    }

    #[test]
    fn text_that_grew_keeps_the_occurrence_and_a_missing_one_paints_nothing() {
        let state = FindState::default();
        find(&state, &doc_of(&["a match"]), "match", Some(0));
        assert!(state.painted(1, &doc_of(&["a match that grew"])).is_some());
        assert!(state.painted(1, &doc_of(&["gone"])).is_none());
    }
}
