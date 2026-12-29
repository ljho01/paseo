import { createContext, useContext, type RefObject } from "react";
import type { ScrollView } from "react-native";

const DragScrollHostContext = createContext<RefObject<ScrollView | null> | null>(null);

/** Names the scroll view that a reorder drag below it scrolls when it reaches an edge. */
export const DragScrollHost = DragScrollHostContext.Provider;

export function useDragScrollHost(): RefObject<ScrollView | null> | null {
  return useContext(DragScrollHostContext);
}
