import type { ReactNode } from "react";

/** Only the GPUI client replaces the original row. */
export function VisualizeCard({ children }: { code: string; children: ReactNode }) {
  return children;
}
