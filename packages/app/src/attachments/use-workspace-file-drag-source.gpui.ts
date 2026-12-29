import { useCallback, useMemo, useRef } from "react";
import type { View } from "react-native";
import { createWorkspaceFileAttachment } from "./workspace-file";
import { workspaceFileDragSession } from "./workspace-file-drag-session";
import type {
  WorkspaceFileDragSourceInput,
  WorkspaceFileDragSourceProps,
} from "./workspace-file-drag-source.types";

interface GpuiDragStartEvent {
  nativeEvent: { pageX: number; pageY: number };
}

export function useWorkspaceFileDragSource({
  enabled,
  disabled = false,
  serverId,
  workspaceId,
  path,
  selection,
}: WorkspaceFileDragSourceInput): WorkspaceFileDragSourceProps {
  const viewRef = useRef<View | null>(null);
  const ref = useCallback((view: View | null) => {
    viewRef.current = view;
  }, []);
  return useMemo(() => {
    if (!enabled || disabled || !serverId || !workspaceId) return { ref };
    const dragProps = {
      draggable: true,
      onDragStart({ nativeEvent }: GpuiDragStartEvent) {
        viewRef.current?.measureInWindow((left, top, width, height) => {
          workspaceFileDragSession.set({
            payload: {
              version: 1,
              serverId,
              workspaceId,
              attachment: createWorkspaceFileAttachment({ path, selection }),
            },
            grab: { x: left - nativeEvent.pageX, y: top - nativeEvent.pageY, width, height },
          });
        });
      },
      onDragEnd: () => workspaceFileDragSession.set(null),
    };
    return { ref, ...dragProps };
  }, [disabled, enabled, path, ref, selection, serverId, workspaceId]);
}
