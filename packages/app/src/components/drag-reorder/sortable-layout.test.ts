import { describe, expect, it } from "vitest";
import { closestRow, edgeScrollSpeed, sortedOffset, type RowBox } from "./sortable-layout";

// Three rows of different heights with 4 px between them.
const boxes: RowBox[] = [
  { top: 0, height: 30 },
  { top: 34, height: 50 },
  { top: 88, height: 30 },
];

describe("closestRow", () => {
  it("changes rows once the active center passes the middle between two centers", () => {
    expect(closestRow(boxes, 0, 0)).toBe(0);
    expect(closestRow(boxes, 0, 21)).toBe(0);
    expect(closestRow(boxes, 0, 23)).toBe(1);
    expect(closestRow(boxes, 0, 500)).toBe(2);
    expect(closestRow(boxes, 2, -500)).toBe(0);
  });
});

describe("sortedOffset", () => {
  const offsets = (activeIndex: number, overIndex: number) =>
    boxes.map((_, index) => sortedOffset(boxes, index, activeIndex, overIndex));

  it("leaves every row in place while the active row is over its own place", () => {
    expect(offsets(1, 1)).toEqual([0, 0, 0]);
  });

  it("moves the rows between by the active row and the gap", () => {
    expect(offsets(0, 2)).toEqual([88, -34, -34]);
    expect(offsets(2, 0)).toEqual([34, 34, -88]);
  });
});

describe("edgeScrollSpeed", () => {
  const viewport = { top: 100, height: 500 };
  const both = { up: true, down: true };

  it("speeds up towards an end of the scroll view", () => {
    expect(edgeScrollSpeed(viewport, 350, both)).toBe(0);
    expect(edgeScrollSpeed(viewport, 150, both)).toBe(-1);
    expect(edgeScrollSpeed(viewport, 100, both)).toBe(-2);
    expect(edgeScrollSpeed(viewport, 575, both)).toBe(1.5);
  });

  it("waits until the pointer has moved towards that end", () => {
    expect(edgeScrollSpeed(viewport, 120, { up: false, down: true })).toBe(0);
    expect(edgeScrollSpeed(viewport, 590, { up: true, down: false })).toBe(0);
  });
});
