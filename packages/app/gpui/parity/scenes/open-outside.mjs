// The menus that open a folder or a file in another program.
import { readdirSync } from "node:fs";

const EXPLORER = "workspace-explorer-toggle";
/** The rows of `src` and README.md: the explorer lists the folders first, then the files. */
function findRows(cwd) {
  const entries = readdirSync(cwd, { withFileTypes: true });
  const namesOf = (isFolder) =>
    entries
      .filter((entry) => entry.isDirectory() === isFolder)
      .map(({ name }) => name)
      .sort((a, b) => a.localeCompare(b));
  const rows = [...namesOf(true), ...namesOf(false)];
  return { folder: rows.indexOf("src"), file: rows.indexOf("README.md") };
}
const README = "workspace-tab-file_README.md";

const escape = (ui) => ui.press("Escape");
const openFiles = async (ui) => {
  await ui.click(EXPLORER);
  await ui.click("workspace-tab-files");
};

export default ({ cwd }) => [
  ...Object.entries(findRows(cwd)).map(([name, row]) => ({
    name: `${name}-menu`,
    run: async (ui) => {
      await openFiles(ui);
      await ui.rightClick(`file-explorer-row-${row}`);
    },
    leave: async (ui) => {
      await escape(ui);
      await ui.click(EXPLORER);
    },
  })),
  {
    name: "file-tab-menu",
    run: async (ui) => {
      await openFiles(ui);
      await ui.click(`file-explorer-row-${findRows(cwd).file}`);
      await ui.click(EXPLORER);
      await ui.rightClick(README);
    },
    leave: escape,
  },
];
