import type { ReactNode } from "react";
import { createPortal } from "react-dom";
import { isWeb } from "@/constants/platform";
import { getOverlayRoot } from "@/lib/overlay-root";

/** Whether a dialog can leave its panel for a layer of its own, instead of joining the sheet stack. */
export const hasDialogPortal = isWeb && typeof document !== "undefined";

/** Draws a dialog in the overlay root, where it stacks with toasts. */
export function DialogPortal({ children }: { children: ReactNode }): ReactNode {
  return createPortal(children, getOverlayRoot());
}
