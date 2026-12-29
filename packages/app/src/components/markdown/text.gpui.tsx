import { useContext, useEffect, useMemo, useRef, useState, type ComponentProps } from "react";
import { processColor, StyleSheet as RNStyleSheet, View } from "react-native";
import * as Clipboard from "expo-clipboard";
import {
  codeTokensKey,
  encodeCodeTokens,
  EnrichedMarkdownText,
  type CodeToken,
  type DesktopOptions,
  type HoveredBlock,
  type HoveredLink,
} from "react-native-enriched-markdown";
import { withUnistyles } from "react-native-unistyles";
import { useTranslation } from "react-i18next";
import type { HighlightToken } from "@getpaseo/highlight/themes";
import { useMarkdownFindProps } from "@/agent-stream/chat-find/markdown-text.gpui";
import { MessageTextContext } from "@/agent-stream/chat-find/text-targets.gpui";
import { fenceLanguageToExtension } from "@/components/highlighted-code-block";
import { smallIconButtonChromeFrameSize } from "@/components/ui/icon-button-chrome";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useIsCompactFormFactor } from "@/constants/layout";
import { useRevealsWithoutHover } from "@/hooks/hover-reveal";
import { useStableEvent } from "@/hooks/use-stable-event";
import type { Theme } from "@/styles/theme";
import { BORDER_RADIUS, SPACING } from "@/styles/theme";
import { tokenizeToLines, useHighlightEngine } from "@/utils/highlight-cache";
import { writeClipboardContent } from "@/utils/rich-clipboard";
import { getDefaultMarkdownClipboardEnvironment } from "@/utils/rich-clipboard-default-environment";
import {
  BlockCopyButton,
  blockCopyFrameInset,
  blockCopyGlyphInset,
  blockCopyRoom,
  type BlockCopyButtonHandle,
} from "./block-copy-button";
import { scanCodeFences, type CodeFence } from "./code-fences";
import { MermaidFence } from "./fence/mermaid";
import { useFenceRooms } from "./fence-rooms.gpui";
import { useLinkMenuLongPress } from "./link-menu";
import { isBlockedLink, LinkTooltipBody, useLinkDestination } from "./link-destination";
import { scanLinkDestinations } from "./link-destinations";
import { PENDING_MARKDOWN_LINK } from "./streaming";
import type { MarkdownTextProps } from "./text";

const COPY_GLYPH_INSET = blockCopyGlyphInset({ spacing: SPACING });
/** The focus ring is inside the button, as on every icon button. */
const COPY_RING_OFFSET = -2;
/** Chromium's own border for a checkbox. */
const CHECKBOX_BORDER = "#767676";
const SCROLLBAR_OPACITY = 0.4;
const INERT_LINKS = [PENDING_MARKDOWN_LINK];
const LINK_TOOLTIP_DELAY_MS = 400;
/** Long enough for the pointer to get from a block onto the control over it. */
const BLOCK_LEAVE_DELAY_MS = 80;

type EnrichedMarkdownTextProps = ComponentProps<typeof EnrichedMarkdownText>;

interface PaintedMarkdownProps extends EnrichedMarkdownTextProps {
  imageSizes?: DesktopOptions["imageSizes"];
  imageSources?: DesktopOptions["imageSources"];
  isFollowed?: boolean;
  scrollbarColor: number;
}

/**
 * The Markdown of the desktop app. The native view paints it like the web renderers do, and the
 * controls those renderers put over the text sit on top of it here.
 */
export function MarkdownText({ uniProps, ...props }: MarkdownTextProps) {
  const desktopUniProps = useMemo(() => toDesktopUniProps(uniProps), [uniProps]);
  return <ThemedPaintedMarkdown {...props} uniProps={desktopUniProps} />;
}

type UniProps = NonNullable<MarkdownTextProps["uniProps"]>;

function toDesktopUniProps(uniProps: MarkdownTextProps["uniProps"]): UniProps {
  return (theme, runtime) => {
    const props = uniProps?.(theme, runtime);
    const style = props?.markdownStyle;
    return {
      ...props,
      markdownStyle: {
        ...style,
        // A web code block has no border, and lines as high as its font makes them.
        codeBlock: { ...style?.codeBlock, borderWidth: 0, lineHeight: 0 },
        taskList: { ...style?.taskList, borderColor: CHECKBOX_BORDER },
      },
    };
  };
}

function PaintedMarkdown({
  imageSizes,
  imageSources,
  isFollowed,
  scrollbarColor,
  ...props
}: PaintedMarkdownProps) {
  const { t } = useTranslation();
  const compact = useIsCompactFormFactor();
  const revealsWithoutHover = useRevealsWithoutHover();
  const codeTokens = useCodeTokens(props.markdown);
  const inertLinks = useInertLinks(props.markdown);
  const messageId = useContext(MessageTextContext);
  const { embeds, fences, placeFences, measure } = useFenceRooms(props.markdown, "mermaid");
  const desktop = useMemo<DesktopOptions>(() => {
    const room: { paddingTop?: number; paddingRight?: number } = blockCopyRoom(
      compact,
      COPY_GLYPH_INSET,
    );
    return {
      controlRoom: { top: room.paddingTop, right: room.paddingRight },
      wrapCode: true,
      codeTokens,
      inertLinks,
      allBlocks: revealsWithoutHover,
      imageSizes,
      imageSources,
      copyGroup: messageId ?? undefined,
      isFollowed,
      scrollbarColor,
      blockControls: {
        codeLabel: t("message.actions.copyCode"),
        quoteLabel: t("message.actions.copyQuote"),
        size: smallIconButtonChromeFrameSize(compact),
        inset: blockCopyFrameInset(compact, COPY_GLYPH_INSET),
        radius: BORDER_RADIUS.md,
        ringOffset: COPY_RING_OFFSET,
      },
      embeds,
    };
  }, [
    codeTokens,
    compact,
    embeds,
    imageSizes,
    imageSources,
    inertLinks,
    isFollowed,
    messageId,
    revealsWithoutHover,
    scrollbarColor,
    t,
  ]);
  const linkMenuGestures = useLinkMenuLongPress(props.markdown);
  const findProps = useMarkdownFindProps();
  const [link, setLink] = useState<HoveredLink | null>(null);
  const { blocks, reportBlocks, holdBlock, pressBlock } = useHoveredBlocks();
  const reportAllBlocks = useStableEvent((reported: readonly HoveredBlock[]) => {
    placeFences(reported.filter(({ kind }) => kind === "embed"));
    reportBlocks(reported.filter(({ kind }) => kind !== "embed"));
  });
  return (
    <View onLayout={measure}>
      <EnrichedMarkdownText
        {...props}
        {...linkMenuGestures}
        {...findProps}
        desktop={desktop}
        onLinkHover={setLink}
        onBlockHover={reportAllBlocks}
        onBlockPress={pressBlock}
      />
      {blocks.map((shown) => (
        <BlockControl key={shown.block.id} {...shown} onHold={holdBlock} />
      ))}
      {fences.map(({ place, code, room }) => (
        <MermaidFence key={place} code={code} room={room} />
      ))}
      {link ? <LinkTooltip key={`${link.x}:${link.y}:${link.url}`} link={link} /> : null}
    </View>
  );
}

const ThemedPaintedMarkdown = withUnistyles(PaintedMarkdown, (theme: Theme) => ({
  scrollbarColor: withOpacity(theme.colors.foregroundExtraMuted, SCROLLBAR_OPACITY),
}));

function withOpacity(color: string, opacity: number): number {
  const argb = Number(processColor(color) ?? 0) >>> 0;
  const alpha = Math.round((argb >>> 24) * opacity);
  return ((alpha << 24) | (argb & 0xffffff)) >>> 0;
}

/** The destinations whose text is not a link: it must not lead there. */
function useInertLinks(markdown: string): readonly string[] {
  return useMemo(() => {
    const blocked = scanLinkDestinations(markdown).filter(isBlockedLink);
    return blocked.length > 0 ? [...INERT_LINKS, ...blocked] : INERT_LINKS;
  }, [markdown]);
}

function* flattenTokens(lines: HighlightToken[][]): Generator<CodeToken> {
  for (const [index, line] of lines.entries()) {
    if (index > 0) yield { text: "\n", role: null };
    for (const { text, style } of line) yield { text, role: style };
  }
}

/** The app's own highlighting of the fences, so code has the colours it has everywhere else. */
function useCodeTokens(markdown: string): Record<string, string> {
  const fences = useMemo(() => scanCodeFences(markdown), [markdown]);
  const engine = useHighlightEngine({ enabled: fences.length > 0 });
  return useMemo(() => (engine ? encodeFences(fences) : {}), [engine, fences]);
}

function encodeFences(fences: readonly CodeFence[]): Record<string, string> {
  const tokens: Record<string, string> = {};
  for (const { info, code } of fences) {
    const lines = tokenizeToLines(code, fenceLanguageToExtension(info));
    if (lines) tokens[codeTokensKey(code)] = encodeCodeTokens(flattenTokens(lines));
  }
  return tokens;
}

interface ShownBlock {
  block: HoveredBlock;
  visible: boolean;
  /** How often the keyboard or assistive technology pressed the control. */
  presses: number;
}

function shownBlocks(
  before: readonly ShownBlock[],
  reported: readonly HoveredBlock[],
  held: number | null,
  isSettled: boolean,
): readonly ShownBlock[] {
  const ids = new Set(reported.map(({ id }) => id));
  const presses = new Map(before.map((shown) => [shown.block.id, shown.presses]));
  const rest = before.flatMap((shown) => {
    if (ids.has(shown.block.id)) return [];
    const visible = shown.block.id === held || (shown.visible && !isSettled);
    return visible || reported.length === 0 ? [{ ...shown, visible }] : [];
  });
  const shown = reported.map((block) => ({
    block,
    visible: true,
    presses: presses.get(block.id) ?? 0,
  }));
  return [...rest, ...shown];
}

/**
 * The blocks to put a control on: those under the pointer, and one whose control has the focus. A
 * control stays up while the pointer is on it, although it covers the block there, and stays mounted
 * after the pointer left so its copied mark can run out.
 */
function useHoveredBlocks() {
  const [blocks, setBlocks] = useState<readonly ShownBlock[]>([]);
  const reported = useRef<readonly HoveredBlock[]>([]);
  const held = useRef<number | null>(null);
  const settling = useRef<ReturnType<typeof setTimeout> | null>(null);
  useEffect(
    () => () => {
      if (settling.current) clearTimeout(settling.current);
    },
    [],
  );

  const update = useStableEvent((isSettled: boolean) => {
    setBlocks((before) => shownBlocks(before, reported.current, held.current, isSettled));
  });
  const change = useStableEvent(() => {
    update(false);
    if (settling.current) clearTimeout(settling.current);
    settling.current = setTimeout(() => update(true), BLOCK_LEAVE_DELAY_MS);
  });
  const reportBlocks = useStableEvent((next: readonly HoveredBlock[]) => {
    reported.current = next;
    change();
  });
  const holdBlock = useStableEvent((id: number, isHeld: boolean) => {
    if (!isHeld && held.current !== id) return;
    held.current = isHeld ? id : null;
    change();
  });
  const pressBlock = useStableEvent((pressed: HoveredBlock) => {
    setBlocks((before) => {
      const shown = before.find(({ block }) => block.id === pressed.id);
      const rest = before.filter((other) => other !== shown);
      const { visible, presses } = shown ?? { visible: false, presses: 0 };
      return [...rest, { block: pressed, visible, presses: presses + 1 }];
    });
  });
  return { blocks, reportBlocks, holdBlock, pressBlock };
}

function BlockControl({
  block,
  visible,
  presses,
  onHold,
}: ShownBlock & { onHold: (id: number, isHeld: boolean) => void }) {
  const { t } = useTranslation();
  const { id, kind, text, html = "", focused = false, x, y, width, height } = block;
  const frame = useMemo(
    () => [styles.block, { left: x, top: y, width, height }],
    [x, y, width, height],
  );
  const hold = useStableEvent(() => onHold(id, true));
  const release = useStableEvent(() => onHold(id, false));
  const button = useRef<BlockCopyButtonHandle>(null);
  useEffect(() => {
    if (presses > 0) button.current?.press();
  }, [presses]);
  const copy = useStableEvent(async () => {
    if (!text) return false;
    if (kind === "code") return Clipboard.setStringAsync(text);
    return writeClipboardContent(
      { plainText: text, html: `<meta charset="utf-8">${html}` },
      getDefaultMarkdownClipboardEnvironment(),
    );
  });
  return (
    <View
      style={frame}
      pointerEvents="box-none"
      // The view under it has the control's place in the tab order and for assistive technology.
      aria-hidden
      onPointerEnter={visible ? hold : undefined}
      onPointerLeave={release}
    >
      <BlockCopyButton
        ref={button}
        onCopy={copy}
        visible={visible}
        standsFocused={focused}
        label={kind === "code" ? t("message.actions.copyCode") : t("message.actions.copyQuote")}
      />
    </View>
  );
}

/** Where a link leads, over its text. Mounted while the pointer or the focus is on the link. */
function LinkTooltip({ link }: { link: HoveredLink }) {
  const { url, sourceType, title, text, x, y, width, height, focused } = link;
  const { tooltip, prefetch } = useLinkDestination({
    url,
    sourceType,
    title: title || undefined,
    text: text || null,
  });
  const [open, setOpen] = useState(false);
  const show = useStableEvent(() => setOpen(true));
  useEffect(() => {
    prefetch?.();
    // As on a tooltip's own trigger, only the pointer waits.
    const timer = setTimeout(show, focused ? 0 : LINK_TOOLTIP_DELAY_MS);
    return () => clearTimeout(timer);
  }, [focused, prefetch, show]);
  const frame = useMemo(
    () => [styles.block, { left: x, top: y, width, height }],
    [x, y, width, height],
  );
  if (!tooltip) return null;
  return (
    <Tooltip open={open}>
      <TooltipTrigger asChild>
        <View style={frame} pointerEvents="none" collapsable={false} />
      </TooltipTrigger>
      <TooltipContent side="top" align="start" maxWidth={520}>
        <LinkTooltipBody {...tooltip} />
      </TooltipContent>
    </Tooltip>
  );
}

const styles = RNStyleSheet.create({
  block: { position: "absolute" },
});
