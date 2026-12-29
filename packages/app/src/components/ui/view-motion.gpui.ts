import type { View } from "react-native";

const POLL_MS = 50;

/**
 * A scroll event reaches only its own scroll view, and a sidebar that slides sends none, so the
 * view's place is read again and again. Only what floats beside a view watches it, while open.
 */
export function watchViewMotion(view: View, onMoved: () => void): () => void {
  let last = (view as unknown as Element).getBoundingClientRect();
  const timer = setInterval(() => {
    const next = (view as unknown as Element).getBoundingClientRect();
    if (Math.abs(next.x - last.x) < 1 && Math.abs(next.y - last.y) < 1) return;
    last = next;
    onMoved();
  }, POLL_MS);
  return () => clearInterval(timer);
}

/** Whether a scroll view around `view` has scrolled it out of sight. */
export function isScrolledOutOfView(view: View): boolean {
  const element = view as unknown as Element;
  const rect = element.getBoundingClientRect();
  for (let around = element.parentElement; around; around = around.parentElement) {
    if (!around.tagName.endsWith("ScrollView")) continue;
    const shown = around.getBoundingClientRect();
    if (
      rect.right <= shown.left ||
      rect.left >= shown.right ||
      rect.bottom <= shown.top ||
      rect.top >= shown.bottom
    ) {
      return true;
    }
  }
  return false;
}
