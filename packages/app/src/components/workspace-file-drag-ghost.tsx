import { useMemo } from "react";
import { Text, View } from "react-native";
import { StyleSheet } from "react-native-unistyles";
import type { WorkspaceFileDrag } from "@/attachments/workspace-file-drag-session";
import { MaterialFileIcon } from "@/components/material-file-icon";
import {
  WORKSPACE_TREE_ICON_LABEL_GAP,
  WORKSPACE_TREE_ICON_SIZE,
} from "@/components/tree-primitives";
import { fileNameForPath } from "@/git/file-header-presentation";

/** The file that follows the pointer, as the browser draws the row a drag starts from. */
export function WorkspaceFileDragGhost({ drag }: { drag: WorkspaceFileDrag }) {
  const fileName = fileNameForPath(drag.payload.attachment.path);
  const { width, height } = drag.grab;
  const style = useMemo(() => [styles.ghost, { width, height }], [width, height]);
  return (
    <View testID="workspace-file-drag-ghost" style={style}>
      <MaterialFileIcon fileName={fileName} size={WORKSPACE_TREE_ICON_SIZE} />
      <Text numberOfLines={1} style={styles.name}>
        {fileName}
      </Text>
    </View>
  );
}

const styles = StyleSheet.create((theme) => ({
  ghost: {
    flexDirection: "row",
    alignItems: "center",
    gap: WORKSPACE_TREE_ICON_LABEL_GAP,
    opacity: 0.75,
  },
  name: {
    flexShrink: 1,
    color: theme.colors.foreground,
    fontSize: theme.fontSize.base,
  },
}));
