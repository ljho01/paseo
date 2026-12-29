// Marks where Chromium may wrap each line of a text file, with a "‖". gpui-fast
// keeps the result as a test, crates/gpui/src/fast/line_break_table.txt: add
// lines there without marks and run this on it. Lines that start with "# " stay
// as they are.
//
//   node packages/app/gpui/parity/line-breaks.mjs <file>
import { readFile, writeFile } from "node:fs/promises";
import { launchElectron } from "./launch.mjs";
import { readState } from "./paths.mjs";

const MARK = "‖";
const [file] = process.argv.slice(2);
if (!file) throw new Error("Name the file to mark");
const lines = (await readFile(file, "utf8")).split("\n").map((line) => line.replaceAll(MARK, ""));

/** The UTF-16 offsets at which each text starts a new row when there is no room at all. */
function rowStarts(texts) {
  const box = document.createElement("div");
  box.style.cssText =
    "position:fixed;top:0;left:0;width:0;white-space:pre-wrap;font:10px/20px system-ui";
  document.body.append(box);
  const range = document.createRange();
  const starts = texts.map((text) => {
    const node = document.createTextNode(text);
    box.replaceChildren(node);
    const found = [];
    let last = null;
    let offset = 0;
    for (const character of text) {
      range.setStart(node, offset);
      range.setEnd(node, offset + character.length);
      const top = range.getClientRects()[0]?.top;
      if (top !== undefined && last !== null && top > last) found.push(offset);
      last = top ?? last;
      offset += character.length;
    }
    return found;
  });
  box.remove();
  return starts;
}

const { page, close } = await launchElectron(await readState());
try {
  await page.waitForLoadState("load");
  const starts = await page.evaluate(rowStarts, lines);
  const marked = lines.map((line, index) => {
    if (line.startsWith("# ")) return line;
    const cuts = [0, ...starts[index], line.length];
    return cuts
      .slice(1)
      .map((end, at) => line.slice(cuts[at], end))
      .join(MARK);
  });
  await writeFile(file, marked.join("\n"));
} finally {
  await close();
}
