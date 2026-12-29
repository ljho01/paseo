import type { ReactNode } from "react";
import type { FloatingPanelHostRect } from "./floating-panel-hosts";
import { TopLayer } from "./top-layer";

export function TooltipLayer({ children }: { hostName: string; children: ReactNode }) {
  return <TopLayer>{children}</TopLayer>;
}

export async function measureTooltipLayer(
  _hostName: string,
): Promise<FloatingPanelHostRect | null> {
  return null;
}
