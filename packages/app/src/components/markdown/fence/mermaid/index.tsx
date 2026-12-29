import { useContext } from "react";
import { withUnistyles } from "react-native-unistyles";
import type { Theme } from "@/styles/theme";
import { MarkdownStreamingContext } from "../../streaming-context";
import { MermaidFenceHost } from "./host";
import type { MarkdownFenceRendererProps } from "./types";
export { splitMermaidFences } from "./segments";
const ThemedHost = withUnistyles(MermaidFenceHost);
const styles = (theme: Theme) => ({
  inheritedStyles: {
    color: theme.colors.foreground,
    fontFamily: theme.fontFamily.mono,
    fontSize: theme.fontSize.code,
  },
  textStyle: { backgroundColor: theme.colors.surface2, padding: 12, borderRadius: 8 },
});
export function MermaidFence({ code, room }: Pick<MarkdownFenceRendererProps, "code" | "room">) {
  const streaming = useContext(MarkdownStreamingContext);
  const phase = streaming ? "streaming" : "complete";
  return <ThemedHost code={code} phase={phase} room={room} uniProps={styles} />;
}
