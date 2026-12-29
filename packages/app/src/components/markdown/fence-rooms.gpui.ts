import { useEffect, useMemo, useRef, useState } from "react";
import type { LayoutChangeEvent } from "react-native";
import type { DesktopOptions, HoveredBlock } from "react-native-enriched-markdown";
import { useStableEvent } from "@/hooks/use-stable-event";
import type { FenceRoom } from "./fence/mermaid/types";

type Embeds = NonNullable<DesktopOptions["embeds"]>;

interface FenceBox {
  code: string;
  left: number;
  right: number;
  top: number;
  height: number;
}

interface FenceRooms {
  boxes: readonly FenceBox[];
  heights: Embeds["heights"];
}

const NO_ROOMS: FenceRooms = { boxes: [], heights: [] };

/** The rooms of texts that were shown, so one that scrolls back into sight has them at once. */
const keptRooms = new Map<string, FenceRooms>();
const KEPT_LIMIT = 50;

function keepRooms(markdown: string, rooms: FenceRooms): void {
  keptRooms.delete(markdown);
  const oldest = keptRooms.keys().next().value;
  if (oldest !== undefined && keptRooms.size >= KEPT_LIMIT) keptRooms.delete(oldest);
  keptRooms.set(markdown, rooms);
}

/**
 * The fences the app draws as something else, over the text that has their source. The text says
 * where each one is, and gives it the height it asks for.
 */
export function useFenceRooms(markdown: string, language: string) {
  const hasFences = markdown.toLowerCase().includes(language);
  const [rooms, setRooms] = useState(() => keptRooms.get(markdown) ?? NO_ROOMS);
  const { boxes, heights } = rooms;
  useEffect(() => {
    if (boxes.length > 0) keepRooms(markdown, rooms);
  }, [boxes, markdown, rooms]);

  const width = useRef(0);
  const measure = useStableEvent((event: LayoutChangeEvent) => {
    width.current = event.nativeEvent.layout.width;
  });
  const placeFences = useStableEvent((blocks: readonly HoveredBlock[]) => {
    const next = blocks.map((block) => ({
      code: block.text,
      left: block.x,
      // From the other edge, so it is in place while the text is resized.
      right: Math.max(width.current - block.x - block.width, 0),
      top: block.y,
      height: block.height,
    }));
    setRooms((before) =>
      JSON.stringify(before.boxes) === JSON.stringify(next) ? before : { ...before, boxes: next },
    );
  });
  const setHeight = useStableEvent((index: number, height: number | null) => {
    setRooms((before) => {
      if ((before.heights[index] ?? null) === height) return before;
      const next = Array.from(
        { length: Math.max(before.heights.length, index + 1) },
        (_, other) => before.heights[other] ?? null,
      );
      next[index] = height;
      return { ...before, heights: next };
    });
  });

  const embeds = useMemo<Embeds | undefined>(
    () => (hasFences ? { language, heights } : undefined),
    [hasFences, heights, language],
  );
  const fences = useMemo(
    () =>
      boxes.map(({ code, ...box }, place) => {
        const room: FenceRoom = { box, onHeight: (height) => setHeight(place, height) };
        return { place, code, room };
      }),
    [boxes, setHeight],
  );
  return { embeds, fences, placeFences, measure: hasFences ? measure : undefined };
}
