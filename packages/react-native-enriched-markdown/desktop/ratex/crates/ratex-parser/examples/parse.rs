//! Writes the parse tree of each formula as JSON, for `scripts/compare-trees.mjs`.
//!
//! Reads a JSON list of `[formula, is display]` and answers with one line for each: the tree, or
//! `{"error": …, "internal": …}`.

use std::io::{self, BufWriter, Write};

fn main() -> io::Result<()> {
    let formulas: Vec<(String, bool)> = serde_json::from_reader(io::stdin().lock())?;
    let mut out = BufWriter::new(io::stdout().lock());
    for (formula, display_mode) in formulas {
        match ratex_parser::parse_tree(&formula, display_mode) {
            Ok(tree) => serde_json::to_writer(&mut out, &tree)?,
            Err(error) => serde_json::to_writer(
                &mut out,
                &serde_json::json!({ "error": error.message, "internal": error.is_internal }),
            )?,
        }
        out.write_all(b"\n")?;
    }
    out.flush()
}
