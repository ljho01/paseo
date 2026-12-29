import { Pressable, View, type ViewStyle } from "react-native";
import Workflow from "lucide-react-native/icons/workflow";
import { useTranslation } from "react-i18next";
import { StyleSheet } from "react-native-unistyles";
import { HighlightedCodeBlock } from "@/components/highlighted-code-block";
import type { MarkdownFenceRendererProps } from "./types";

interface MermaidSourceViewProps extends Pick<
  MarkdownFenceRendererProps,
  "code" | "inheritedStyles" | "textStyle"
> {
  /** Null when there is no diagram to go back to. */
  onShowDiagram: (() => void) | null;
}

/** A diagram's source, on desktop. */
export function MermaidSourceView({
  code,
  inheritedStyles,
  textStyle,
  onShowDiagram,
}: MermaidSourceViewProps) {
  return (
    <View style={containerStyle}>
      <HighlightedCodeBlock
        code={code}
        language="mermaid"
        inheritedStyles={inheritedStyles}
        textStyle={textStyle}
      />
      {onShowDiagram ? <ShowDiagramButton onPress={onShowDiagram} /> : null}
    </View>
  );
}

/** Goes back to the diagram, in the corner of its source. */
export function ShowDiagramButton({ onPress }: { onPress: () => void }) {
  const { t } = useTranslation();
  return (
    <Pressable
      accessibilityLabel={t("message.diagram.viewDiagram")}
      accessibilityRole="button"
      hitSlop={4}
      onPress={onPress}
      style={styles.button}
    >
      {({ hovered }) => (
        <Workflow size={14} color={hovered ? styles.iconHovered.color : styles.icon.color} />
      )}
    </Pressable>
  );
}

const containerStyle: ViewStyle = { position: "relative" };
const styles = StyleSheet.create((theme) => ({
  button: {
    position: "absolute",
    top: theme.spacing[2],
    right: theme.spacing[2],
    padding: theme.spacing[1],
  },
  icon: { color: theme.colors.foregroundMuted },
  iconHovered: { color: theme.colors.foreground },
}));
