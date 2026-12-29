import { type ReactNode, useCallback } from "react";
import { View, type ViewProps } from "react-native";
import type { FileFindModel } from "./model.web";

interface FindWidgetFrameProps {
  model: FileFindModel;
  style: ViewProps["style"];
  children: ReactNode;
}

/** The box of the Find widget, which the model keeps matches clear of. */
export function FindWidgetFrame({ model, style, children }: FindWidgetFrameProps) {
  const setNode = useCallback(
    (view: View | null) => {
      if (!view) return undefined;
      const node = view as unknown as HTMLElement;
      model.setWidget({
        box: () => {
          // The editor measures from its own corner, which is that of the frame both lie in.
          const frame = node.parentElement?.parentElement?.getBoundingClientRect();
          const { left, top, height } = node.getBoundingClientRect();
          const y = top - (frame?.top ?? 0);
          return { left: left - (frame?.left ?? 0), top: y, bottom: y + height, height };
        },
      });
      return () => model.setWidget(null);
    },
    [model],
  );
  return (
    <View ref={setNode} onLayout={model.reposition} style={style}>
      {children}
    </View>
  );
}
