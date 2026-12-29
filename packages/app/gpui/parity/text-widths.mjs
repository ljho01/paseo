// Writes the width Chromium gives each line of a text file in front of it, in
// pixels, with two device pixels to the point. gpui-fast keeps the result as a
// test, crates/gpui_apple/src/fast/chromium_widths.txt: add lines there with a tab
// in front and run this on it. A line that starts with "@ " has the style of the
// lines after it. Lines that start with "# " stay as they are.
//
//   node packages/app/gpui/parity/text-widths.mjs <file>
import { readFile, writeFile } from "node:fs/promises";
import { launchElectron } from "./launch.mjs";
import { readState } from "./paths.mjs";

const [file] = process.argv.slice(2);
if (!file) throw new Error("Name the file with the texts");
const lines = (await readFile(file, "utf8")).split("\n");

const texts = [];
let style = "";
for (const [index, line] of lines.entries()) {
  if (line.startsWith("@ ")) style = line.slice(2);
  else if (line && !line.startsWith("# ")) {
    texts.push({ index, style, text: line.slice(line.indexOf("\t") + 1) });
  }
}

function widthsOf(items) {
  return items.map((item) => {
    const box = document.createElement("div");
    // The app sets its own font on what has none by an id.
    const declarations = item.style.replaceAll(";", " !important;");
    box.style.cssText = `${declarations} position:fixed;top:0;left:0;white-space:pre`;
    box.textContent = item.text;
    document.body.append(box);
    const { width } = box.getBoundingClientRect();
    box.remove();
    return width;
  });
}

const { page, close } = await launchElectron(await readState());
try {
  await page.waitForLoadState("load");
  const widths = await page.evaluate(widthsOf, texts);
  for (const [at, { index, text }] of texts.entries()) {
    lines[index] = `${widths[at].toFixed(2)}\t${text}`;
  }
  await writeFile(file, lines.join("\n"));
} finally {
  await close();
}
