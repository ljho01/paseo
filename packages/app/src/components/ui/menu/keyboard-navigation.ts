import type { Ref } from "react";
import type { View } from "react-native";
import type { KeyboardInputEvent } from "@/keyboard";

/** Moves focus through the items of the menu surface that holds it. */
export function navigateMenuKeyboard(_event: KeyboardInputEvent): boolean {
  return false;
}

/** Focuses the first enabled item of a surface that has just been placed. */
export function focusFirstMenuItem(_surfaceNativeID: string): (() => void) | undefined {
  return undefined;
}

/** The ref of a menu item, where one is needed to find the items again. */
export function useMenuItemRef(_disabled: boolean): Ref<View> | undefined {
  return undefined;
}

/** The ref of a view that holds buttons beside the items, such as a row's, where Tab goes to them. */
export function useMenuControlsRef(): Ref<View> | undefined {
  return undefined;
}
