import { existsSync } from "node:fs";
import path from "node:path";

// The diff of the changes that daemon.mjs and seed-changes.mjs leave uncommitted.
// Its lines are painted, so they are reached by their place in the surface.
const SURFACE = "git-diff-canvas-root";
/** `fmt.Println("starting", s.Name, i)` in server/main.go, below docs/guide.md. */
const LINE = { x: 180, y: 341 };
const ADD_COMMENT = { x: 27, y: LINE.y };
/** The button at the right end of the first comment on that line. */
const DELETE_COMMENT = { x: 522, y: LINE.y + 40 };

export default (state) => {
  if (!existsSync(path.join(state.cwd, "src/renamed.ts"))) {
    console.warn("No diff scenes: run seed-changes.mjs for this fixture first.");
    return [];
  }
  const open = async (ui, file = 1) => {
    await ui.click("workspace-explorer-toggle");
    await ui.click(`diff-tree-file-${file}-toggle`);
    await ui.wait(1_000);
  };
  const close = (ui) => ui.click("workspace-explorer-toggle");
  const diff = (name, act, undo) => ({
    name,
    run: async (ui) => {
      await open(ui);
      await act?.(ui);
    },
    leave: async (ui) => {
      await undo?.(ui);
      await close(ui);
    },
  });
  const comment = async (ui) => {
    await ui.hover(SURFACE, LINE);
    await ui.click(SURFACE, ADD_COMMENT);
    await ui.type("inline-review-editor-input", "Name this limit.");
  };
  // Layout and wrapping are saved, so each scene that changes one changes it back.
  const splits = (ui) => ui.click("changes-toggle-layout");
  const wraps = (ui) => ui.click("changes-toggle-wrap-lines");
  const both = async (ui) => {
    await splits(ui);
    await wraps(ui);
  };
  return [
    diff("diff-unified"),
    diff("diff-split", splits, splits),
    diff("diff-wrapped", wraps, wraps),
    diff("diff-split-wrapped", both, both),
    diff("diff-comment-editor", comment, (ui) => ui.press("Escape")),
    diff(
      "diff-comment",
      async (ui) => {
        await comment(ui);
        await ui.press("Meta+Enter");
      },
      (ui) => ui.click(SURFACE, DELETE_COMMENT),
    ),
    diff(
      "diff-selection",
      (ui) => ui.drag(SURFACE, { x: 90, y: 269 }, LINE),
      (ui) => ui.press("Escape"),
    ),
    diff(
      "diff-menu",
      (ui) => ui.rightClick(SURFACE, LINE),
      (ui) => ui.press("Escape"),
    ),
    { ...diff("diff-hover", (ui) => ui.hover(SURFACE, LINE)), keepsPointer: true },
    diff("diff-scrolled", (ui) => ui.scroll("git-diff-scroll", 0, 300)),
    // src/handlers.ts has long lines and fills the surface, whose middle gets the wheel.
    {
      name: "diff-sideways",
      run: async (ui) => {
        await open(ui, 4);
        await ui.scroll("git-diff-scroll", 200, 0);
      },
      leave: close,
    },
    diff(
      "diff-collapsed",
      (ui) => ui.click("changes-toggle-collapse-all"),
      (ui) => ui.click("changes-toggle-collapse-all"),
    ),
  ];
};
