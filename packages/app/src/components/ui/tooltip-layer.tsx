import type { ReactNode } from "react";
import { Portal } from "@gorhom/portal";
import { measureFloatingPanelPortalHost } from "./floating-panel-portal";

/** Where a hover tooltip is drawn off the web. */
export function TooltipLayer({ hostName, children }: { hostName: string; children: ReactNode }) {
  return <Portal hostName={hostName}>{children}</Portal>;
}

/** The layer's place in the window, or null when it covers the window. */
export const measureTooltipLayer = measureFloatingPanelPortalHost;
