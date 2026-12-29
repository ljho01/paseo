import { useCallback, useMemo, useRef, useState } from "react";
import {
  PixelRatio,
  type NativeSyntheticEvent,
  type TextLayoutEventData,
  type TextLayoutLine,
  type View,
} from "react-native";
import { AppearanceText } from "@/appearance/text";
import type { MessageTextProps } from "./message-text";
import { createFindPattern } from "./pattern";
import { useFindTextTarget, type FindTextTarget } from "./text-targets.gpui";

export type { MessageTextProps };

interface PaintedMatch {
  text: string;
  start: number;
  end: number;
  style: { backgroundColor: string; color: string };
}

/** The renderer reports this share of the font's ascent as `capHeight`. */
const CAP_HEIGHT_OF_ASCENT = 0.7;

/**
 * Where the letters of a line begin, which is what its text background covers. `ascender` is
 * the distance from the top of the line to the baseline, so it includes the leading.
 */
function topOfLetters(line: TextLayoutLine): number {
  return (
    line.y + line.ascender - PixelRatio.roundToNearestPixel(line.capHeight / CAP_HEIGHT_OF_ASCENT)
  );
}

function topOfOffset(lines: readonly TextLayoutLine[], offset: number): number {
  let end = 0;
  for (const line of lines) {
    end += line.text.length;
    if (offset < end) return topOfLetters(line);
  }
  const last = lines.at(-1);
  return last ? topOfLetters(last) : 0;
}

export function MessageText({ messageId, children, ...props }: MessageTextProps) {
  const viewRef = useRef<View | null>(null);
  const linesRef = useRef<readonly TextLayoutLine[]>([]);
  const textRef = useRef(children);
  textRef.current = children;
  const [painted, setPainted] = useState<PaintedMatch | null>(null);
  const target = useMemo<FindTextTarget>(
    () => ({
      getView: () => viewRef.current,
      find(query, paint) {
        const text = textRef.current;
        const matches = query.trim() ? [...text.matchAll(createFindPattern(query))] : [];
        const match = paint ? matches[paint.occurrence] : undefined;
        if (!paint || !match) {
          setPainted(null);
          return Promise.resolve({ count: matches.length, top: 0 });
        }
        setPainted({
          text,
          start: match.index,
          end: match.index + match[0].length,
          style: { backgroundColor: paint.background, color: paint.color },
        });
        return Promise.resolve({
          count: matches.length,
          top: topOfOffset(linesRef.current, match.index),
        });
      },
    }),
    [],
  );
  useFindTextTarget(messageId, target);
  const handleTextLayout = useCallback((event: NativeSyntheticEvent<TextLayoutEventData>) => {
    linesRef.current = event.nativeEvent.lines;
  }, []);
  const match = painted?.text === children ? painted : null;
  return (
    <AppearanceText {...props} ref={viewRef as never} onTextLayout={handleTextLayout}>
      {match ? (
        <>
          {children.slice(0, match.start)}
          <AppearanceText style={match.style}>
            {children.slice(match.start, match.end)}
          </AppearanceText>
          {children.slice(match.end)}
        </>
      ) : (
        children
      )}
    </AppearanceText>
  );
}
