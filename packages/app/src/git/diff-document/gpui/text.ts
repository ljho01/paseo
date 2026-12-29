import {
  createAdditiveAdvances,
  createChunkedAdvanceMeasurer,
  createChunkedWidthMeasurer,
  requiresShaping,
} from "../text-measurement";
import type { DiffTypography, TextMeasurer } from "../types";

/** The renderer's shaper. Each call shapes `text` as one piece and blocks until it is measured. */
export interface NativeText {
  measure(text: string, family: string, size: number): number;
  measureEnds(text: string, ends: number[], family: string, size: number): number[];
}

const NOT_ASCII = /[^\x20-\x7e\t]/;
const PRINTABLE_ASCII = Array.from({ length: 95 }, (_, index) => String.fromCharCode(32 + index));
const LIGATURES = ["===", "!==", "=>", "<=", ">=", "->", "::", "++", "--"];

export function createGpuiTextMeasurer(
  native: NativeText,
  { family, size }: DiffTypography,
): TextMeasurer {
  const shapedWidth = (text: string) => native.measure(text, family, size);
  const columnWidth = fixedColumnWidth(shapedWidth);
  // In a font with fixed columns, only text outside ASCII has a width that has to be looked up.
  // That spares a call to the shaper for almost every line of code.
  const needsShaper =
    columnWidth === null ? requiresShaping : (text: string) => NOT_ASCII.test(text);
  const measure = (text: string) =>
    columnWidth === null || needsShaper(text) ? shapedWidth(text) : text.length * columnWidth;
  return {
    measure,
    measureAdvances: createChunkedAdvanceMeasurer({
      requiresShaping: needsShaper,
      measureAdditive: createAdditiveAdvances(measure),
      measureShaped: (graphemes) => {
        let end = 0;
        const ends = graphemes.map((grapheme) => (end += grapheme.length));
        return native.measureEnds(graphemes.join(""), ends, family, size);
      },
    }),
    measureWidth: createChunkedWidthMeasurer((graphemes) => measure(graphemes.join(""))),
  };
}

/** The width of a column, if every ASCII character takes one and ligatures keep to theirs. */
function fixedColumnWidth(measure: (text: string) => number): number | null {
  const width = measure("M");
  const isFixed = [...PRINTABLE_ASCII, ...LIGATURES].every(
    (text) => Math.abs(measure(text) - text.length * width) < 0.01,
  );
  return isFixed ? width : null;
}
