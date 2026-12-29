import { describe, expect, it } from "vitest";
import { createGpuiTextMeasurer, type NativeText } from "./text";

const TYPOGRAPHY = { family: "Code", size: 12, lineHeight: 18 };

/** A shaper that gives each code unit the width `widthOf` says, and counts what it is asked. */
function createShaper(widthOf: (character: string) => number) {
  const shaped: string[] = [];
  const width = (text: string) => [...text].reduce((sum, character) => sum + widthOf(character), 0);
  const native: NativeText = {
    measure: (text) => {
      shaped.push(text);
      return width(text);
    },
    measureEnds: (text, ends) => {
      shaped.push(text);
      return ends.map((end) => width(text.slice(0, end)));
    },
  };
  return { native, shaped };
}

const fixedWidth = (character: string) => (character > "~" ? 12 : 7);

describe("GPUI text measurement", () => {
  it("measures code in a fixed-pitch font without asking the shaper", () => {
    const { native, shaped } = createShaper(fixedWidth);
    const measurer = createGpuiTextMeasurer(native, TYPOGRAPHY);
    shaped.length = 0;

    expect(measurer.measure("const f = () => a !== b;")).toBe(24 * 7);
    expect(measurer.measureAdvances?.([..."a => b"])).toEqual([7, 14, 21, 28, 35, 42]);
    expect(measurer.measureWidth?.([..."a => b"])).toBe(42);
    expect(shaped).toEqual([]);
  });

  it("shapes a run with other text once, whatever its length in graphemes", () => {
    const { native, shaped } = createShaper(fixedWidth);
    const measurer = createGpuiTextMeasurer(native, TYPOGRAPHY);
    shaped.length = 0;

    expect(measurer.measureAdvances?.([..."a 한글 b"])).toEqual([7, 14, 26, 38, 45, 52]);
    expect(shaped).toEqual(["a 한글 b"]);
  });

  it("gives the offset behind each grapheme, not behind each code unit", () => {
    const { native } = createShaper(fixedWidth);
    const measurer = createGpuiTextMeasurer(native, TYPOGRAPHY);

    // The shaper above counts the joined emoji as five characters of 12.
    expect(measurer.measureAdvances?.(["👩‍👩‍👧", "a"])).toEqual([60, 67]);
  });

  it("measures each character of a proportional font by its own width", () => {
    const { native } = createShaper((character) => (character === "i" ? 3 : 8));
    const measurer = createGpuiTextMeasurer(native, TYPOGRAPHY);

    expect(measurer.measureAdvances?.([..."iwi"])).toEqual([3, 11, 14]);
    expect(measurer.measure("iwi")).toBe(14);
  });

  it("shapes possible ligatures as one piece when the font narrows them", () => {
    const { native, shaped } = createShaper(fixedWidth);
    const narrowed: NativeText = {
      ...native,
      measure: (text, family, size) =>
        native.measure(text, family, size) - (text.includes("=>") ? 2 : 0),
    };
    const measurer = createGpuiTextMeasurer(narrowed, TYPOGRAPHY);
    shaped.length = 0;

    measurer.measureAdvances?.([..."a => b"]);
    expect(shaped).toEqual(["a => b"]);
  });
});
