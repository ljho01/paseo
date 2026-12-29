import type { ReactNode } from "react";
import { createPortal } from "react-dom";
import { isWeb } from "@/constants/platform";
import { getOverlayRoot } from "@/lib/overlay-root";

/** Draws over the whole window, dialogs and menus included, where the platform lets the app. */
export function TopLayer({ children }: { children: ReactNode }): ReactNode {
  if (!isWeb || typeof document === "undefined") return children;
  return createPortal(children, getOverlayRoot());
}
