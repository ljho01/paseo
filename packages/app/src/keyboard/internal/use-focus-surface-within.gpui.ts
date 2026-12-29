import { useEffect, type RefObject } from "react";
import type { View } from "react-native";
import { getFocusedView, subscribeFocusedView } from "../focused-view.gpui";
import { focusSurfaces, type KeyboardFocusSurface } from "./focus-surfaces";

/** Declares `surface` while a control inside `ref` has focus, as the web reads it off the DOM. */
export function useKeyboardFocusSurfaceWithin(
  surface: KeyboardFocusSurface,
  ref: RefObject<View | null>,
): void {
  useEffect(() => {
    let release: (() => void) | null = null;
    const update = (view: View | null) => {
      const isInside = view !== null && ref.current?.contains(view) === true;
      if (isInside === (release !== null)) return;
      release?.();
      release = isInside ? focusSurfaces.declare(surface) : null;
    };
    update(getFocusedView());
    const unsubscribe = subscribeFocusedView(({ view }) => update(view));
    return () => {
      unsubscribe();
      release?.();
    };
  }, [ref, surface]);
}
