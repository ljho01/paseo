import { existsSync, readdirSync } from "node:fs";
import path from "node:path";

const EXPLORER = "workspace-explorer-toggle";
const SOURCE = "file-source-editor";

/** The names in a folder as the explorer sorts them, folders first. */
function list(folder) {
  const entries = readdirSync(folder, { withFileTypes: true });
  return entries
    .toSorted(
      (left, right) =>
        Number(right.isDirectory()) - Number(left.isDirectory()) ||
        left.name.localeCompare(right.name),
    )
    .map((entry) => entry.name);
}

/** The scenes over the files of seed-editor.mjs, which only a fixture that ran it has. */
export default (state) => {
  const folder = path.join(state.cwd, "code");
  if (!existsSync(folder)) return [];
  const names = list(folder);
  const folderRow = list(state.cwd).indexOf("code");

  /** Opens a file of the folder and leaves the explorer closed. */
  async function open(ui, name) {
    await ui.click(EXPLORER);
    await ui.click("workspace-tab-files");
    await ui.click(`file-explorer-row-${folderRow}`);
    await ui.click(`file-explorer-row-${folderRow + 1 + names.indexOf(name)}`);
    await ui.click(`file-explorer-row-${folderRow}`);
    await ui.click(EXPLORER);
    await ui.wait(1_500);
  }
  const file = (scene, name, then) => ({
    name: `editor-${scene}`,
    run: async (ui) => {
      await open(ui, name);
      await then?.(ui);
    },
    leave: (ui) => ui.press("Meta+w"),
  });
  /** Such a file opens on its preview. */
  const showSource = async (ui) => {
    await ui.click("file-mode-source");
    await ui.wait(1_500);
  };
  /**
   * As a wheel does it. In one leap CodeMirror places the lines by the estimated height of those
   * it passed over, a pixel off, which another editor has no reason to repeat.
   */
  const scrollFar = async (ui) => {
    for (let step = 0; step < 10; step++) await ui.scroll(SOURCE, 0, 300);
  };
  return [
    file("typescript", "app.tsx"),
    file("python", "main.py"),
    file("tabs", "server.go"),
    file("html", "page.html", showSource),
    file("wrap", "notes.md", showSource),
    file("minified", "minified.js"),
    file("css", "style.css"),
    file("json", "data.json"),
    file("large", "ten-thousand.ts", scrollFar),
    file("readonly", "hundred-thousand-large.ts"),
    file("sideways", "app.tsx", (ui) => ui.scroll(SOURCE, 400, 0)),
    file("selection", "app.tsx", (ui) => ui.drag(SOURCE, { x: 180, y: 90 }, { x: 330, y: 210 })),
    file("bracket", "app.tsx", (ui) => ui.click(SOURCE, { x: 372, y: 198 })),
    file("find", "app.tsx", async (ui) => {
      await ui.click(SOURCE, { x: 180, y: 90 });
      await ui.press("Meta+f");
      await ui.type(undefined, "title");
    }),
    file("replace", "app.tsx", async (ui) => {
      await ui.click(SOURCE, { x: 180, y: 90 });
      await ui.press("Meta+f");
      await ui.type(undefined, "title");
      await ui.press("Shift+Tab");
      await ui.press("Enter");
    }),
    file("go-to-line", "app.tsx", async (ui) => {
      await ui.click(SOURCE, { x: 180, y: 90 });
      await ui.press("Meta+Alt+g");
    }),
  ];
};
