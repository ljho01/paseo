import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type RefObject,
} from "react";
import { DeviceEventEmitter, type View } from "react-native";
import { OPEN, RowMarks, type Marker } from "./markers.gpui";
import { getStreamItemMessageId, type StreamItem } from "@/types/stream";
import { useStableEvent } from "@/hooks/use-stable-event";
import { navigateToAgent } from "@/utils/navigate-to-agent";
import type { Annotation, Binding } from "./contract";
import { getBinding, subscribeBindings } from "./session";
import { selectionPassage, type SelectionEvent } from "./passage";
import { AnnotationPanel, type Action, type Target } from "./panel.gpui";

interface Props {
  scope: string;
  serverId: string;
  agentId: string;
  items: readonly StreamItem[];
  rootRef: RefObject<View | null>;
  active: boolean;
}
export function useAnnotationBinding(serverId: string) {
  const snapshot = useCallback(() => getBinding(serverId), [serverId]);
  return useSyncExternalStore(subscribeBindings, snapshot);
}
interface Markers {
  scope: string;
  byMessage: Map<string, Marker[]>;
}
const MarkerContext = createContext<Markers | null>(null);
export function AnnotationRows({
  scope,
  agentId,
  binding,
  children,
}: {
  scope: string;
  agentId: string;
  binding: Binding | undefined;
  children: React.ReactNode;
}) {
  const subscribe = useCallback(
    (listener: () => void) => binding?.store.subscribe(listener) ?? (() => {}),
    [binding],
  );
  const snapshot = useCallback(() => binding?.store.get(agentId), [binding, agentId]);
  const notes = useSyncExternalStore(subscribe, snapshot);
  const markers = useMemo(() => {
    if (!notes?.length) return null;
    const byMessage = new Map<string, Marker[]>();
    let count = 0;
    for (const note of notes) {
      if (note.agentId !== agentId) continue;
      if (note.status === "pending") count++;
      if (!note.anchor) continue;
      const id = note.anchor.messageId;
      const list = byMessage.get(id) ?? [];
      list.push({ note, number: note.status === "pending" ? count : 0 });
      byMessage.set(id, list);
    }
    return { scope, byMessage };
  }, [notes, scope, agentId]);
  return <MarkerContext.Provider value={markers}>{children}</MarkerContext.Provider>;
}
export function AnnotationMarkers({ item }: { item: StreamItem }) {
  const value = useContext(MarkerContext);
  const markers = value?.byMessage.get(getStreamItemMessageId(item));
  if (!value || !markers?.length) return null;
  return <RowMarks key={item.id} scope={value.scope} row={item.id} markers={markers} />;
}

export function AnnotationLayer(props: Props) {
  const binding = useAnnotationBinding(props.serverId);
  if (!binding || !props.active) return null;
  return (
    <SelectionLayer
      {...props}
      key={JSON.stringify([props.serverId, props.agentId, props.scope])}
      binding={binding}
    />
  );
}
function SelectionLayer({
  scope,
  agentId,
  serverId,
  binding,
  rootRef,
  items,
}: Props & { binding: Binding }) {
  const [current, setCurrent] = useState<(Target & { serial: number }) | null>(null);
  const serial = useRef(0);
  // Focusing the comment field clears the native text selection, not the draft.
  const editing = useRef(false);
  const beginEdit = useCallback(() => {
    editing.current = true;
  }, []);
  const created = useRef<{ serial: number; agentId: string; workspaceId: string } | null>(null);
  const invalidate = useCallback(() => {
    serial.current++;
  }, []);
  const close = useCallback(() => {
    invalidate();
    editing.current = false;
    setCurrent(null);
  }, [invalidate]);
  const place = useStableEvent(
    (passage: Target["passage"], x: number, y: number, note?: Annotation) => {
      const ticket = ++serial.current;
      editing.current = Boolean(note);
      rootRef.current?.measureInWindow((left, top, width, height) => {
        if (ticket !== serial.current || width < 1 || height < 1) return;
        setCurrent({ passage, note, x: x - left, y: y - top, width, height, serial: ticket });
      });
    },
  );
  const selected = useStableEvent((event: SelectionEvent) => {
    if (event.scope !== scope || !binding.agents.has(agentId)) return;
    if (!event.anchorText) {
      if (!current?.note && !editing.current) close();
      return;
    }
    const passage = selectionPassage(event, items, agentId);
    if (!passage) return;
    const y = Math.min(event.startY, event.y);
    const firstX = event.startY <= event.y ? event.startX : event.x;
    const x = Math.abs(event.startY - event.y) < 15 ? (event.startX + event.x) / 2 : firstX;
    place(passage, x, y);
  });
  useEffect(() => {
    close();
    const select = DeviceEventEmitter.addListener("gpuiDesktop:textSelectionChange", selected);
    const open = DeviceEventEmitter.addListener(
      OPEN,
      (event: { scope: string; note: Annotation; x: number; y: number }) => {
        if (event.scope === scope && event.note.agentId === agentId)
          place(event.note, event.x, event.y, event.note);
      },
    );
    return () => {
      invalidate();
      select.remove();
      open.remove();
    };
  }, [agentId, binding, place, scope, selected, invalidate, close]);
  const action = useStableEvent(async (kind: Action, comment: string) => {
    if (!current || getBinding(serverId) !== binding || !binding.agents.has(agentId))
      throw new Error("The conversation is no longer available.");
    const { store, client } = binding;
    const { note, passage } = current;
    if (store.loading) await store.loading;
    const stillOpen = () => getBinding(serverId) === binding && current.serial === serial.current;
    if (!stillOpen()) return;
    if (note) {
      if (kind === "delete") await store.remove(agentId, [note.id]);
      else if (kind === "save" && note.status === "pending") await store.setComment(note, comment);
      return;
    }
    if (kind === "ask") {
      // A failed save can be retried without creating a second chat.
      const target =
        created.current?.serial === current.serial
          ? created.current
          : await binding.startNewChat(client.paseo, {
              sourceAgentId: agentId,
              anchorText: passage.anchorText,
              comment,
            });
      if (getBinding(serverId) !== binding) return;
      created.current = { ...target, serial: current.serial };
      await store.add({ ...passage, comment, agentId: target.agentId, anchor: null });
      if (!stillOpen()) return;
      navigateToAgent({
        serverId,
        workspaceId: target.workspaceId,
        agentId: target.agentId,
        asTab: true,
      });
    } else if (kind === "add") {
      await store.add({ ...passage, comment });
      if (stillOpen())
        void client
          .composers?.({ agentId })[0]
          ?.focus()
          .catch(() => {});
    }
  });
  const closeCurrent = useCallback(() => {
    if (current?.serial === serial.current) close();
  }, [close, current]);
  return current ? (
    <AnnotationPanel
      key={current.serial}
      target={current}
      beginEdit={beginEdit}
      onAction={action}
      close={closeCurrent}
    />
  ) : null;
}
