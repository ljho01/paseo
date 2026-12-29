import {
  useCallback,
  useEffect,
  useMemo,
  useState,
  type ComponentProps,
  type ComponentType,
  type ReactNode,
} from "react";
import { Animated, Easing, View } from "react-native";
import { Portal } from "@gorhom/portal";
import { useWorkspaceFileDrag } from "@/attachments/workspace-file-drag-session";
import {
  measureFloatingPanelPortalHost,
  useFloatingPanelPortalHostName,
} from "@/components/ui/floating-panel-portal";
import { GpuiTabDrag, GpuiTabDragContext, type TabDragGrab } from "./gpui-tab-drag";
import { WorkspaceFileDragGhost } from "./workspace-file-drag-ghost";
import { WorkspaceTabDragContext } from "./workspace-tab-drag-context";
import { WorkspaceTabDragGhost } from "./workspace-tab-drag-ghost";
import type { WorkspaceTabDragScope as WebScope } from "./workspace-tab-drag-scope.web";
import { useWorkspaceTabDragSession, type Rect } from "./workspace-tab-drag-session";

/** The drag preview of `@react-native-gpui/core/desktop`, which only GPUI installs. */
const { DragPreview } = require("@react-native-gpui/core/desktop") as {
  DragPreview: ComponentType<{ render: () => ReactNode; offset: { x: number; y: number } }>;
};

/**
 * `DragPreview` places itself in window coordinates, and the host it draws in starts wherever the
 * layout puts it, so the offset takes the host's origin back out.
 */
function useGhostOffset(hostName: string, fromPointer: { x: number; y: number } | null) {
  const [offset, setOffset] = useState<{ x: number; y: number } | null>(null);
  useEffect(() => {
    if (!fromPointer) return undefined;
    let ignore = false;
    void measureFloatingPanelPortalHost(hostName).then((host) => {
      if (!ignore && host) {
        setOffset({ x: fromPointer.x - host.x, y: fromPointer.y - host.y });
      }
      return undefined;
    });
    return () => {
      ignore = true;
      setOffset(null);
    };
  }, [hostName, fromPointer]);
  return offset;
}

/** What dnd-kit moves the preview of a keyboard drag with. */
const KEY_MOVE = { duration: 250, easing: Easing.bezier(0.25, 0.1, 0.25, 1) };

/** The preview of a tab moved with the keyboard, which goes from place to place. */
function PlacedGhost({
  place,
  hostName,
  children,
}: {
  place: Rect;
  hostName: string;
  children: ReactNode;
}) {
  const [host, setHost] = useState<{ x: number; y: number } | null>(null);
  const [origin] = useState(place);
  const [offset] = useState(() => new Animated.ValueXY());
  useEffect(() => {
    let ignore = false;
    void measureFloatingPanelPortalHost(hostName).then((rect) => {
      if (!ignore && rect) setHost({ x: rect.x, y: rect.y });
      return undefined;
    });
    return () => {
      ignore = true;
    };
  }, [hostName]);
  useEffect(() => {
    const move = Animated.timing(offset, {
      ...KEY_MOVE,
      toValue: { x: place.left - origin.left, y: place.top - origin.top },
      useNativeDriver: false,
    });
    move.start();
    return () => move.stop();
  }, [offset, origin, place]);
  const style = useMemo(
    () =>
      host && {
        position: "absolute" as const,
        left: origin.left - host.x,
        top: origin.top - host.y,
        width: origin.width,
        height: origin.height,
        transform: [{ translateX: offset.x }, { translateY: offset.y }],
      },
    [host, offset, origin],
  );
  if (!style) return null;
  return (
    <Portal hostName={hostName}>
      <Animated.View pointerEvents="none" style={style}>
        {children}
      </Animated.View>
    </Portal>
  );
}

export function WorkspaceTabDragScope({ children, ...input }: ComponentProps<typeof WebScope>) {
  const { context, session } = useWorkspaceTabDragSession(input);
  const { workspace, uiTabs } = input;
  const { activeDragTabId } = context;
  const [grab, setGrab] = useState<TabDragGrab | null>(null);
  const [place, setPlace] = useState<Rect | null>(null);
  const [drag] = useState(() => new GpuiTabDrag(session, { onGrab: setGrab, onPlace: setPlace }));
  const portalHostName = useFloatingPanelPortalHostName();

  const ghostOffset = useGhostOffset(portalHostName, grab);
  const ghostSize = useMemo(() => grab && { width: grab.width, height: grab.height }, [grab]);
  const fileDrag = useWorkspaceFileDrag();
  const fileGhostOffset = useGhostOffset(portalHostName, fileDrag?.grab ?? null);

  const renderGhost = useCallback(
    () =>
      activeDragTabId ? (
        <View style={ghostSize}>
          <WorkspaceTabDragGhost tabId={activeDragTabId} uiTabs={uiTabs} workspace={workspace} />
        </View>
      ) : null,
    [activeDragTabId, ghostSize, uiTabs, workspace],
  );

  const renderFileGhost = useCallback(
    () => (fileDrag ? <WorkspaceFileDragGhost drag={fileDrag} /> : null),
    [fileDrag],
  );

  return (
    <GpuiTabDragContext value={drag}>
      <WorkspaceTabDragContext value={context}>{children}</WorkspaceTabDragContext>
      {activeDragTabId && ghostOffset ? (
        <Portal hostName={portalHostName}>
          <DragPreview render={renderGhost} offset={ghostOffset} />
        </Portal>
      ) : null}
      {activeDragTabId && place ? (
        <PlacedGhost key={activeDragTabId} place={place} hostName={portalHostName}>
          <WorkspaceTabDragGhost tabId={activeDragTabId} uiTabs={uiTabs} workspace={workspace} />
        </PlacedGhost>
      ) : null}
      {fileGhostOffset ? (
        <Portal hostName={portalHostName}>
          <DragPreview render={renderFileGhost} offset={fileGhostOffset} />
        </Portal>
      ) : null}
    </GpuiTabDragContext>
  );
}
