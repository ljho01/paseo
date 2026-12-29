import { useCallback, useLayoutEffect, useMemo, useState } from "react";
import { View, type LayoutChangeEvent, type ViewStyle } from "react-native";
import Code from "lucide-react-native/icons/code";
import Maximize2 from "lucide-react-native/icons/maximize-2";
import { useTranslation } from "react-i18next";
import { withUnistyles } from "react-native-unistyles";
import { ZoomableViewport } from "@/components/zoomable-viewport";
import type { Theme } from "@/styles/theme";
import { MermaidFullscreenViewer } from "./fullscreen-viewer.gpui";
import {
  MermaidNativeRuntime,
  wasDiagramDrawn,
  type MermaidRenderedMessage,
} from "./native-runtime.gpui";
import { getDiagramBoxStyle } from "./presentation";
import type { MarkdownFenceRendererProps } from "./types";
import { ShowDiagramButton } from "./source-view";
import { useMermaidRenderModel } from "./use-render-model";

interface MermaidFenceHostImplProps extends MarkdownFenceRendererProps {
  colorScheme?: "light" | "dark";
}

/**
 * `host.web.tsx` over a text that has room for it and shows its source, with a native view for its
 * frame. Keep the two alike.
 */
function MermaidFenceHostImpl({
  code,
  phase,
  textStyle,
  room,
  colorScheme = "dark",
}: MermaidFenceHostImplProps) {
  const { t } = useTranslation();
  const { state, request, rendered, renderFailed } = useMermaidRenderModel({
    source: code,
    phase,
    colorScheme,
  });
  const visible = state.visible;
  // A diagram that scrolls back into sight is there at once.
  const [hasRuntimeContent, setHasRuntimeContent] = useState(
    () => visible !== null && wasDiagramDrawn(visible.source, visible.colorScheme),
  );
  const [containerWidth, setContainerWidth] = useState(0);
  const handleLayout = useCallback((event: LayoutChangeEvent) => {
    setContainerWidth(event.nativeEvent.layout.width);
  }, []);
  const [showSource, setShowSource] = useState(false);
  const [isFullscreen, setIsFullscreen] = useState(false);
  const showSourcePress = useCallback(() => setShowSource(true), []);
  const showDiagramPress = useCallback(() => setShowSource(false), []);
  const openFullscreen = useCallback(() => setIsFullscreen(true), []);
  const closeFullscreen = useCallback(() => setIsFullscreen(false), []);
  const handleRendered = useCallback(
    ({ width, height, ...message }: MermaidRenderedMessage) => {
      setHasRuntimeContent(true);
      rendered({ ...message, dimensions: { width, height } });
    },
    [rendered],
  );
  const canShowDiagram = visible !== null && hasRuntimeContent;
  const diagramVisible = canShowDiagram && !showSource;
  const diagramHeight = diagramVisible
    ? Math.max(Math.min(visible.height, MAX_PREVIEW_HEIGHT), MIN_DIAGRAM_BOX_HEIGHT)
    : null;
  const onHeight = room?.onHeight;
  // Ahead of the frame that shows the diagram, or the text under it would jump in the next one.
  useLayoutEffect(() => onHeight?.(diagramHeight), [diagramHeight, onHeight]);
  const actions = useMemo(
    () => [
      {
        icon: Code,
        label: t("message.diagram.viewSource"),
        onPress: showSourcePress,
      },
      {
        icon: Maximize2,
        label: t("message.diagram.fullscreen"),
        onPress: openFullscreen,
        testID: "mermaid-fullscreen",
      },
    ],
    [openFullscreen, showSourcePress, t],
  );
  const diagramStyle = useMemo(
    () => [getDiagramBoxStyle(textStyle), containerStyle, { height: diagramHeight ?? 0 }],
    [diagramHeight, textStyle],
  );
  const roomStyle = useMemo(
    () => [hostStyle, room?.box, diagramHeight === null ? null : { height: diagramHeight }],
    [diagramHeight, room?.box],
  );
  const diagramSize = useMemo(
    () =>
      hasRuntimeContent && visible
        ? { width: visible.width, height: visible.height }
        : { width: Math.max(containerWidth, 1), height: MEASURING_HEIGHT },
    [containerWidth, hasRuntimeContent, visible],
  );

  return (
    <View onLayout={handleLayout} style={roomStyle}>
      {showSource && canShowDiagram ? <ShowDiagramButton onPress={showDiagramPress} /> : null}
      <ZoomableViewport
        accessibilityLabel={t("message.diagram.diagram")}
        actions={actions}
        contentSize={diagramSize}
        style={diagramVisible ? diagramStyle : measuringStyle}
        testID="mermaid-viewport"
        wheelActivation="modifier"
      >
        <MermaidNativeRuntime
          initial={visible}
          request={containerWidth > 0 ? request : null}
          frameWidth={containerWidth}
          onRendered={handleRendered}
          onRenderFailed={renderFailed}
        />
      </ZoomableViewport>
      {isFullscreen && visible ? (
        <MermaidFullscreenViewer
          source={visible.source}
          colorScheme={visible.colorScheme}
          onClose={closeFullscreen}
        />
      ) : null}
    </View>
  );
}

const MEASURING_HEIGHT = 240;
const MIN_DIAGRAM_BOX_HEIGHT = 56;
const MAX_PREVIEW_HEIGHT = 480;
/** The source under it can be selected and copied. */
const hostStyle: ViewStyle = { position: "absolute", pointerEvents: "box-none" };
/** The viewport's own root is `flex: 1`, whose basis of 0 would win over the height. */
const containerStyle: ViewStyle = { flex: 0, overflow: "hidden", position: "relative" };
const measuringStyle: ViewStyle = {
  position: "absolute",
  left: 0,
  right: 0,
  top: 0,
  height: MEASURING_HEIGHT,
  opacity: 0,
  pointerEvents: "none",
};
const mapColorScheme = (theme: Theme) => ({ colorScheme: theme.colorScheme });
const ThemedMermaidFenceHost = withUnistyles(MermaidFenceHostImpl);

export function MermaidFenceHost(props: MarkdownFenceRendererProps) {
  return <ThemedMermaidFenceHost {...props} uniProps={mapColorScheme} />;
}
