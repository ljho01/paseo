import { useEffect, useRef } from "react";
import { hasFocusedTextInput, useOverlayRegistration } from "@/keyboard";

/**
 * Enter on the archived workspace screen, with the web's rules: whatever opened the screen usually
 * still has focus and Enter is not meant for it, until Tab moves focus to a control here.
 */
export function useEnterToUnarchive(input: { active: boolean; onUnarchive: () => void }): void {
  const tabbed = useRef(false);
  useEffect(() => {
    tabbed.current = false;
  }, [input.active]);

  useOverlayRegistration({
    active: input.active,
    layer: 0,
    keys: ["Enter"],
    manageFocus: false,
    onKeyDown: (event) => {
      if (event.key === "Tab") tabbed.current = true;
      if (event.key !== "Enter" || event.repeat) return false;
      if (event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return false;
      if (tabbed.current || hasFocusedTextInput()) return false;
      event.preventDefault();
      input.onUnarchive();
      return true;
    },
  });
}
