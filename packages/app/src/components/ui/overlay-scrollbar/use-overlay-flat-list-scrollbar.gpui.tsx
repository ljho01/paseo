import type { RefObject } from "react";
import type { FlatList } from "react-native";
import type { OverlayFlatListScrollbar } from "./use-overlay-flat-list-scrollbar";

const ignore = () => {};

/** GPUI draws the thumb itself, in the look `ControlStyle` gives every scrollbar. */
export function useOverlayFlatListScrollbar<ItemT>(
  _listRef: RefObject<FlatList<ItemT> | null>,
  { enabled }: { enabled: boolean },
): OverlayFlatListScrollbar {
  return {
    enabled: false,
    persistent: enabled,
    onContentSizeChange: ignore,
    onLayout: ignore,
    onScroll: ignore,
    overlay: null,
  };
}
