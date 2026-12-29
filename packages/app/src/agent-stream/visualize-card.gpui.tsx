import { useCallback, useMemo, useState, type ReactNode } from "react";
import type { HtmlFrameErrorEvent } from "@/html-frame/types";
import { withUnistyles } from "react-native-unistyles";
import { useRetainedPanelActive } from "@/components/retained-panel";
import { HtmlFrame } from "@/html-frame";
import type { Theme } from "@/styles/theme";

interface Props {
  code: string;
  children: ReactNode;
}

/** Only the widget runs in the isolated page. No network origins or host commands are granted. */
function Widget({ code, children, theme }: Props & { theme?: Theme }) {
  const active = useRetainedPanelActive();
  const [failed, setFailed] = useState<string | null>(null);
  const html = useMemo(() => {
    if (!theme) return code;
    const { colors, colorScheme } = theme;
    const variables = {
      "text-primary": colors.foreground,
      "text-secondary": colors.foregroundMuted,
      "text-tertiary": colors.foregroundExtraMuted,
      "background-primary": colors.surface0,
      "background-secondary": colors.surface1,
      "background-tertiary": colors.surface2,
      "border-primary": colors.border,
      "border-secondary": colors.border,
      "border-tertiary": colors.border,
      "text-info": colors.accent,
      "text-success": colors.success,
      "text-danger": colors.destructive,
    };
    const palette = Object.entries(variables)
      .filter(([, color]) => /^#[\da-f]{3,8}$|^rgba?\([\d., %]+\)$/i.test(color))
      .map(([name, color]) => `--color-${name}:${color};`)
      .join("");
    return `<style>:root{color-scheme:${colorScheme};${palette}
      --font-sans:system-ui,sans-serif;--font-mono:ui-monospace,monospace;
      --border-radius-md:8px;--border-radius-lg:12px;--border-radius-xl:16px}
      body{margin:0;color:var(--color-text-primary);font:14px/1.5 var(--font-sans)}
      body>svg{display:block;max-width:100%;height:auto}button,input,select{font:inherit}
      </style>${code}`;
  }, [code, theme]);
  const onError = useCallback(
    ({ type }: HtmlFrameErrorEvent) => {
      if (type === "navigation" || type === "load" || type === "script") setFailed(html);
    },
    [html],
  );
  if (failed === html) return children;
  return (
    <HtmlFrame testID="codex-visualize-widget" html={html} active={active} onError={onError} />
  );
}

const ThemedWidget = withUnistyles(Widget);
const mapTheme = (theme: Theme) => ({ theme });

export function VisualizeCard(props: Props) {
  return <ThemedWidget {...props} uniProps={mapTheme} />;
}
