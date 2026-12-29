import type { StreamItem } from "@/types/stream";

/** Other clients keep their existing timeline renderers. */
export function codexVisualize(_item: StreamItem): string | null {
  return null;
}
