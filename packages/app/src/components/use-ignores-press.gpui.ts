import { useCallback, useRef } from "react";
import type * as Base from "./use-ignores-press";

const DOUBLE_CLICK_MS = 500;
const DOUBLE_CLICK_DISTANCE_PX = 6;

interface Press {
  time: number;
  x: number;
  y: number;
}

/** Press events carry no click count here, so a repeat is told from the press before it. */
export const useIgnoresPress: typeof Base.useIgnoresPress = () => {
  const previous = useRef<Press | null>(null);
  return useCallback((event) => {
    const { pageX: x, pageY: y } = event.nativeEvent;
    const press = { time: Date.now(), x, y };
    const last = previous.current;
    previous.current = press;
    return (
      last !== null &&
      press.time - last.time <= DOUBLE_CLICK_MS &&
      Math.hypot(x - last.x, y - last.y) <= DOUBLE_CLICK_DISTANCE_PX
    );
  }, []);
};
