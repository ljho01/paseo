# RaTeX

The formula engine of the GPUI desktop client: it parses LaTeX as KaTeX does and says where each glyph, line and path goes. `../src/math.rs` calls it and draws the result. The phones do not use this folder; they keep the prebuilt library that `../../ratex-version.json` names.

| | |
| --- | --- |
| Source | [erweixin/RaTeX](https://github.com/erweixin/RaTeX), tag `v0.1.14` (see `VERSION`), folders `crates/`, `fonts/` and `tests/golden/test_cases.txt` |
| Follows | KaTeX 0.16.47, the version in the app's `package-lock.json`, with the options in `src/web/renderers/KaTeXRenderer.tsx` |
| Licence | MIT, in `LICENSE` and in each crate. The parts that follow KaTeX's source carry `LICENSE-KaTeX` (MIT), the fonts `crates/ratex-font/LICENSE-KaTeX-fonts` (SIL OFL 1.1) |

`packages/app/gpui/packaging/licenses.mjs` reads licence files beside each crate's `Cargo.toml`. A licence that is only in this folder does not reach the app.

## What differs from upstream

The goal here is the picture that KaTeX gives in Electron. Upstream has other goals too, so expect most files to differ.

- **Left out:** every crate that layout does not need (C interface, SVG, PDF, PNG, WebAssembly, font loading), and the command line programs. `math.rs` calls the crates directly and draws by itself.
- **Left out of the parser:** `mhchem` (`\ce`, `\pu`), `bussproofs` and everything else upstream accepts and KaTeX refuses. Electron does not load KaTeX's mhchem extension and shows such a formula as an error, so this client does too. `regex-lite`, `fancy-regex`, `phf` and `unicode-normalization` went with them.
- **`ratex-types`, `ratex-font`, `ratex-lexer`, `ratex-parser`** keep upstream's structure and are corrected against KaTeX: its errors, its limits, its macros and the functions upstream lacks.
- **`ratex-layout`** keeps upstream's file names where the subject is the same, but its contents are KaTeX's builders (`buildHTML.ts`, `delimiter.ts`, `stretchy.ts` and the `htmlBuilder` of each function) and the part of `katex.css` that they rely on.
- **Lengths are physical pixels.** Chrome cuts lengths to 1/64 of a pixel, rounds the ascent of a font to whole pixels and puts text and boxes on whole pixels by different rules. `units.rs`, `layout_box.rs` and `to_display.rs` do the same, because the difference is a whole pixel in places.
- **Generated tables** (`symbols_data.rs`, `metrics_data.rs`, `macros_data.rs`, `unicode_symbols.rs`, `svg_geometry.rs`) come from KaTeX's source through `scripts/tables.mjs`. Do not edit them.

These differences from Electron are known:

- KaTeX's equation numbers count through the whole page. Here they count through one document.
- `‼` is invisible in Electron, because its browser takes the hidden MathML text for the end of the formula. It is drawn here.
- A formula with more than 100 groups in each other shows as its source. A `\frac{…}` or `\sqrt{…}` counts as two. KaTeX does the same when it runs out of stack, which is between 400 and 800 fractions in each other.
- A colored box from `\colorbox` in a `\rlap` or `\vphantom` covers what comes after it in Electron. Here what comes later is on top.
- Two runs of right-to-left text with a space between them, as in `\text{العربية עברית}`, are in the order they are written.
- In a long row of signs that KaTeX's fonts lack, one can come from another font than in Electron, as `◊` in `◁◊○●★`.
- A color that only a browser knows, as in `\textcolor{inherit}{x}` or `\textcolor{canvas}{x}`, is ignored.

## Checks

Run these from the repository root. The formulas are upstream's (`tests/golden/test_cases.txt`), KaTeX's functions (`tests/compare/functions.txt`) and what coding agents write in chats (`tests/compare/chats.txt`), one a line, each in display and inline style.

```bash
cargo test --offline --manifest-path packages/react-native-enriched-markdown/desktop/ratex/Cargo.toml
node packages/react-native-enriched-markdown/desktop/ratex/scripts/compare-trees.mjs
node packages/react-native-enriched-markdown/desktop/ratex/scripts/compare-pictures.mjs
node packages/react-native-enriched-markdown/desktop/ratex/scripts/compare-pictures.mjs --px 18.15 '\frac{a}{b}'
```

`compare-trees.mjs` compares the parse trees and error messages. `compare-pictures.mjs` renders with the app's KaTeX, style sheet and fonts in the parity Electron and compares the position, size, font and colour of every character, line, box and path. It prints each formula with its first difference and needs a fixture daemon (`packages/app/gpui/parity/daemon.mjs`). Without `--px` it measures at about 1000 px, where the rounding does not hide anything. Run it at the app's sizes as well, 18.15 and 19.36, where the rounding is what you check. On a Retina display, 9.075 is what 18.15 is on a display with one pixel per point.

The script does not check the fonts of the system. Characters that KaTeX's fonts lack have the width that they have in the page, in the engine as well. Which font they come from is up to `math.rs`, which follows Chrome: for each stretch of one script Chrome asks macOS for the font of the first missing letter, or else of the first missing sign, and takes everything from it that it has. So `✓` looks different in `\text{통과 ✓}` and in `\text{✓}`.

Neither script draws with `math.rs`. After a change there, look at the formulas in both apps, also at empty and very wide ones.

## Taking a new version

For a new KaTeX, run `scripts/tables.mjs`, then `cargo fmt`, then both comparisons, and port what KaTeX changed in its builders until they agree.

For a new RaTeX, compare upstream's two tags, not upstream with this folder. Take over what changed in the lexer and the parser, and only if KaTeX does the same. Changes to upstream's layout do not apply here. Update `VERSION`, `tests/golden/test_cases.txt` and the versions in `Cargo.toml`.
