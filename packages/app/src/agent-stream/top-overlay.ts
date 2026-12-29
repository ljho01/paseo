import { createContext, useContext } from "react";
import { usesDesktopPresentation } from "@/constants/presentation";

/** The phone viewport reserves top clearance under the overlay; desktop stays in flow. */
export const supportsStreamTopOverlay = !usesDesktopPresentation;

const StreamTopOverlayContext = createContext(0);

/** Visual-top clearance supplied by the containing layout, in points. */
export const StreamTopOverlayProvider = StreamTopOverlayContext.Provider;

export function useStreamTopOverlayInset(): number {
  return useContext(StreamTopOverlayContext);
}
