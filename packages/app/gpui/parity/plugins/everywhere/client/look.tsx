/* oxlint-disable react-perf/jsx-no-new-function-as-prop, react-perf/jsx-no-new-object-as-prop -- Written as plugin authors write it. */
import type { PluginTheme } from "@getpaseo/plugin";
import { type ReactNode, useMemo } from "react";
import { Pressable, Text, View } from "react-native";

export function useLook(theme: PluginTheme) {
  return useMemo(
    () =>
      ({
        screen: { flex: 1, padding: 24, gap: 16, backgroundColor: theme.colors.surface0 },
        section: { gap: 8 },
        row: { flexDirection: "row", flexWrap: "wrap", alignItems: "center", gap: 8 },
        heading: { color: theme.colors.foregroundMuted, fontSize: theme.fontSize?.sm ?? 12 },
        text: { color: theme.colors.foreground, fontSize: theme.fontSize?.base ?? 14 },
        muted: { color: theme.colors.foregroundMuted, fontSize: theme.fontSize?.sm ?? 12 },
        card: {
          padding: 12,
          gap: 8,
          borderRadius: 8,
          borderWidth: 1,
          borderColor: theme.colors.border,
          backgroundColor: theme.colors.surface1,
        },
      }) as const,
    [theme],
  );
}

export function Section({
  title,
  theme,
  children,
}: {
  title: string;
  theme: PluginTheme;
  children: ReactNode;
}) {
  const look = useLook(theme);
  return (
    <View style={look.section}>
      <Text style={look.heading}>{title}</Text>
      {children}
    </View>
  );
}

/** A button as plugin authors write one: `Pressable` with a style that follows its state. */
export function PlainButton({
  title,
  theme,
  onPress,
  disabled,
  testID,
}: {
  title: string;
  theme: PluginTheme;
  onPress(): void;
  disabled?: boolean;
  testID?: string;
}) {
  return (
    <Pressable
      accessibilityRole="button"
      disabled={disabled}
      onPress={onPress}
      testID={testID}
      style={(state) => ({
        paddingVertical: 8,
        paddingHorizontal: 12,
        borderRadius: 6,
        borderWidth: 1,
        borderColor: (state as { hovered?: boolean }).hovered
          ? theme.colors.accent
          : theme.colors.border,
        backgroundColor: state.pressed ? theme.colors.surface2 : theme.colors.surface1,
        opacity: disabled ? 0.5 : 1,
      })}
    >
      <Text style={{ color: theme.colors.foreground, fontSize: theme.fontSize?.base ?? 14 }}>
        {title}
      </Text>
    </Pressable>
  );
}
