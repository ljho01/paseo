//! Where a row of text may end: where the renderer's own text may, and on either
//! side of a picture or a formula.

use crate::inline::ATOM;
use gpui::LineWrapper;

/// The offsets inside `line`, which has no newline, at which a row may end.
pub fn break_offsets(line: &str) -> Vec<usize> {
    let mut offsets: Vec<usize> = LineWrapper::break_indices(line).collect();
    let words = offsets.len();
    for (atom, _) in line.match_indices(ATOM) {
        offsets.extend([atom, atom + ATOM.len_utf8()]);
    }
    if offsets.len() > words {
        // A space ends no row before it, also next to a picture.
        offsets.retain(|offset| {
            *offset > 0 && line[*offset..].starts_with(|next| next != ' ' && next != '\t')
        });
        offsets.sort_unstable();
        offsets.dedup();
    }
    offsets
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `text` with a `·` everywhere a row may end inside it.
    fn cut(text: &str) -> String {
        let mut out = String::new();
        let mut start = 0;
        for offset in break_offsets(text) {
            out.push_str(&text[start..offset]);
            out.push('·');
            start = offset;
        }
        out.push_str(&text[start..]);
        out
    }

    #[test]
    fn code_and_paths_stay_whole_and_hyphens_end_a_row() {
        assert_eq!(cut("src/app.ts"), "src/app.ts");
        assert_eq!(cut("foo_bar a|b e.g.b"), "foo_bar ·a|b ·e.g.b");
        assert_eq!(cut("npm run build:client"), "npm ·run ·build:client");
        assert_eq!(cut("v1.2-beta.3"), "v1.2-·beta.3");
        assert_eq!(cut("x--y /-a -1"), "x-·-·y ·/-·a ·-1");
        assert_eq!(cut("http://a.b/c-d?e=f&g=h"), "http://a.b/c-·d?·e=f&g=h");
        assert_eq!(cut("2026-01-15"), "2026-·01-·15");
        assert_eq!(cut("call(x)(y)[0]"), "call(x)·(y)·[0]");
    }

    #[test]
    fn hangul_breaks_between_syllables_but_not_from_its_punctuation() {
        assert_eq!(cut("한글(영어)"), "한·글·(영·어)");
        assert_eq!(cut("한글, 가."), "한·글, ·가.");
        assert_eq!(cut("code가 1가"), "code·가 ·1·가");
        assert_eq!(cut("가\"나\""), "가\"나\"");
        assert_eq!(cut("（가）나"), "（가）·나");
        assert_eq!(cut("₩100원"), "₩100·원");
    }

    #[test]
    fn dashes_and_ellipses() {
        assert_eq!(cut("a—b"), "a·—·b");
        assert_eq!(cut("a…b"), "a…·b");
        assert_eq!(cut("a–b"), "a–·b");
        assert_eq!(cut("no\u{a0}break"), "no\u{a0}break");
    }

    #[test]
    fn a_picture_is_a_word_of_its_own() {
        assert_eq!(cut(&format!("({ATOM}),")), format!("(·{ATOM}·),"));
    }
}
