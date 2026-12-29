import { useMemo } from "react";
import { Text, View } from "react-native";
import type { LinkPressEvent } from "react-native-enriched-markdown";
import { StyleSheet } from "react-native-unistyles";
import { buildInternalLinkRoute } from "@getpaseo/protocol/internal-link";
import { classifyLink } from "@getpaseo/protocol/link-classification";
import { isExternalHref, parseFileProtocolUrl } from "@/assistant-file-links/parse";
import { useFileLink } from "@/assistant-file-links";
import { getIsElectron } from "@/constants/platform";
import { useForgeShorthand } from "@/git/forge-shorthand";
import { markdownLinkSource } from "./source";

function resolveAnchorHref(rawHref: string | undefined): string | undefined {
  if (!rawHref) return undefined;
  if (parseFileProtocolUrl(rawHref) || /^[A-Za-z]:[\\/]/.test(rawHref)) {
    return rawHref;
  }
  const classified = classifyLink(rawHref);
  if (classified.kind === "block") {
    // Blocked schemes and unroutable paseo:// links become inert spans.
    // Non-URL strings (reason === "invalid") stay intact for relative/workspace file paths.
    return classified.reason === "invalid" ? rawHref : undefined;
  }
  if (classified.kind === "internal") {
    // On plain browser Web, rewrite navigable paseo:// links to their in-app route so
    // middle-click opens a new Paseo Web tab instead of launching Desktop. On Electron,
    // keep paseo:// so setWindowOpenHandler routes it through the desktop opener.
    return getIsElectron() ? rawHref : buildInternalLinkRoute(classified.target);
  }
  return rawHref;
}

/** Whether a link to `url` must not lead anywhere. */
export function isBlockedLink(url: string): boolean {
  return resolveAnchorHref(url) === undefined;
}

function matchesLinkDestination(
  text: string | null,
  rawDestination: string | undefined,
  destination: string,
  isWebUrl: boolean,
): boolean {
  const trimmed = text?.trim();
  if (!trimmed) return false;
  if (trimmed === rawDestination || trimmed === destination) return true;
  if (!isWebUrl) return false;
  const classified = classifyLink(trimmed);
  return classified.kind === "web" && classified.url === destination;
}

interface LinkTooltipContent {
  title: string | null;
  destination: string | null;
}

interface LinkTooltipState extends LinkTooltipContent {
  skipTooltip: boolean;
}

function resolveLinkTooltip(input: {
  forgeUrl: string | null | undefined;
  tooltipPath: string | null;
  rawDestination: string | undefined;
  rawTitle: string | undefined;
  visibleText: string | null;
}): LinkTooltipState {
  const { forgeUrl, tooltipPath, rawDestination, rawTitle, visibleText } = input;
  const knownDestination = forgeUrl ?? tooltipPath ?? null;
  // File tokens like `README.md:10` or `C:\Users\Me\App.ts` parse as valid schemes in `new URL`;
  // require `isExternalHref` so unresolved file links do not show a lowercased pseudo-URL.
  const classified =
    !knownDestination && rawDestination && isExternalHref(rawDestination)
      ? classifyLink(rawDestination)
      : null;
  const destination =
    knownDestination ?? (classified && classified.kind !== "block" ? classified.url : null);
  const title = rawTitle?.trim() || null;
  const isWebUrl = classified?.kind === "web";

  if (
    !knownDestination &&
    !title &&
    destination !== null &&
    matchesLinkDestination(visibleText, rawDestination, destination, isWebUrl)
  ) {
    return { skipTooltip: true, title: null, destination: null };
  }

  const showDestination =
    destination !== null && !matchesLinkDestination(title, rawDestination, destination, isWebUrl);

  return {
    skipTooltip: false,
    title,
    destination: showDestination ? destination : null,
  };
}

interface LinkDescription {
  url: string;
  sourceType: LinkPressEvent["sourceType"];
  /** The destination the engine gave the link, when it is not its URL. */
  href?: string;
  title?: string;
  text: string | null;
}

/** Where a link leads, and what its tooltip says about that. */
export function useLinkDestination({ url, sourceType, href = url, title, text }: LinkDescription) {
  const forgeShorthand = useForgeShorthand();
  // A forge reference like `#12` carries its web URL so hover, copy and new-tab opens work.
  const forgeUrl = sourceType === "text" ? forgeShorthand?.resolve(url) : null;
  const { tooltipPath, onHoverIn } = useFileLink(
    forgeUrl ? markdownLinkSource(forgeUrl) : markdownLinkSource(url, sourceType),
  );
  const rawDestination = forgeUrl ?? href;
  const tooltipState = useMemo(
    () =>
      resolveLinkTooltip({
        forgeUrl,
        tooltipPath,
        rawDestination,
        rawTitle: title,
        visibleText: text,
      }),
    [forgeUrl, rawDestination, text, title, tooltipPath],
  );
  const { skipTooltip, title: shownTitle, destination } = tooltipState;
  const hasTooltip = !skipTooltip && (shownTitle !== null || destination !== null);
  return {
    /** Undefined for a link that must not lead anywhere. */
    resolvedHref: resolveAnchorHref(rawDestination),
    /** The text of the link already says where it leads. */
    skipTooltip,
    tooltip: hasTooltip ? { title: shownTitle, destination } : null,
    /** Looks up a path only the host can place. The tooltip fills in when it answers. */
    prefetch: onHoverIn,
  };
}

export function LinkTooltipBody({ title, destination }: LinkTooltipContent) {
  if (title && destination) {
    return (
      <View style={styles.tooltipBody}>
        <Text selectable={false} style={styles.tooltipTitle}>
          {title}
        </Text>
        <Text selectable={false} style={styles.tooltipDestination}>
          {destination}
        </Text>
      </View>
    );
  }
  return (
    <Text selectable={false} style={styles.tooltipPath}>
      {title ?? destination}
    </Text>
  );
}

const styles = StyleSheet.create((theme) => ({
  tooltipBody: {
    gap: theme.spacing[0.5],
  },
  tooltipPath: {
    color: theme.colors.foreground,
    fontSize: theme.fontSize.sm,
    fontWeight: theme.fontWeight.normal,
  },
  tooltipTitle: {
    color: theme.colors.foreground,
    fontSize: theme.fontSize.sm,
    fontWeight: theme.fontWeight.medium,
  },
  tooltipDestination: {
    color: theme.colors.foregroundMuted,
    fontSize: theme.fontSize.sm,
    fontWeight: theme.fontWeight.normal,
  },
}));
