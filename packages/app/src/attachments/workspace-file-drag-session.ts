import { useSyncExternalStore } from "react";
import type { WorkspaceFileDragPayload } from "./workspace-file-drag";

/** A workspace file that is being dragged within the app. */
export interface WorkspaceFileDrag {
  payload: WorkspaceFileDragPayload;
  /** Where the dragged view was from the pointer when the drag began, and its size. */
  grab: { x: number; y: number; width: number; height: number };
}

let current: WorkspaceFileDrag | null = null;
const listeners = new Set<() => void>();

/** What GPUI's in-app drag of a workspace file carries, where the web has a `DataTransfer`. */
export const workspaceFileDragSession = {
  get: (): WorkspaceFileDrag | null => current,
  set(next: WorkspaceFileDrag | null): void {
    if (next === current) return;
    current = next;
    for (const listener of listeners) listener();
  },
  subscribe(listener: () => void): () => void {
    listeners.add(listener);
    return () => listeners.delete(listener);
  },
};

export function useWorkspaceFileDrag(): WorkspaceFileDrag | null {
  return useSyncExternalStore(workspaceFileDragSession.subscribe, workspaceFileDragSession.get);
}
