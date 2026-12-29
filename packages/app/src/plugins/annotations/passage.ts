import { getStreamItemMessageId, type StreamItem } from "@/types/stream";
import type { Passage } from "./contract";

export interface SelectionEvent {
  scope: string;
  row: string;
  quote: string;
  anchorText: string;
  x: number;
  y: number;
  startX: number;
  startY: number;
  language?: string | null;
}

export function selectionPassage(
  event: SelectionEvent,
  items: readonly StreamItem[],
  agentId: string,
): Passage | null {
  if (!event.anchorText.trim() || !event.quote.trim()) return null;
  const row = items.find((item) => item.id === event.row);
  if (!row) return null;
  const source = row.kind === "plugin" ? row.source : row;
  let role: "user" | "assistant" | "other" = "other";
  if (source?.kind === "user_message") role = "user";
  if (source?.kind === "assistant_message") role = "assistant";
  const anchor = { messageId: getStreamItemMessageId(row), role } as const;
  const fence = /^\s*(?:`{3,}|~{3,})\s*([^\s`~]*)[^\n]*\n[\s\S]*\n(?:`{3,}|~{3,})\s*$/.exec(
    event.quote,
  );
  const inline = /^`+[^`\n]+`+$/.test(event.quote.trim());
  const code =
    event.language != null || fence || inline
      ? { language: event.language || fence?.[1] || null }
      : null;
  return { agentId, anchor, code, quote: event.quote, anchorText: event.anchorText, comment: "" };
}

export function placePanel(
  bounds: { width: number; height: number },
  anchor: { x: number; y: number },
  size: { width: number; height: number },
  below: boolean,
) {
  const gap = 8;
  const above = anchor.y - size.height - gap - 9;
  const under = anchor.y + gap + 9;
  const useBelow = below ? under + size.height + gap <= bounds.height : above < gap;
  const x = Math.round(
    Math.max(gap, Math.min(bounds.width - size.width - gap, anchor.x - size.width / 2)),
  );
  const y = Math.round(
    Math.max(gap, Math.min(bounds.height - size.height - gap, useBelow ? under : above)),
  );
  // Yoga snaps both edges at fractional zoom. Moving the measured box with left/top
  // changes its reported size and can flip it across the selection on every frame.
  return { left: 0, top: 0, transform: [{ translateX: x }, { translateY: y }] };
}
