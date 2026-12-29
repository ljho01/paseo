import {
  createContext,
  useCallback,
  useContext,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { View, type LayoutChangeEvent, type ViewStyle } from "react-native";
import {
  CHAT_OUTLINE_GUTTER_INSET,
  CHAT_OUTLINE_MIN_PANEL_WIDTH,
} from "@/agent-stream/chat-outline/geometry";
import { readMeasuredWidth } from "@/hooks/use-container-width";
import { resolveContentMaxWidth, useSettings } from "@/hooks/use-settings";
import { useSessionStore } from "@/stores/session-store";
import { CHAT_COLUMN_BASE_GUTTER, resolveMeasuredChatColumnGutters } from "./gutters";
import type { ChatColumnRailSurfaceProps, ChatOutlineRailState } from "./index";

export type { ChatColumnRailSurfaceProps, ChatOutlineRailState };

const surfaceStyle: ViewStyle = { flex: 1, minWidth: 0, minHeight: 0 };

const DISABLED_CHAT_OUTLINE_RAIL: ChatOutlineRailState = Object.freeze({
  enabled: false,
  inset: 0,
});

const ChatOutlineRailContext = createContext<ChatOutlineRailState>(DISABLED_CHAT_OUTLINE_RAIL);
const ChatColumnRailStyleContext = createContext<ViewStyle | undefined>(undefined);

/** GPUI has no CSS custom properties; `useChatColumnRailStyle` carries the gutters instead. */
export const CHAT_COLUMN_RAIL_DATASET: Record<string, string> | undefined = undefined;

/** Measures the pane and publishes the gutters the outline leaves the chat column. */
export function ChatColumnRailSurface({ serverId, children }: ChatColumnRailSurfaceProps) {
  const surfaceRef = useRef<View>(null);
  // Widths below the minimum lay out alike, so resizing a narrow pane renders nothing.
  const [paneWidth, setPaneWidth] = useState(0);
  const chatOutlineEnabled = useSettings((settings) => settings.chatOutlineEnabled);
  const contentMaxWidth = useSettings(resolveContentMaxWidth);
  const supportsChatOutline = useSessionStore(
    (state) => state.sessions[serverId]?.serverInfo?.features?.agentTimelinePromptIndex === true,
  );
  const updateWidth = useCallback((width: number) => {
    setPaneWidth(width < CHAT_OUTLINE_MIN_PANEL_WIDTH ? 0 : width);
  }, []);
  // The commit has laid the pane out, so the first frame already has its gutters.
  useLayoutEffect(() => {
    surfaceRef.current?.measure((_x, _y, width) => {
      if (width > 0) updateWidth(width);
    });
  }, [updateWidth]);
  const handleLayout = useCallback(
    (event: LayoutChangeEvent) => {
      const width = readMeasuredWidth(event);
      if (width !== null) updateWidth(width);
    },
    [updateWidth],
  );

  const enabled = supportsChatOutline && chatOutlineEnabled;
  const inset = enabled && paneWidth > 0 ? CHAT_OUTLINE_GUTTER_INSET : 0;
  const outlineRail = useMemo<ChatOutlineRailState>(
    () => (enabled ? { enabled, inset } : DISABLED_CHAT_OUTLINE_RAIL),
    [enabled, inset],
  );
  const { paddingLeft, paddingRight } = resolveMeasuredChatColumnGutters({
    gutter: CHAT_COLUMN_BASE_GUTTER,
    outlineInset: inset,
    contentMaxWidth,
    paneWidth,
  });
  const railStyle = useMemo<ViewStyle | undefined>(
    () => (inset > 0 ? { paddingLeft, paddingRight } : undefined),
    [inset, paddingLeft, paddingRight],
  );

  return (
    <ChatOutlineRailContext.Provider value={outlineRail}>
      <ChatColumnRailStyleContext.Provider value={railStyle}>
        <View ref={surfaceRef} style={surfaceStyle} onLayout={handleLayout}>
          {children}
        </View>
      </ChatColumnRailStyleContext.Provider>
    </ChatOutlineRailContext.Provider>
  );
}

export function useChatOutlineRail(): ChatOutlineRailState {
  return useContext(ChatOutlineRailContext);
}

export function useChatColumnRailStyle(): ViewStyle | undefined {
  return useContext(ChatColumnRailStyleContext);
}
