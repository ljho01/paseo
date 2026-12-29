import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import {
  AnnotationLayer,
  AnnotationRows,
  useAnnotationBinding,
} from "@/plugins/annotations/layer.gpui";
import { Text, View, type LayoutChangeEvent } from "react-native";
import { StyleSheet } from "react-native-unistyles";
import { useTranslation } from "react-i18next";
import { PaneFind, findShortcutPlatform, isFindShortcut, type PaneFindHandle } from "@/pane-find";
import { Button } from "@/components/ui/button";
import { usePaneFocus } from "@/panels/pane-context";
import { useRetainedPanelActive } from "@/components/retained-panel";
import { hasActiveOverlay, subscribeHardwareKeyboard } from "@/keyboard";
import { getHostRuntimeStore } from "@/runtime/host-runtime";
import { planTimelinePromptJump } from "@/timeline/timeline-sync-plan";
import { ChatFindModel, type ChatFindFailure } from "./model";
import { FindTextTargets, FindTextTargetsContext, MessageTextContext } from "./text-targets.gpui";
import type { ChatFindExpansionProps, ChatFindProps } from "./types";
import { createFindViewport } from "./viewport.gpui";

const SelectedMessage = createContext<string | null>(null);
const FAILURE_TEXT: Record<ChatFindFailure, string> = {
  connection: "paneFind.connectionFailure",
  historyChanged: "paneFind.historyChangedFailure",
  reveal: "paneFind.revealFailure",
};
const WIDGET_CLEARANCE_PX = 8;

/** The message chat find has landed on; the list keeps every row of it mounted. */
export function useChatFindSelectedMessageId(): string | null {
  return useContext(SelectedMessage);
}

export function ChatFindExpansion({ messageId, children }: ChatFindExpansionProps) {
  const isSelected = useChatFindSelectedMessageId() === messageId;
  return (
    <MessageTextContext.Provider value={messageId}>
      {children(isSelected)}
    </MessageTextContext.Provider>
  );
}

export function ChatFind({
  agentId,
  serverId,
  epoch,
  rewindSeq,
  items,
  viewportRef,
  revealLoadedMessage,
  visibleMessageIds,
  children,
}: ChatFindProps) {
  const { t } = useTranslation();
  const widget = useRef<PaneFindHandle>(null);
  const rootRef = useRef<View | null>(null);
  const annotationScope = `gpui-selection:${useId()}`;
  const annotation = useAnnotationBinding(serverId);
  const widgetHeight = useRef(0);
  const bindings = useRef({ viewportRef, revealLoadedMessage, visibleMessageIds });
  bindings.current = { viewportRef, revealLoadedMessage, visibleMessageIds };
  const [targets] = useState(() => new FindTextTargets());
  const { isInteractive } = usePaneFocus();
  const active = useRetainedPanelActive();
  const model = useMemo(
    () =>
      new ChatFindModel({
        search(query, cursor) {
          const client = getHostRuntimeStore().getClient(serverId);
          if (!client) return Promise.reject(new Error("Host disconnected"));
          return client.searchAgentTimeline({ agentId, query, cursor });
        },
        load(targetEpoch, seq) {
          return getHostRuntimeStore().fetchAgentTimeline(
            serverId,
            agentId,
            planTimelinePromptJump({ epoch: targetEpoch, seq }),
          );
        },
        ...createFindViewport({
          getBindings: () => bindings.current,
          targets,
          getColors: () => ({
            background: styles.highlight.backgroundColor,
            color: styles.highlight.color,
          }),
          getClearance: () => widgetHeight.current + WIDGET_CLEARANCE_PX,
        }),
      }),
    [agentId, serverId, targets],
  );
  const state = useSyncExternalStore(model.subscribe, model.getSnapshot, model.getSnapshot);
  useEffect(() => {
    model.updateHistory(epoch, items, rewindSeq);
  }, [model, epoch, items, rewindSeq]);
  useEffect(() => () => model.close(), [model]);
  useEffect(() => {
    if (!active) model.close();
  }, [active, model]);
  useEffect(() => {
    if (!active || !isInteractive) return;
    return subscribeHardwareKeyboard((event) => {
      if (event.phase !== "down" || event.isComposing || hasActiveOverlay()) return;
      if (!isFindShortcut(event, findShortcutPlatform())) return;
      model.open();
      widget.current?.focus();
    });
  }, [active, isInteractive, model]);
  const close = useCallback(() => {
    model.close();
    viewportRef.current?.focus?.();
  }, [model, viewportRef]);
  const measureWidget = useCallback((event: LayoutChangeEvent) => {
    widgetHeight.current = event.nativeEvent.layout.height;
  }, []);
  let status = "";
  if (state.phase === "searching") status = t("paneFind.searching");
  else if (state.phase === "loading") status = t("paneFind.loading");
  else if (state.phase === "error") status = t("paneFind.failed");
  else if (state.query.trim())
    status = state.count
      ? t("paneFind.position", { current: state.occurrence + 1, total: state.count })
      : t("paneFind.noMatches");
  return (
    <View
      style={styles.root}
      ref={rootRef}
      nativeID={annotation && active && !state.open ? annotationScope : undefined}
    >
      <AnnotationRows
        scope={annotationScope}
        binding={active && !state.open ? annotation : undefined}
        agentId={agentId}
      >
        <FindTextTargetsContext.Provider value={targets}>
          <SelectedMessage.Provider value={state.selectedItemId}>
            {children}
          </SelectedMessage.Provider>
        </FindTextTargetsContext.Provider>
      </AnnotationRows>
      {annotation && (
        <AnnotationLayer
          serverId={serverId}
          agentId={agentId}
          scope={annotationScope}
          active={active && !state.open}
          items={items}
          rootRef={rootRef}
        />
      )}
      {state.open && (
        <View style={styles.overlay} onLayout={measureWidget} testID="chat-find">
          <PaneFind
            ref={widget}
            query={state.query}
            status={status}
            canNavigate={state.phase === "ready" && state.count > 0}
            onQueryChange={model.setQuery}
            onNext={model.next}
            onPrevious={model.previous}
            onClose={close}
          />
          {state.failure && (
            <View style={styles.error}>
              <Text style={styles.errorText}>{t(FAILURE_TEXT[state.failure])}</Text>
              <Button size="sm" variant="ghost" onPress={model.retry}>
                {t("paneFind.retry")}
              </Button>
            </View>
          )}
        </View>
      )}
    </View>
  );
}
const styles = StyleSheet.create((theme) => ({
  root: { flex: 1, minHeight: 0 },
  overlay: {
    position: "absolute",
    top: theme.spacing[2],
    right: theme.spacing[3],
    zIndex: 10,
    maxWidth: "100%",
  },
  error: {
    flexDirection: "row",
    alignItems: "center",
    padding: theme.spacing[2],
    backgroundColor: theme.colors.surface1,
  },
  errorText: { color: theme.colors.foreground, fontSize: theme.fontSize.sm, flex: 1 },
  highlight: { backgroundColor: theme.colors.statusWarning, color: theme.colors.surface0 },
}));
