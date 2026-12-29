import { useEffect } from "react";

/** The part of `@react-native-gpui/core/desktop`, which only GPUI installs, used here. */
const { DesktopWindow, useDesktopWindow } = require("@react-native-gpui/core/desktop") as {
  DesktopWindow: new (id: number) => { setTitle(title: string): Promise<void> };
  useDesktopWindow(): { id: number };
};

export const HAS_WINDOW_TITLE: boolean = true;

export function useWindowTitle(title: string | null): void {
  const { id } = useDesktopWindow();
  useEffect(() => {
    if (title === null) return;
    new DesktopWindow(id).setTitle(title).catch((error: unknown) => {
      console.warn("[window] Could not set the title", error);
    });
  }, [id, title]);
}
