import type { RefCallback } from "react";
import type { View, ViewProps } from "react-native";
import type { WorkspaceFileSelection } from "./types";

export interface WorkspaceFileDragSourceInput {
  enabled: boolean;
  disabled?: boolean;
  serverId?: string;
  workspaceId: string | null | undefined;
  path: string;
  selection?: WorkspaceFileSelection;
}

/** Props for the view a workspace file is dragged by. */
export interface WorkspaceFileDragSourceProps extends ViewProps {
  ref: RefCallback<View>;
}
