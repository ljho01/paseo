import { composerLineHeight } from "@/composer/line-height";
import type { Theme } from "@/styles/theme";

/** What every platform's pill looks like, whoever draws it. */
export interface PillAppearance {
  /** Composer line height minus 2 px, so a line with a pill is as tall as a line without. */
  height: number;
  background: string;
  fileColor: string;
  commandColor: string;
  selectedOutline: string;
  paddingX: number;
  iconGap: number;
  iconSize: number;
  radius: number;
}

export function pillAppearance(theme: Theme): PillAppearance {
  return {
    height: composerLineHeight(theme) - 2,
    background: theme.colors.surface2,
    fileColor: theme.colors.foreground,
    commandColor: theme.colors.accentBright,
    selectedOutline: theme.colors.borderFocus,
    paddingX: theme.spacing[1],
    iconGap: theme.spacing[1],
    iconSize: theme.iconSize.xs,
    radius: theme.borderRadius.base,
  };
}
