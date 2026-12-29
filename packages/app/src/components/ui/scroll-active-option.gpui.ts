import type { ScrollView } from "react-native";
import { getScrollOffsetToRevealItem } from "./scroll-reveal";

/** The view inside `container` with the `nativeID` its row was given. */
function findById(container: Element, id: string): Element | null {
  for (const child of Array.from(container.children)) {
    const found = child.id === id ? child : findById(child, id);
    if (found) return found;
  }
  return null;
}

export function scrollActiveOptionIntoView(
  scrollRef: { current: unknown },
  optionId: string | undefined,
): void {
  const container = scrollRef.current as Element | null;
  const content = container?.children[0];
  const row = content && optionId ? findById(content, optionId) : null;
  if (!container || !content || !row) return;

  const viewport = container.getBoundingClientRect();
  const { top, height } = row.getBoundingClientRect();
  // `scrollTop` lags behind a scroll that has just happened; the rectangles do not.
  const contentTop = content.getBoundingClientRect().top;
  const offset = viewport.top - contentTop;
  const next = getScrollOffsetToRevealItem({
    currentOffset: offset,
    viewportHeight: viewport.height,
    itemTop: top - contentTop,
    itemHeight: height,
  });
  if (Math.abs(next - offset) < 1) return;
  (container as unknown as ScrollView).scrollTo({ y: next, animated: false });
}
