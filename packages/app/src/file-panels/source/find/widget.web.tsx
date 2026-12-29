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
  // RN Web hands the underlying DOM element to a View ref; the model measures it.
  const setNode = useCallback(
    (view: View | null) => {
      if (!view) return undefined;
      const node = view as unknown as HTMLElement;
      model.setWidget({ box: () => node.getBoundingClientRect() });
      const resize = new ResizeObserver(model.reposition);
      resize.observe(node);
      return () => {
        resize.disconnect();
        model.setWidget(null);
      };
    },
    [model],
  );
  return (
    <View ref={setNode} style={style}>
      {children}
    </View>
  );
}
