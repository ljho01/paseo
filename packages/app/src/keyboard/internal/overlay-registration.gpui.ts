import { useCallback, useLayoutEffect, useRef } from "react";
import type { View } from "react-native";
import {
  canTakeFocus,
  focusRoot,
  focusView,
  getFocusedView,
  getInputCount,
  registerFocusContainer,
  subscribeFocusedView,
} from "../focused-view.gpui";
import type { ResolvedOverlayRegistration } from "./overlay-contract";
import { overlays, type OverlayEntry } from "./overlays";

/**
 * Registers an overlay for keys, and gives focus back when it closes.
 *
 * The renderer does the rest of a modal's focus: it moves focus to the first control when the
 * modal appears and keeps Tab inside. Focus is given back here because an overlay is closed before
 * it is gone: a dialog still fades out.
 */
export function useOverlayKeys(input: ResolvedOverlayRegistration) {
  const { active, manageFocus, initialFocus, restoreFocusRef } = input;
  const current = useRef(input);
  current.current = input;
  const scopeRef = useRef<View | null>(null);
  const openerRef = useRef<{ focused: View | null; restore: unknown } | null>(null);
  const wasActiveRef = useRef(false);
  if (active !== wasActiveRef.current) {
    wasActiveRef.current = active;
    // Read while rendering: a control in the overlay that focuses itself does so in the commit.
    const focused = getFocusedView();
    openerRef.current = active ? { focused, restore: restoreFocusRef?.current ?? focused } : null;
  }

  useLayoutEffect(() => {
    if (!active) return;
    const entry: OverlayEntry = {
      manageFocus,
      getLayer: () => current.current.layer,
      getKeys: () => current.current.keys,
      onKeyDown: (event) => current.current.onKeyDown(event),
    };
    const unregister = overlays.register(entry);
    if (!manageFocus) return unregister;

    const opener = openerRef.current;
    if (initialFocus === "container") scopeRef.current?.focus();
    // The scope is unmounted by the time some overlays close, so what it holds is noted before.
    let focusedInside: View | null = null;
    let inputWhileInside = 0;
    const unsubscribe = subscribeFocusedView(({ view }) => {
      if (!view) return;
      if (scopeRef.current?.contains(view)) {
        focusedInside = view;
        inputWhileInside = getInputCount();
      } else if (inputWhileInside === getInputCount() && overlays.getTop() === entry) {
        // No key or press moved it: a screen below that finished loading focused itself.
        if (canTakeFocus(focusedInside)) focusView(focusedInside);
      }
    });
    return () => {
      unsubscribe();
      unregister();
      const focused = getFocusedView();
      const movedElsewhere =
        focused !== null && focused !== focusedInside && focused !== opener?.focused;
      if (movedElsewhere) return;
      if (canTakeFocus(opener?.restore)) opener.restore.focus();
      else focusRoot();
    };
  }, [active, initialFocus, manageFocus]);

  const releaseRef = useRef<(() => void) | null>(null);
  return useCallback((node: unknown) => {
    releaseRef.current?.();
    const scope = node as View | null;
    scopeRef.current = scope;
    releaseRef.current = scope && registerFocusContainer(scope);
  }, []);
}
