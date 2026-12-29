import { processColor } from "react-native";
import {
  diffFileChangeKind,
  directorySuffix,
  fileNameForPath,
  formatDiffCount,
} from "@/git/file-header-presentation";
// The package is not an npm workspace; the GPUI host autolinks it by path.
import type {
  DiffDrawing,
  DrawingCell,
  DrawingColors,
  DrawingFile,
  DrawingFragment,
  DrawingRow,
} from "../../../../../paseo-diff-view/src/drawing";
import { selectionRectangles } from "../hit-testing";
import { codeLineNumberTone, codeTextColor } from "../palette";
import { chunkEnd } from "../text-measurement";
import type {
  DiffCell,
  DiffDocumentModel,
  DiffFileSection,
  DiffFragment,
  DiffHeaderTypography,
  DiffPalette,
  DiffRow,
  DiffSelection,
  DiffTypography,
} from "../types";

/** Rectangles behind selected text, as the native view takes them. */
export interface DrawingHighlight {
  file: number;
  x: number;
  y: number;
  width: number;
  left: number;
  right: number;
}

const colorNumbers = new Map<string, number>();
/** The JSON of cells: scrolling keeps most of them, and a cell is replaced rather than changed. */
const cellJson = new WeakMap<DiffCell, { palette: DiffPalette; json: string }>();

/** The JSON of the `DiffDrawing` that shows the measured rows of `model` inside `window`. */
export function diffDrawingJson(input: {
  model: DiffDocumentModel;
  window: { top: number; height: number };
  palette: DiffPalette;
  typography: DiffTypography;
  headerTypography: DiffHeaderTypography;
  horizontalOffsets: ReadonlyMap<string, number>;
}): string {
  const { model, window, palette, typography } = input;
  const files = model.files.map((file) =>
    drawingFile(file, input.horizontalOffsets.get(file.path) ?? 0),
  );
  const rest: Omit<DiffDrawing, "rows"> = {
    width: model.viewportWidth,
    lineHeight: model.lineHeight,
    code: { family: typography.family, size: typography.size },
    header: input.headerTypography,
    colors: drawingColors(palette),
    files,
  };
  // The model keeps every row it ever measured.
  const rows = model.rows
    .filter(
      (row) =>
        row.top < window.top + window.height &&
        row.top + row.height > window.top &&
        isMeasured(row),
    )
    .map((row) => rowJson(row, palette));
  return `${JSON.stringify(rest).slice(0, -1)},"rows":[${rows.join(",")}]}`;
}

export function drawingHighlights(
  model: DiffDocumentModel,
  selection: DiffSelection | null,
): DrawingHighlight[] {
  if (!selection) return [];
  return selectionRectangles({ model, selection }).map((rectangle) => ({
    file: rectangle.fileIndex,
    x: rectangle.x,
    y: rectangle.y,
    width: rectangle.width,
    left: rectangle.clipX,
    right: rectangle.clipX + rectangle.clipWidth,
  }));
}

function isMeasured(row: DiffRow): boolean {
  if (row.kind === "status") return true;
  return row.cells.every((cell) => !cell || cell.fragments.length > 0);
}

function drawingFile(section: DiffFileSection, offset: number): DrawingFile {
  const { file } = section;
  return {
    path: file.path,
    name: fileNameForPath(file.path),
    // The web's text drops the space in front of it.
    directory: directorySuffix(file.path).trimStart(),
    additions: `+${formatDiffCount(file.additions)}`,
    deletions: `-${formatDiffCount(file.deletions)}`,
    change: diffFileChangeKind(file),
    top: section.top,
    bottom: section.bottom,
    headerHeight: section.headerHeight,
    collapsed: section.isCollapsed,
    gutterWidth: section.gutterWidth,
    contentWidth: section.contentWidth,
    offset,
  };
}

function rowJson(row: DiffRow, palette: DiffPalette): string {
  const frame: Omit<DrawingRow, "cells"> = {
    file: row.fileIndex,
    top: row.top,
    height: row.height,
    reviewHeight: row.kind === "line" ? row.reviewHeight : 0,
    status: row.kind === "status" ? row.label : undefined,
  };
  const cells =
    row.kind === "line" ? row.cells.map((cell) => (cell ? jsonOfCell(cell, palette) : "null")) : [];
  return `${JSON.stringify(frame).slice(0, -1)},"cells":[${cells.join(",")}]}`;
}

function jsonOfCell(cell: DiffCell, palette: DiffPalette): string {
  const written = cellJson.get(cell);
  if (written?.palette === palette) return written.json;
  const json = JSON.stringify(drawingCell(cell, palette));
  cellJson.set(cell, { palette, json });
  return json;
}

function drawingCell(cell: DiffCell, palette: DiffPalette): DrawingCell {
  return {
    background: colorNumber(cellBackground(cell, palette)),
    number: cell.lineNumber === null ? undefined : String(cell.lineNumber),
    numberColor: colorNumber(palette[codeLineNumberTone(cell)]),
    fragments: cell.fragments.map((fragment) => drawingFragment(cell, fragment, palette)),
  };
}

function cellBackground(cell: DiffCell, palette: DiffPalette): string {
  if (cell.type === "add") return palette.additionBackground;
  if (cell.type === "remove") return palette.deletionBackground;
  if (cell.type === "header") return palette.headerSurface;
  return palette.surface;
}

function drawingFragment(
  cell: DiffCell,
  fragment: DiffFragment,
  palette: DiffPalette,
): DrawingFragment {
  const colors: number[] = [];
  const untokenized = colorNumber(codeTextColor(cell, palette));
  let token = 0;
  for (const grapheme of fragment.graphemes) {
    while ((cell.tokens[token]?.end ?? Infinity) <= grapheme.start) token += 1;
    const run = cell.tokens[token];
    const color = run && run.start <= grapheme.start ? colorNumber(run.color) : untokenized;
    if (colors.at(-1) === color) colors[colors.length - 2]! += grapheme.text.length;
    else colors.push(grapheme.text.length, color);
  }
  return { text: fragment.text, colors, seams: fragmentSeams(fragment) };
}

/** Where the text was cut to measure it. */
function fragmentSeams({ graphemes }: DiffFragment): number[] | undefined {
  const texts = graphemes.map((grapheme) => grapheme.text);
  const seams: number[] = [];
  let [index, offset, x] = [0, 0, 0];
  for (let end = chunkEnd(texts, 0); end < graphemes.length; end = chunkEnd(texts, end)) {
    for (; index < end; index += 1) {
      offset += graphemes[index]!.text.length;
      x += graphemes[index]!.width;
    }
    seams.push(offset, x);
  }
  return seams.length > 0 ? seams : undefined;
}

function drawingColors(palette: DiffPalette): DrawingColors {
  return {
    surface: colorNumber(palette.surface),
    headerSurface: colorNumber(palette.headerSurface),
    headerActiveSurface: colorNumber(palette.headerActiveSurface),
    headerBorder: colorNumber(palette.headerBorder),
    border: colorNumber(palette.border),
    foreground: colorNumber(palette.foreground),
    foregroundMuted: colorNumber(palette.foregroundMuted),
    added: colorNumber(palette.statusSuccess),
    deleted: colorNumber(palette.statusDanger),
    modified: colorNumber(palette.statusWarning),
    selection: colorNumber(palette.selection),
  };
}

/** A color as 0xAARRGGBB. */
function colorNumber(color: string): number {
  let number = colorNumbers.get(color);
  if (number === undefined) {
    const processed = processColor(color);
    number = typeof processed === "number" ? processed >>> 0 : 0;
    colorNumbers.set(color, number);
  }
  return number;
}
