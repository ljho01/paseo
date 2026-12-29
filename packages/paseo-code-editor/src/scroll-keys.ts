/** What a browser does with keys that nothing else wants in text that cannot be edited. */
import { PixelRatio } from "react-native";
import type { KeyPress } from "./keys";

const LINE = 40;
const PAGE = 0.875;
/** In pixels of the display. */
const PAGE_OVERLAP = 40;

/** What the view would not send otherwise, as nothing has a command for it. */
export const SCROLL_KEYS = [
  "Space",
  "Shift-Space",
  "Alt-ArrowUp",
  "Alt-ArrowDown",
  "Meta-ArrowUp",
  "Meta-ArrowDown",
];

export function scrollKey(
  press: KeyPress,
  { clientHeight, scrollHeight }: Pick<HTMLElement, "clientHeight" | "scrollHeight">,
  scrollBy: (x: number, y: number) => void,
): void {
  if (press.ctrlKey || (press.shiftKey && press.key !== " ")) return;
  const page = Math.max(clientHeight * PAGE, clientHeight - PAGE_OVERLAP / PixelRatio.get());
  let by: Record<string, [x: number, y: number] | undefined>;
  if (press.metaKey) by = { ArrowUp: [0, -scrollHeight], ArrowDown: [0, scrollHeight] };
  else if (press.altKey) by = { ArrowUp: [0, -page], ArrowDown: [0, page] };
  else {
    by = {
      ArrowUp: [0, -LINE],
      ArrowDown: [0, LINE],
      ArrowLeft: [-LINE, 0],
      ArrowRight: [LINE, 0],
      PageUp: [0, -page],
      PageDown: [0, page],
      " ": [0, press.shiftKey ? -page : page],
      Home: [0, -scrollHeight],
      End: [0, scrollHeight],
    };
  }
  const [x, y] = by[press.key] ?? [0, 0];
  if (x || y) scrollBy(x, y);
}
