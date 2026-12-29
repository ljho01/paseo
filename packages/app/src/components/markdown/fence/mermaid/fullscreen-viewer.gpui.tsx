import { useCallback, useMemo, useState } from "react";
import { View, type LayoutChangeEvent, type ViewStyle } from "react-native";
import X from "lucide-react-native/icons/x";
import { useTranslation } from "react-i18next";
import { StyleSheet } from "react-native-unistyles";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { Modal } from "@/components/ui/modal";
import { ZoomableViewport } from "@/components/zoomable-viewport";
import { SPACING } from "@/styles/theme";
import { WindowChromeRootRegion } from "@/utils/desktop-window";
import { WindowSafeArea } from "@/window-layout";
import { MermaidNativeRuntime, type MermaidRenderedMessage } from "./native-runtime.gpui";
import type { DiagramColorScheme } from "./render-model";
import { useMermaidRenderModel } from "./use-render-model";

interface MermaidFullscreenViewerProps {
  source: string;
  colorScheme: DiagramColorScheme;
  onClose: () => void;
}

const FALLBACK_SIZE = { width: 240, height: 240 };
const VIEWER_FIT = { padding: SPACING[6] };

/** `fullscreen-viewer.web.tsx` with a native view for its frame. Keep the two alike. */
export function MermaidFullscreenViewer(props: MermaidFullscreenViewerProps) {
  return (
    <Modal
      transparent
      animationType="fade"
      statusBarTranslucent
      visible
      onRequestClose={props.onClose}
    >
      <WindowSafeArea>
        <MermaidFullscreenContent {...props} />
      </WindowSafeArea>
    </Modal>
  );
}

function MermaidFullscreenContent({ source, colorScheme, onClose }: MermaidFullscreenViewerProps) {
  const { t } = useTranslation();
  const insets = useSafeAreaInsets();
  const { state, request, rendered, renderFailed } = useMermaidRenderModel({
    source,
    phase: "complete",
    colorScheme,
  });
  const handleRendered = useCallback(
    ({ width, height, ...message }: MermaidRenderedMessage) =>
      rendered({ ...message, dimensions: { width, height } }),
    [rendered],
  );
  // A gantt chart is drawn anew as wide as it is shown here.
  const [frameWidth, setFrameWidth] = useState(0);
  const handleFrameLayout = useCallback((event: LayoutChangeEvent) => {
    const { width } = event.nativeEvent.layout;
    setFrameWidth((current) => current || width);
  }, []);

  const visible = state.visible;
  const contentSize = useMemo(
    () => (visible ? { width: visible.width, height: visible.height } : FALLBACK_SIZE),
    [visible],
  );
  const actions = useMemo(
    () => [
      {
        icon: X,
        label: t("common.actions.close"),
        onPress: onClose,
        testID: "mermaid-fullscreen-close",
      },
    ],
    [onClose, t],
  );
  const contentLayerStyle = useMemo(
    () => [
      styles.contentLayer,
      {
        paddingTop: insets.top,
        paddingRight: insets.right,
        paddingBottom: insets.bottom,
        paddingLeft: insets.left,
      },
    ],
    [insets.bottom, insets.left, insets.right, insets.top],
  );

  return (
    <WindowChromeRootRegion corners="both">
      <View style={styles.root}>
        <View style={styles.backdrop} />
        <View style={contentLayerStyle}>
          <ZoomableViewport
            accessibilityLabel={t("message.diagram.diagram")}
            actions={actions}
            contentSize={contentSize}
            fit={VIEWER_FIT}
            minScale={1}
            onPressOutsideContent={onClose}
            style={styles.viewport}
            testID="mermaid-fullscreen-viewport"
            wheelActivation="always"
          >
            <View onLayout={handleFrameLayout} style={frameStyle}>
              <MermaidNativeRuntime
                initial={visible}
                request={frameWidth > 0 ? request : null}
                frameWidth={frameWidth}
                onRendered={handleRendered}
                onRenderFailed={renderFailed}
              />
            </View>
          </ZoomableViewport>
        </View>
      </View>
    </WindowChromeRootRegion>
  );
}

const frameStyle: ViewStyle = { width: "100%", height: "100%" };
const styles = StyleSheet.create((theme) => ({
  root: { flex: 1, minHeight: 0, minWidth: 0 },
  backdrop: {
    position: "absolute",
    inset: 0,
    backgroundColor: theme.colors.surface0,
  },
  contentLayer: { position: "absolute", inset: 0 },
  viewport: { flex: 1 },
}));
