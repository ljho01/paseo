import {
  type ComponentType,
  type ReactNode,
  useCallback,
  useMemo,
  useSyncExternalStore,
} from "react";
import { type StyleProp, View, type ViewProps, type ViewStyle } from "react-native";
import { StyleSheet } from "react-native-unistyles";
import { workspaceFileDragSession } from "@/attachments/workspace-file-drag-session";
import { FileDropContext } from "./context";
import { deliverDroppedPaths, normalizeDroppedPaths } from "./deliver-dropped-paths";
import { FileDropBackdrop } from "./file-drop-backdrop";
import { useFileDropZoneController } from "./use-file-drop-zone-controller";
import type { DroppedPathItem, FileDropZoneProps } from "./types";

export interface GpuiDroppedFile {
  path?: string;
  name?: string;
  size?: number;
  type?: string;
  isDirectory?: boolean;
}

export interface GpuiDragEvent {
  nativeEvent?: {
    files?: readonly GpuiDroppedFile[];
    /** Set only on in-app `draggable`/`droppable` view drags; absent on OS file drops. */
    source?: number;
  };
  stopPropagation?: () => void;
}

export interface GpuiDropViewProps {
  acceptsFiles: boolean;
  /** Takes in-app view drags, which the renderer hands to the nearest view that does. */
  droppable: boolean;
  onDragEnter: (event: GpuiDragEvent) => void;
  onDragLeave: (event: GpuiDragEvent) => void;
  onDrop: (event: GpuiDragEvent) => void;
}

export type GpuiDropSurfaceComponent = ComponentType<{
  style: StyleProp<ViewStyle>;
  dropProps: GpuiDropViewProps;
  children: ReactNode;
}>;

function isInAppDragEvent(event: GpuiDragEvent | undefined): boolean {
  return event?.nativeEvent?.source !== undefined;
}

function extractExternalFileItems(event: GpuiDragEvent | undefined): DroppedPathItem[] | null {
  if (isInAppDragEvent(event)) {
    return null;
  }
  const rawFiles = event?.nativeEvent?.files;
  if (!Array.isArray(rawFiles) || rawFiles.length === 0) {
    return null;
  }
  const items = normalizeDroppedPaths(rawFiles);
  return items.length > 0 ? items : null;
}

const isWorkspaceFileDragged = () => workspaceFileDragSession.get() !== null;

const DefaultGpuiDropSurface: GpuiDropSurfaceComponent = ({ style, dropProps, children }) => (
  <View style={style} {...(dropProps as ViewProps)}>
    {children}
  </View>
);

/**
 * Builds the GPUI FileDropZone around a typed drop surface so the production `<View>` and
 * tests execute the exact same zone component, controller, context provider, and backdrop.
 */
export function createGpuiFileDropZone(Surface: GpuiDropSurfaceComponent) {
  return function GpuiFileDropZone({ children, disabled = false, style }: FileDropZoneProps) {
    const { isDragging, getEligibleSink, ctx } = useFileDropZoneController({ disabled });

    // Only while a workspace file is dragged: a tab dragged over the zone is for the pane around it.
    const workspaceFileDragged = useSyncExternalStore(
      workspaceFileDragSession.subscribe,
      isWorkspaceFileDragged,
    );

    const handleDragEnter = useCallback(
      (event: GpuiDragEvent) => {
        if (isInAppDragEvent(event)) {
          if (!workspaceFileDragSession.get()) return;
          event.stopPropagation?.();
          if (getEligibleSink()?.onWorkspaceFile) isDragging.value = true;
          return;
        }
        const items = extractExternalFileItems(event);
        if (!items) {
          return;
        }
        event.stopPropagation?.();
        if (!getEligibleSink()) {
          return;
        }
        isDragging.value = true;
      },
      [getEligibleSink, isDragging],
    );

    const handleDragLeave = useCallback(
      (event: GpuiDragEvent) => {
        if (isInAppDragEvent(event) && !workspaceFileDragSession.get()) {
          return;
        }
        event.stopPropagation?.();
        isDragging.value = false;
      },
      [isDragging],
    );

    const handleDrop = useCallback(
      (event: GpuiDragEvent) => {
        if (isInAppDragEvent(event)) {
          const drag = workspaceFileDragSession.get();
          if (!drag) return;
          event.stopPropagation?.();
          isDragging.value = false;
          getEligibleSink()?.onWorkspaceFile?.(drag.payload);
          return;
        }
        const items = extractExternalFileItems(event);
        if (!items) {
          return;
        }
        event.stopPropagation?.();
        // GPUI delivers `onDrop` with no trailing `onDragLeave`.
        isDragging.value = false;

        const sink = getEligibleSink();
        if (!sink) {
          return;
        }

        void deliverDroppedPaths({ items, sink });
      },
      [getEligibleSink, isDragging],
    );

    const dropProps = useMemo<GpuiDropViewProps>(
      () => ({
        acceptsFiles: !disabled,
        droppable: !disabled && workspaceFileDragged,
        onDragEnter: handleDragEnter,
        onDragLeave: handleDragLeave,
        onDrop: handleDrop,
      }),
      [disabled, handleDragEnter, handleDragLeave, handleDrop, workspaceFileDragged],
    );

    const targetStyle = useMemo(() => [styles.target, style], [style]);

    return (
      <FileDropContext.Provider value={ctx}>
        <Surface style={targetStyle} dropProps={dropProps}>
          {children}
          <FileDropBackdrop />
        </Surface>
      </FileDropContext.Provider>
    );
  };
}

/**
 * GPUI desktop implementation of FileDropZone. Files from the system arrive through GPUI's
 * `acceptsFiles` View prop. Files dragged within the app arrive as view drags, which carry
 * `source` and empty `files`; other view drags, such as a tab's, are left alone.
 */
export const FileDropZone = createGpuiFileDropZone(DefaultGpuiDropSurface);

const styles = StyleSheet.create({
  target: {
    position: "relative",
  },
});
