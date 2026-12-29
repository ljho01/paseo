import { getFileIconSvg } from "@/components/file-icon-svg";
import type { PromptEditorProps, PromptTokenPill } from "@/rich-text";
import type { Theme } from "@/styles/theme";
import { pillAppearance, type PillAppearance } from "./appearance";

// GPUI's text input draws the pills in its text itself, from a description of each.

export const renderPromptToken: PromptEditorProps["renderToken"] = undefined;

/** The input decodes a picture once for each URI. */
const iconUris = new Map<string, string>();

function fileIconUri(fileName: string, size: number): string {
  const svg = getFileIconSvg(fileName);
  const key = `${size} ${svg}`;
  let uri = iconUris.get(key);
  if (uri === undefined) {
    const sized = svg.replace("<svg", `<svg width="${size}" height="${size}"`);
    uri = `data:image/svg+xml;base64,${btoa(sized)}`;
    iconUris.set(key, uri);
  }
  return uri;
}

function describePill(appearance: PillAppearance): PromptTokenPill {
  const { iconSize, iconGap } = appearance;
  const style = {
    backgroundColor: appearance.background,
    selectedBorderColor: appearance.selectedOutline,
    borderRadius: appearance.radius,
    paddingHorizontal: appearance.paddingX,
    height: appearance.height,
  };
  const fileStyle = { ...style, color: appearance.fileColor };
  const commandStyle = { ...style, color: appearance.commandColor };
  return ({ kind, label, title }) =>
    kind === "file"
      ? {
          label,
          tooltip: title,
          icon: { uri: fileIconUri(label, iconSize), size: iconSize, gap: iconGap },
          style: fileStyle,
        }
      : { label, tooltip: title, style: commandStyle };
}

const pills = new WeakMap<Theme, PromptTokenPill>();

/** The same function for the same theme, so that the input reads its tokens again only for another. */
export function promptTokenPill(theme: Theme): PromptTokenPill {
  let pill = pills.get(theme);
  if (!pill) {
    pill = describePill(pillAppearance(theme));
    pills.set(theme, pill);
  }
  return pill;
}
