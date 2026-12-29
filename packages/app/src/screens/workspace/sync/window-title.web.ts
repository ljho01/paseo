import { useEffect } from "react";

export const HAS_WINDOW_TITLE: boolean = true;

export function useWindowTitle(title: string | null): void {
  useEffect(() => {
    if (title === null || typeof document === "undefined") return;
    document.title = title;
  }, [title]);
}
