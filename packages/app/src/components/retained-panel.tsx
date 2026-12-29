import React, {
  createContext,
  memo,
  type ReactNode,
  use,
  useContext,
  useLayoutEffect,
  useRef,
} from "react";
import { StyleSheet, View, type StyleProp, type ViewStyle } from "react-native";

const RetainedPanelActiveContext = createContext(true);
const RetainedPanelActiveRefContext = createContext<{ readonly current: boolean }>({
  current: true,
});

export function useRetainedPanelActive(): boolean {
  return useContext(RetainedPanelActiveContext);
}

/**
 * `useRetainedPanelActive` for a surface that is closed most of the time, such as a tooltip. A
 * panel has dozens of them, and only an open one has to render when its panel hides or shows. A
 * closed one reads `true`.
 */
export function useRetainedPanelActiveWhileOpen(open: boolean): boolean {
  return open ? use(RetainedPanelActiveContext) : true;
}

/** Whether the panel is active, for a timer to read when it fires. */
export function useRetainedPanelActiveRef(): { readonly current: boolean } {
  return useContext(RetainedPanelActiveRefContext);
}

interface RetainedPanelProps {
  active: boolean;
  children: ReactNode;
  style?: StyleProp<ViewStyle>;
  testID?: string;
}

interface RetainedPanelActivityProps {
  active: boolean;
  children: ReactNode;
}

export function RetainedPanelActivity({ active, children }: RetainedPanelActivityProps) {
  const panelActive = useRetainedPanelActive() && active;
  const panelActiveRef = useRef(panelActive);
  useLayoutEffect(() => {
    panelActiveRef.current = panelActive;
  }, [panelActive]);
  return (
    <RetainedPanelActiveRefContext value={panelActiveRef}>
      <RetainedPanelActiveContext value={panelActive}>{children}</RetainedPanelActiveContext>
    </RetainedPanelActiveRefContext>
  );
}

/**
 * Keeps expensive panel state mounted without letting an inactive panel render
 * on screen. The stable, non-collapsible native root is intentional: retained
 * panels must not detach or reparent their native descendants when visibility
 * changes.
 */
export const RetainedPanel = memo(function RetainedPanel({
  active,
  children,
  style,
  testID,
}: RetainedPanelProps) {
  const visibleStyle = StyleSheet.compose<ViewStyle, ViewStyle, ViewStyle>(styles.root, style);
  const panelStyle = active
    ? visibleStyle
    : StyleSheet.compose<ViewStyle, ViewStyle, ViewStyle>(visibleStyle, styles.hidden);

  return (
    <RetainedPanelActivity active={active}>
      <View
        collapsable={false}
        pointerEvents={active ? "auto" : "none"}
        style={panelStyle}
        testID={testID}
      >
        {children}
      </View>
    </RetainedPanelActivity>
  );
});

const styles = StyleSheet.create({
  root: {
    flex: 1,
  },
  hidden: {
    display: "none",
  },
});
