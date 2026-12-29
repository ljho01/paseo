import type { ParsedDiffFile } from "@getpaseo/protocol/messages";
import { describe, expect, it } from "vitest";
import type { DiffDrawing } from "../../../../../paseo-diff-view/src/drawing";
import { buildDiffDocumentModel } from "../model";
import { createTestDiffFile, createTestDiffModelInput, testDiffPalette } from "../testing";
import type { BuildDiffDocumentModelInput, TextMeasurer } from "../types";
import { diffDrawingJson, drawingHighlights } from "./drawing";

const TYPOGRAPHY = { family: "monospace", size: 12, lineHeight: 18 };
const HEADER_TYPOGRAPHY = { family: "sans-serif", size: 14, statSize: 12 };
const measureText: TextMeasurer = { measure: (text) => text.length * 10 };

const GREETING_FILE: ParsedDiffFile = {
  path: "src/greeting.ts",
  isNew: false,
  isDeleted: false,
  additions: 1,
  deletions: 1,
  hunks: [
    {
      oldStart: 10,
      oldCount: 2,
      newStart: 10,
      newCount: 2,
      lines: [
        { type: "header", content: "@@ -10,2 +10,2 @@ export function greet()" },
        { type: "context", content: "const greeting = prefix;" },
        { type: "remove", content: 'return "hello";' },
        {
          type: "add",
          content: "return `hi`;",
          tokens: [
            { text: "return", style: "keyword" },
            { text: " `hi`;", style: null },
          ],
        },
      ],
    },
  ],
};

function build(files: ParsedDiffFile[], overrides: Partial<BuildDiffDocumentModelInput> = {}) {
  return buildDiffDocumentModel(createTestDiffModelInput(files, measureText, overrides));
}

function draw(
  files: ParsedDiffFile[],
  overrides: Partial<BuildDiffDocumentModelInput> = {},
  horizontalOffsets: ReadonlyMap<string, number> = new Map(),
  window = { top: 0, height: Infinity },
): DiffDrawing {
  return JSON.parse(
    diffDrawingJson({
      model: build(files, overrides),
      window,
      palette: testDiffPalette,
      typography: TYPOGRAPHY,
      headerTypography: HEADER_TYPOGRAPHY,
      horizontalOffsets,
    }),
  );
}

/** The text of each row, one string per side. */
function rowTexts(drawing: DiffDrawing): (string | null)[][] {
  return drawing.rows.map((row) =>
    row.cells.map((cell) => cell && cell.fragments.map((fragment) => fragment.text).join("")),
  );
}

const [WHITE, GREEN, RED, GRAY, PURPLE] = [
  0xffffffff, 0xff008000, 0xffff0000, 0xffaaaaaa, 0xff800080,
];

describe("GPUI diff drawing", () => {
  it("has hunk headers and added, removed and context lines with their line numbers", () => {
    const drawing = draw([GREETING_FILE]);

    expect(rowTexts(drawing)).toEqual([
      ["@@ -10,2 +10,2 @@ export function greet()"],
      ["const greeting = prefix;"],
      ['return "hello";'],
      ["return `hi`;"],
    ]);
    // Context line 10 on both sides, removed old line 11, added new line 11.
    expect(drawing.rows.map((row) => row.cells[0]?.number)).toEqual([undefined, "10", "11", "11"]);
    expect(drawing.rows.map((row) => row.cells[0]?.numberColor)).toEqual([GRAY, GRAY, RED, GREEN]);
  });

  it("gives each kind of line its background", () => {
    const drawing = draw([GREETING_FILE]);

    expect(drawing.rows.map((row) => row.cells[0]?.background)).toEqual([
      0xff111111, 0xff000000, 0xff110000, 0xff001100,
    ]);
  });

  it("colors runs of text by their syntax and the rest in the foreground", () => {
    const added = draw([GREETING_FILE]).rows.at(-1)?.cells[0];

    expect(added?.fragments).toEqual([{ text: "return `hi`;", colors: [6, PURPLE, 6, WHITE] }]);
  });

  it("pairs removed and added lines side by side", () => {
    const drawing = draw([GREETING_FILE], { layout: "split" });

    expect(rowTexts(drawing).at(-1)).toEqual(['return "hello";', "return `hi`;"]);
    expect(drawing.rows.at(-1)?.cells.map((cell) => cell?.number)).toEqual(["11", "11"]);
  });

  it("leaves a side without a line empty", () => {
    const file = structuredClone(GREETING_FILE);
    file.hunks[0]!.lines.push({ type: "add", content: "// done" });

    expect(rowTexts(draw([file], { layout: "split" })).at(-1)).toEqual([null, "// done"]);
  });

  it("breaks a wrapped line into the lines the model measured", () => {
    const drawing = draw([createTestDiffFile()], { wrapLines: true, viewportWidth: 150 });

    const fragments = drawing.rows[0]?.cells[0]?.fragments ?? [];
    expect(fragments.length).toBeGreaterThan(1);
    expect(fragments.map((fragment) => fragment.text).join("")).toBe("const answer = 42;");
  });

  it("counts colors in the UTF-16 units of the text it sends", () => {
    const line = "a👩‍💻b";
    const file = createTestDiffFile();
    file.hunks[0]!.lines = [
      {
        type: "add",
        content: line,
        tokens: [
          { text: "a👩‍💻", style: "keyword" },
          { text: "b", style: null },
        ],
      },
    ];

    const [fragment] = draw([file]).rows[0]?.cells[0]?.fragments ?? [];
    expect(fragment).toEqual({ text: line, colors: [line.length - 1, PURPLE, 1, WHITE] });
  });

  it("marks where a long line was cut to measure it, and the offset there", () => {
    const file = createTestDiffFile();
    file.hunks[0]!.lines = [{ type: "add", content: "x".repeat(150) }];

    const [fragment] = draw([file]).rows[0]?.cells[0]?.fragments ?? [];
    expect(fragment?.seams).toEqual([64, 640, 128, 1280]);
  });

  it("describes the headers, and keeps the body of a collapsed file out", () => {
    const drawing = draw([GREETING_FILE, createTestDiffFile()], {
      collapsedFilePaths: new Set(["src/greeting.ts"]),
    });

    expect(drawing.files[0]).toMatchObject({
      name: "greeting.ts",
      directory: "src",
      additions: "+1",
      deletions: "-1",
      collapsed: true,
    });
    expect(drawing.files[1]).toMatchObject({ name: "a.ts", collapsed: false });
    expect(rowTexts(drawing)).toEqual([["const answer = 42;"]]);
  });

  it("explains files whose diff is not shown", () => {
    const drawing = draw([{ ...GREETING_FILE, hunks: [], status: "binary" }]);

    expect(drawing.rows).toMatchObject([{ status: "Binary", cells: [] }]);
  });

  it("sends the sideways offset of each file", () => {
    const drawing = draw([GREETING_FILE], {}, new Map([["src/greeting.ts", 42]]));

    expect(drawing.files[0]?.offset).toBe(42);
  });

  it("leaves out rows that are not measured yet", () => {
    const file = createTestDiffFile();
    file.hunks[0]!.lines = Array.from({ length: 1000 }, () => ({ type: "add", content: "x" }));
    const drawing = draw([file], { materializationWindow: { top: 0, height: 360 } });

    expect(drawing.rows.at(-1)?.top).toBeGreaterThanOrEqual(360 - 18);
    expect(drawing.rows.length).toBeLessThan(100);
    expect(drawing.files[0]?.bottom).toBeGreaterThan(1000 * 18);
  });

  it("leaves out measured rows outside of the window", () => {
    const file = createTestDiffFile();
    file.hunks[0]!.lines = Array.from({ length: 100 }, () => ({ type: "add", content: "x" }));
    const { rows } = draw([file], {}, new Map(), { top: 900, height: 180 });

    expect(rows[0]?.top).toBeGreaterThan(900 - 18);
    expect(rows.at(-1)?.top).toBeLessThan(900 + 180);
    expect(rows.length).toBeGreaterThanOrEqual(10);
  });

  it("clips the selection to the column beside the gutter", () => {
    const model = build([createTestDiffFile()]);
    const position = { fileIndex: 0, rowIndex: 0, cellIndex: 0, side: "new" as const };
    const [highlight] = drawingHighlights(model, {
      anchor: { ...position, sourceOffset: 0 },
      focus: { ...position, sourceOffset: 5 },
    });

    expect(highlight).toMatchObject({ file: 0, width: 50, left: highlight?.x, right: 800 });
    expect(highlight?.x).toBeGreaterThan(model.files[0]?.gutterWidth ?? Infinity);
    expect(drawingHighlights(model, null)).toEqual([]);
  });
});
