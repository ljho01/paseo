import { useContext, useEffect, useMemo, useRef } from "react";
import type { View, ViewProps } from "react-native";
import { isFocusKeptByPress } from "@/keyboard/native-focus";
import {
  NewTabRowContext,
  type NewTabRowFocus,
  type NewTabRowFocusInput,
} from "./new-tab-row-focus.types";

interface KeyDownEvent {
  target: unknown;
  nativeEvent: { key: string; preventDefault?(): void };
}

const INACTIVE_CONTAINER_PROPS: ViewProps = {};
const ARROW_STEP: Readonly<Record<string, number>> = { ArrowDown: 1, ArrowUp: -1 };

function topOf(row: View): number {
  let top = 0;
  row.measureInWindow((_x, y) => {
    top = y;
  });
  return top;
}

/** The arrow keys walk the panel's rows, which get focus when the panel does, as on the web. */
export function useNewTabRowFocus({ active, focusPane }: NewTabRowFocusInput): NewTabRowFocus {
  const rowsRef = useRef(new Set<View>());
  const focus = useMemo(() => {
    const inOrder = () =>
      [...rowsRef.current]
        .map((row) => ({ row, top: topOf(row) }))
        .sort((a, b) => a.top - b.top)
        .map(({ row }) => row);
    const focusFirst = () => inOrder()[0]?.focus();
    const containerProps = {
      onStartShouldSetResponderCapture: () => {
        focusPane();
        return false;
      },
      // Rows take the press before it gets here, so it landed beside them.
      onStartShouldSetResponder: () => {
        requestAnimationFrame(focusFirst);
        return false;
      },
      onKeyDown: ({ target, nativeEvent }: KeyDownEvent) => {
        const step = ARROW_STEP[nativeEvent.key];
        const rows = step ? inOrder() : [];
        if (!step || rows.length === 0) return;
        nativeEvent.preventDefault?.();
        const current = rows.indexOf(target as View);
        const from = current < 0 && step < 0 ? 0 : current;
        rows[(from + step + rows.length) % rows.length]?.focus();
      },
    } satisfies ViewProps & { onKeyDown: (event: KeyDownEvent) => void } as ViewProps;
    const registerRow = (row: View) => {
      rowsRef.current.add(row);
      return () => {
        rowsRef.current.delete(row);
      };
    };
    return { containerProps, registerRow, focusFirst };
  }, [focusPane]);

  useEffect(() => {
    if (active && !isFocusKeptByPress()) focus.focusFirst();
  }, [active, focus]);

  return active
    ? focus
    : { containerProps: INACTIVE_CONTAINER_PROPS, registerRow: focus.registerRow };
}

export function useNewTabRowProps() {
  const ref = useRef<View | null>(null);
  const registerRow = useContext(NewTabRowContext);
  useEffect(() => {
    const row = ref.current;
    return row && registerRow ? registerRow(row) : undefined;
  }, [registerRow]);
  return useMemo(() => ({ ref, focusable: true, tabIndex: -1 }), []);
}
