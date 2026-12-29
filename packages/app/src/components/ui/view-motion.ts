import type { View } from "react-native";

/**
 * Calls `onMoved` when `view` has moved in the window, by a scroll or otherwise. Only the GPUI
 * renderer needs it: the web hears about a scroll anywhere in the document.
 */
export function watchViewMotion(_view: View, _onMoved: () => void): () => void {
  return () => {};
}

/** Whether a scroll view around `view` has scrolled it out of sight. */
export function isScrolledOutOfView(_view: View): boolean {
  return false;
}
