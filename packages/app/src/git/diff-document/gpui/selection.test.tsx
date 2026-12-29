// @vitest-environment jsdom
import type { ParsedDiffFile } from "@getpaseo/protocol/messages";
import { act, cleanup, renderHook } from "@testing-library/react";
import * as Clipboard from "expo-clipboard";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { createStore } from "zustand/vanilla";
import { ToastApiProvider } from "@/contexts/toast-context";
import { i18n } from "@/i18n/i18next";
import { SILENT_TOASTS } from "../gpui-surface-fixtures";
import { hitTestDiffDocument } from "../hit-testing";
import { buildDiffDocumentModel } from "../model";
import { createTestDiffModelInput } from "../testing";
import { useDiffSelection, type DiffMarks } from "./selection";

const COLUMN_WIDTH = 10;
const FILE: ParsedDiffFile = {
  path: "src/greeting.ts",
  isNew: false,
  isDeleted: false,
  additions: 1,
  deletions: 1,
  hunks: [
    {
      oldStart: 1,
      oldCount: 3,
      newStart: 1,
      newCount: 3,
      lines: [
        { type: "header", content: "@@ -1,3 +1,3 @@" },
        { type: "context", content: "const name = who();" },
        { type: "remove", content: "hello(name);" },
        { type: "add", content: "goodbye(name);" },
        { type: "context", content: "done();" },
      ],
    },
  ],
};

beforeEach(async () => {
  await i18n.changeLanguage("en");
  await Clipboard.setStringAsync("");
});

afterEach(cleanup);

function Toasts({ children }: { children: ReactNode }) {
  return <ToastApiProvider api={SILENT_TOASTS}>{children}</ToastApiProvider>;
}

function openDiff(layout: "unified" | "split" = "unified") {
  const model = buildDiffDocumentModel(
    createTestDiffModelInput([FILE], { measure: (text) => text.length * COLUMN_WIDTH }, { layout }),
  );
  const marks = createStore<DiffMarks>(() => ({
    selection: null,
    hasSelectedText: false,
    activePath: null,
  }));
  const { result } = renderHook(() => useDiffSelection({ modelRef: { current: model }, marks }), {
    wrapper: Toasts,
  });

  /** The point `column` characters into a line, on the side that has it last. */
  const pointOn = (text: string, column: number) => {
    const row = model.rows.find(
      (candidate) =>
        candidate.kind === "line" && candidate.cells.some((cell) => cell?.content === text),
    );
    if (row?.kind !== "line") throw new Error(`No line ${text}`);
    const side = row.cells.findLastIndex((cell) => cell?.content === text);
    const left = (side * model.viewportWidth) / row.cells.length;
    return {
      x: left + model.files[0]!.gutterWidth + 8 + column * COLUMN_WIDTH,
      y: row.top + 9,
    };
  };
  const hitAt = ({ x, y }: { x: number; y: number }) =>
    hitTestDiffDocument({ model, x, documentY: y, horizontalOffset: 0 });
  type Place = [text: string, column: number];

  const drag = (from: Place, to: Place, clickCount = 1) => {
    const [start, end] = [pointOn(...from), pointOn(...to)];
    act(() => result.current.press(hitAt(start), start, clickCount));
    act(() => result.current.move(hitAt(end), end));
    act(() => result.current.release(end));
  };
  const click = (place: Place, clickCount = 1) => {
    const point = pointOn(...place);
    act(() => result.current.press(hitAt(point), point, clickCount));
    act(() => result.current.release(point));
  };
  const openMenuOn = (...place: Place) => {
    const hit = hitAt(pointOn(...place));
    act(() => result.current.prepareMenu(hit?.kind === "cell" ? hit : null));
  };
  const run = async (command: string) => {
    await act(async () => result.current.runCommand(command));
  };
  const copied = async () => {
    await run("copy");
    return Clipboard.getStringAsync();
  };
  return {
    drag,
    click,
    openMenuOn,
    run,
    copied,
    menu: () => result.current.menu,
    hasSelectedText: () => marks.getState().hasSelectedText,
  };
}

describe("selecting diff source with the mouse", () => {
  it("copies what a drag across lines covers", async () => {
    const diff = openDiff();
    diff.drag(["hello(name);", 5], ["done();", 4]);

    expect(await diff.copied()).toBe("(name);\ngoodbye(name);\ndone");
  });

  it("selects words with a double click and keeps to words while dragging", async () => {
    const diff = openDiff();
    diff.click(["const name = who();", 7], 2);
    expect(await diff.copied()).toBe("name");

    diff.drag(["const name = who();", 7], ["const name = who();", 14], 2);
    expect(await diff.copied()).toBe("name = who");
  });

  it("selects lines with a triple click and keeps to lines while dragging", async () => {
    const diff = openDiff();
    diff.click(["hello(name);", 3], 3);
    expect(await diff.copied()).toBe("hello(name);");

    diff.drag(["hello(name);", 3], ["goodbye(name);", 1], 3);
    expect(await diff.copied()).toBe("hello(name);\ngoodbye(name);");
  });

  it("gives up the selection on a click, and starts a new one with a drag", async () => {
    const diff = openDiff();
    diff.click(["hello(name);", 3], 3);
    diff.click(["done();", 2]);
    expect(diff.hasSelectedText()).toBe(false);

    diff.click(["hello(name);", 3], 3);
    diff.drag(["done();", 0], ["done();", 4]);
    expect(await diff.copied()).toBe("done");
  });

  it("stays on the side of a split diff that it started on", async () => {
    const diff = openDiff("split");
    diff.drag(["goodbye(name);", 0], ["done();", 6]);

    expect(await diff.copied()).toBe("goodbye(name);\ndone()");
  });
});

describe("selecting diff source with the keyboard", () => {
  it("selects everything, and gives it up on Escape", async () => {
    const diff = openDiff();
    await diff.run("selectAll");
    expect(await diff.copied()).toContain("hello(name);\ngoodbye(name);\ndone();");

    await diff.run("clearSelection");
    expect(diff.hasSelectedText()).toBe(false);
  });
});

describe("the context menu over diff source", () => {
  it("copies the line it opened on, and nothing else without a selection", async () => {
    const diff = openDiff();
    diff.openMenuOn("goodbye(name);", 2);
    expect(diff.menu()).toMatchObject({ canCopy: false, canCopyLine: true });

    await act(async () => diff.menu().onCopyLine());
    expect(await Clipboard.getStringAsync()).toBe("goodbye(name);");
  });

  it("offers Copy for a selection made anywhere", async () => {
    const diff = openDiff();
    diff.click(["hello(name);", 3], 3);
    diff.openMenuOn("done();", 2);
    expect(diff.menu().canCopy).toBe(true);

    await act(async () => diff.menu().onCopy());
    expect(await Clipboard.getStringAsync()).toBe("hello(name);");
  });

  it("is about no line after it closed", () => {
    const diff = openDiff();
    diff.openMenuOn("done();", 2);
    act(() => diff.menu().onClose());

    expect(diff.menu().canCopyLine).toBe(false);
  });
});
