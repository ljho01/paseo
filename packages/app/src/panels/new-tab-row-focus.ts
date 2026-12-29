import type { PressableProps, View } from "react-native";
import type { RefObject } from "react";
import type { NewTabRowFocus, NewTabRowFocusInput } from "./new-tab-row-focus.types";

const NO_ROW_FOCUS: NewTabRowFocus = { containerProps: {}, registerRow: null };
const ROW_PROPS = { tabIndex: -1 } as const;

/** Moves focus over the panel's rows with the arrow keys. The web panel reads its own DOM. */
export function useNewTabRowFocus(_input: NewTabRowFocusInput): NewTabRowFocus {
  return NO_ROW_FOCUS;
}

export function useNewTabRowProps(): Pick<PressableProps, "focusable" | "tabIndex"> & {
  ref?: RefObject<View | null>;
} {
  return ROW_PROPS;
}
