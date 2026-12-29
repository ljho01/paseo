import { useEffect } from "react";
import { hasActiveOverlay, subscribeHardwareKeyboard } from "@/keyboard";
import { findShortcutPlatform, isFindShortcut } from "@/pane-find";
import type { TerminalFindShortcutInput } from "./terminal-find-shortcut";

// Opens find even when focus is outside the terminal. A focused terminal claims the
// key, so the press reaches it alone and it asks through `onFindRequest`.
export function useTerminalFindShortcut({ active, onShortcut }: TerminalFindShortcutInput): void {
  useEffect(() => {
    if (!active) return;
    return subscribeHardwareKeyboard((event) => {
      if (event.phase !== "down" || hasActiveOverlay()) return;
      if (isFindShortcut(event, findShortcutPlatform())) onShortcut();
    });
  }, [active, onShortcut]);
}
