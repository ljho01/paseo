/** Where a row lies in its list, before anything moved. */
export interface RowBox {
  top: number;
  height: number;
}

const bottom = (box: RowBox) => box.top + box.height;
const center = (box: RowBox) => box.top + box.height / 2;

/** The row whose center is closest to the center of the active row, moved by `offset`. */
export function closestRow(boxes: readonly RowBox[], activeIndex: number, offset: number): number {
  const target = center(boxes[activeIndex]) + offset;
  let closest = activeIndex;
  let distance = Infinity;
  boxes.forEach((box, index) => {
    const next = Math.abs(center(box) - target);
    if (next < distance) {
      closest = index;
      distance = next;
    }
  });
  return closest;
}

function gapBeside(boxes: readonly RowBox[], index: number, activeIndex: number): number {
  const above = boxes[index - 1];
  const below = boxes[index + 1];
  const gapAbove = above ? boxes[index].top - bottom(above) : undefined;
  const gapBelow = below ? below.top - bottom(boxes[index]) : undefined;
  return (activeIndex < index ? (gapAbove ?? gapBelow) : (gapBelow ?? gapAbove)) ?? 0;
}

/**
 * How far a row is from its own place while the active row is over `overIndex`: the rows between
 * make room, and the active row itself goes to the place it would take. A row can grow when it
 * lifts: `activeHeight` is its height now.
 */
export function sortedOffset(
  boxes: readonly RowBox[],
  index: number,
  activeIndex: number,
  overIndex: number,
  activeHeight = boxes[activeIndex].height,
): number {
  const active = boxes[activeIndex];
  if (index === activeIndex) {
    const over = boxes[overIndex];
    return activeIndex < overIndex ? bottom(over) - bottom(active) : over.top - active.top;
  }
  if (index > activeIndex && index <= overIndex) {
    return -activeHeight - gapBeside(boxes, index, activeIndex);
  }
  if (index < activeIndex && index >= overIndex) {
    return activeHeight + gapBeside(boxes, index, activeIndex);
  }
  return 0;
}

/** The part of a scroll view's height, at each end, where a drag scrolls it. */
const EDGE_FRACTION = 0.2;
/** Pixels a millisecond at the very edge. */
const EDGE_SPEED = 2;

/**
 * Pixels a millisecond a drag at `pointer` scrolls by, up when negative. It scrolls only towards
 * an end the pointer has moved to since the drag began.
 */
export function edgeScrollSpeed(
  viewport: RowBox,
  pointer: number,
  moved: { up: boolean; down: boolean },
): number {
  const edge = viewport.height * EDGE_FRACTION;
  if (edge <= 0) return 0;
  const intoTop = viewport.top + edge - pointer;
  if (intoTop >= 0) return moved.up ? -EDGE_SPEED * (intoTop / edge) : 0;
  const intoBottom = pointer - (bottom(viewport) - edge);
  if (intoBottom >= 0) return moved.down ? EDGE_SPEED * (intoBottom / edge) : 0;
  return 0;
}
