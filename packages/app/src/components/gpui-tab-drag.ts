import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  type RefObject,
} from "react";
import type { ScrollView, View } from "react-native";
import { focusView, getFocusedView } from "@/keyboard/focused-view.gpui";
import { edgeScrollSpeed } from "./drag-reorder/sortable-layout";
import {
  findTabDropTarget,
  findTabKeyTarget,
  type ArrowKey,
  type Rect,
  type TabDropTarget,
  type WorkspaceTabDragSession,
} from "./workspace-tab-drag-session";

interface Point {
  x: number;
  y: number;
}

/** Where the dragged view was from the pointer when it was picked up, and its size. */
export interface TabDragGrab extends Point {
  width: number;
  height: number;
}

/** dnd-kit starts a drag past 8 px, the renderer at its distance. */
const ACTIVATION_PX = 8.01;
const MAX_FRAME_MS = 50;
/** Views measure where they were before a scroll until it has rested for a moment. */
const SCROLL_MEASURED_MS = 150;
const ARROW_KEYS: readonly string[] = [
  "ArrowLeft",
  "ArrowRight",
  "ArrowUp",
  "ArrowDown",
] satisfies ArrowKey[];
/** What a hidden view measures. */
const EMPTY_RECT: Rect = { left: 0, top: 0, width: 0, height: 0 };

function windowRect(ref: RefObject<View | ScrollView | null>): Rect | null {
  const rect = (ref.current as unknown as Element | null)?.getBoundingClientRect();
  if (!rect || rect.width <= 0 || rect.height <= 0) return null;
  const { left, top, width, height } = rect;
  return { left, top, width, height };
}

/** A tab lifted with the keyboard. The rects are where things were then, less what has scrolled. */
interface KeyDrag {
  source: RefObject<View | null>;
  strip: TabStripScroller | undefined;
  dragged: Rect;
  targets: (TabDropTarget & { strip: TabStripScroller | undefined })[];
  over: TabDropTarget | null;
}

interface TabDragListener {
  /** The pointer picked a tab up, or let go of it. */
  onGrab(grab: TabDragGrab | null): void;
  /** The keyboard lifted a tab, moved it to `place`, or let go of it. */
  onPlace(place: Rect | null): void;
}

/** One tab drag, with the renderer's drag and drop or with the keyboard, and what it is over. */
export class GpuiTabDrag {
  private readonly targets = new Map<RefObject<View | null>, object>();
  private readonly strips = new Set<TabStripScroller>();
  private grab: TabDragGrab | null = null;
  private keyDrag: KeyDrag | null = null;

  constructor(
    private readonly session: WorkspaceTabDragSession,
    private readonly listener: TabDragListener,
  ) {}

  addTarget(ref: RefObject<View | null>, data: object): () => void {
    this.targets.set(ref, data);
    return () => this.targets.delete(ref);
  }

  addStrip(ref: RefObject<ScrollView | null>): () => void {
    const strip = new TabStripScroller(ref);
    this.strips.add(strip);
    return () => {
      strip.stop();
      this.strips.delete(strip);
    };
  }

  start(source: RefObject<View | null>, data: object, pressed: Point): void {
    const rect = windowRect(source);
    if (!rect) return;
    this.cancelKeyDrag();
    const { left, top, width, height } = rect;
    this.grab = { x: left - pressed.x, y: top - pressed.y, width, height };
    for (const strip of this.strips) strip.begin(pressed.x);
    this.listener.onGrab(this.grab);
    this.session.start(data);
  }

  move(pointer: Point): void {
    if (!this.grab) return;
    const over = this.hover(pointer);
    for (const strip of this.strips) {
      strip.follow(pointer.x, over?.rect ?? null, () => this.hover(pointer));
    }
  }

  drop(pointer: Point): void {
    if (this.grab) this.session.release(this.hover(pointer)?.data);
    this.end();
  }

  cancel(): void {
    if (this.grab) this.session.cancel();
    this.end();
  }

  /** Whether the key lifts the tab in `source`, moves it or lets go of it. */
  handleKey(source: RefObject<View | null>, data: object, key: string): boolean {
    const { keyDrag } = this;
    if (!keyDrag) return key === "Enter" && !this.grab && this.lift(source, data);
    if (keyDrag.source !== source) return false;
    if (ARROW_KEYS.includes(key)) {
      this.moveWithKey(keyDrag, key as ArrowKey);
      return true;
    }
    switch (key) {
      case "Enter":
        // The key goes on to press the tab, which selects it where it lands.
        this.dropWithKey(keyDrag);
        return false;
      case "Tab": {
        // The renderer moves focus for this key whether or not a handler prevents it.
        const tab = getFocusedView();
        this.dropWithKey(keyDrag);
        if (tab) requestAnimationFrame(() => focusView(tab));
        return true;
      }
      case "Escape":
        this.cancelKeyDrag();
        return true;
      default:
        return false;
    }
  }

  /** Puts a tab lifted with the keyboard back. With `source`, only the one lifted from there. */
  cancelKeyDrag(source?: RefObject<View | null>): void {
    if (!this.keyDrag || (source && this.keyDrag.source !== source)) return;
    this.keyDrag = null;
    this.session.cancel();
    this.listener.onPlace(null);
  }

  private lift(source: RefObject<View | null>, data: object): boolean {
    const dragged = windowRect(source);
    if (!dragged) return false;
    const targets: KeyDrag["targets"] = [];
    for (const [ref, target] of this.targets) {
      const rect = windowRect(ref);
      const view = ref.current;
      if (!rect || !view) continue;
      targets.push({ data: target, rect, strip: this.stripOf(view) });
    }
    const strip = source.current ? this.stripOf(source.current) : undefined;
    this.keyDrag = { source, strip, dragged, targets, over: null };
    this.session.start(data);
    this.place(this.keyDrag, dragged);
    return true;
  }

  private stripOf(view: View): TabStripScroller | undefined {
    return [...this.strips].find((strip) => strip.contains(view));
  }

  private moveWithKey(keyDrag: KeyDrag, key: ArrowKey): void {
    const { dragged, over, strip, targets } = keyDrag;
    const next = findTabKeyTarget(targets, key, { dragged, over })?.rect;
    if (!next) return;
    const scrolled = strip?.scrollForKey(key, next.left, next.left - dragged.left) ?? 0;
    for (const target of scrolled === 0 ? [] : targets) {
      if (target.strip !== strip) continue;
      target.rect = { ...target.rect, left: target.rect.left - scrolled };
    }
    this.place(keyDrag, { ...dragged, left: next.left - scrolled, top: next.top });
  }

  private place(keyDrag: KeyDrag, dragged: Rect): void {
    keyDrag.dragged = dragged;
    keyDrag.over = findTabDropTarget(keyDrag.targets, null, dragged);
    const { over } = keyDrag;
    this.session.hover(over?.data, over ? { activeRect: dragged, overRect: over.rect } : null);
    this.listener.onPlace(dragged);
  }

  private dropWithKey(keyDrag: KeyDrag): void {
    this.keyDrag = null;
    this.session.release(keyDrag.over?.data);
    this.listener.onPlace(null);
  }

  private end(): void {
    this.grab = null;
    for (const strip of this.strips) strip.stop();
    this.listener.onGrab(null);
  }

  private hover(pointer: Point): TabDropTarget | null {
    const { grab } = this;
    if (!grab) return null;
    const { width, height } = grab;
    const dragged = { left: pointer.x + grab.x, top: pointer.y + grab.y, width, height };
    const targets: TabDropTarget[] = [];
    for (const [ref, data] of this.targets) {
      if (!ref.current) continue;
      const rect = windowRect(ref) ?? EMPTY_RECT;
      let { left } = rect;
      for (const strip of this.strips) left -= strip.unmeasuredScroll(ref.current);
      targets.push({ data, rect: { left, top: rect.top, width: rect.width, height: rect.height } });
    }
    const over = findTabDropTarget(targets, pointer, dragged);
    this.session.hover(over?.data, over ? { activeRect: dragged, overRect: over.rect } : null);
    return over;
  }
}

/** Scrolls an overflowing tab strip while a tab is held at its edge, or a key takes one past it. */
class TabStripScroller {
  private pointer = 0;
  private moved = { up: false, down: false };
  private overStrip = false;
  private onScroll: (() => void) | null = null;
  private frame: number | null = null;
  private last = 0;
  private offset = 0;

  constructor(private readonly ref: RefObject<ScrollView | null>) {}

  begin(pointer: number): void {
    this.pointer = pointer;
    this.moved = { up: false, down: false };
  }

  /** `over` is the target under the pointer: only the strip it lies in scrolls. */
  follow(pointer: number, over: Rect | null, onScroll: () => void): void {
    this.moved.up ||= pointer < this.pointer;
    this.moved.down ||= pointer > this.pointer;
    this.pointer = pointer;
    this.onScroll = onScroll;
    const strip = windowRect(this.ref);
    this.overStrip =
      strip !== null &&
      over !== null &&
      over.top >= strip.top - 1 &&
      over.top + over.height <= strip.top + strip.height + 1 &&
      over.left < strip.left + strip.width &&
      over.left + over.width > strip.left;
    if (this.frame !== null || !this.overStrip) return;
    this.offset = this.measuredOffset() + this.unmeasured();
    this.last = performance.now();
    this.frame = requestAnimationFrame(this.step);
  }

  stop(): void {
    if (this.frame !== null) cancelAnimationFrame(this.frame);
    this.frame = null;
    this.overStrip = false;
  }

  contains(view: View): boolean {
    const strip = this.ref.current as unknown as Node | null;
    return strip?.contains(view as unknown as Node) ?? false;
  }

  /** How far `view` has scrolled from where it measures. 0 for a view outside this strip. */
  unmeasuredScroll(view: View): number {
    return this.contains(view) ? this.unmeasured() : 0;
  }

  /**
   * Scrolls for a key that takes a tab by `by` to `left`, as dnd-kit does: from the middle of the
   * strip on the strip moves under the tab. Returns how far it scrolls.
   */
  scrollForKey(key: ArrowKey, left: number, by: number): number {
    const strip = windowRect(this.ref);
    const content = this.content();
    if (!strip || !content) return 0;
    const middle = strip.left + strip.width / 2;
    const past = key === "ArrowRight" ? left > middle : key === "ArrowLeft" && left < middle;
    if (!past) return 0;
    const offset = this.measuredOffset() + this.unmeasured();
    const end = Math.max(0, content.width - strip.width);
    const next = Math.min(end, Math.max(0, offset + by));
    if (next === offset) return 0;
    this.offset = next;
    this.last = performance.now();
    this.ref.current?.scrollTo({ x: next, animated: false });
    return next - offset;
  }

  private unmeasured(): number {
    if (performance.now() - this.last > SCROLL_MEASURED_MS) return 0;
    return this.offset - this.measuredOffset();
  }

  private measuredOffset(): number {
    const strip = windowRect(this.ref);
    const content = this.content();
    return strip && content ? strip.left - content.left : 0;
  }

  private content(): DOMRect | undefined {
    return (this.ref.current as unknown as Element | null)?.children[0]?.getBoundingClientRect();
  }

  private readonly step = (): void => {
    this.frame = null;
    const strip = windowRect(this.ref);
    const content = this.content();
    if (!this.overStrip || !strip || !content) return;
    const now = performance.now();
    const elapsed = Math.min(now - this.last, MAX_FRAME_MS);
    this.last = now;
    const viewport = { top: strip.left, height: strip.width };
    const speed = edgeScrollSpeed(viewport, this.pointer, this.moved);
    const end = Math.max(0, content.width - strip.width);
    const next = Math.min(end, Math.max(0, this.offset + speed * elapsed));
    if (next === this.offset) return;
    this.offset = next;
    this.ref.current?.scrollTo({ x: next, animated: false });
    this.onScroll?.();
    this.frame = requestAnimationFrame(this.step);
  };
}

export const GpuiTabDragContext = createContext<GpuiTabDrag | null>(null);

interface DragEvent {
  nativeEvent: { pageX: number; pageY: number };
}
interface DragStartEvent {
  nativeEvent: { startX: number; startY: number };
}
interface DragEndEvent {
  nativeEvent: DragEvent["nativeEvent"] & { cancelled: boolean };
}

const pointerOf = ({ nativeEvent }: DragEvent) => ({ x: nativeEvent.pageX, y: nativeEvent.pageY });

/** Props that let the view in `ref` be dragged, carrying `data`. */
export function useDragSource(ref: RefObject<View | null>, data: object | undefined) {
  const drag = useContext(GpuiTabDragContext);
  const dragging = useRef(false);

  const onDragStart = useCallback(
    ({ nativeEvent }: DragStartEvent) => {
      if (!data) return;
      dragging.current = true;
      drag?.start(ref, data, { x: nativeEvent.startX, y: nativeEvent.startY });
    },
    [data, drag, ref],
  );
  const onDrag = useCallback((event: DragEvent) => drag?.move(pointerOf(event)), [drag]);
  const onDragEnd = useCallback(
    (event: DragEndEvent) => {
      dragging.current = false;
      if (event.nativeEvent.cancelled) drag?.cancel();
      else drag?.drop(pointerOf(event));
    },
    [drag],
  );
  // A view removed mid-drag gets no drag end.
  useEffect(
    () => () => {
      if (dragging.current) drag?.cancel();
    },
    [drag],
  );

  return useMemo(
    () => ({
      draggable: data !== undefined,
      dragDistance: ACTIVATION_PX,
      onDragStart,
      onDrag,
      onDragEnd,
    }),
    [data, onDragStart, onDrag, onDragEnd],
  );
}

interface TabKeyEvent {
  nativeEvent: { key: string };
  preventDefault(): void;
}

/**
 * Listeners that let the control in the view of `ref` be moved with the keyboard, carrying `data`:
 * Enter lifts it, the arrow keys move it, and Enter or Tab drops it.
 */
export function useKeyDragSource(ref: RefObject<View | null>, data: object | undefined) {
  const drag = useContext(GpuiTabDragContext);
  useEffect(() => () => drag?.cancelKeyDrag(ref), [drag, ref]);
  return useMemo(() => {
    if (!drag || !data) return undefined;
    return {
      onKeyDown: (event: TabKeyEvent) => {
        if (drag.handleKey(ref, data, event.nativeEvent.key)) event.preventDefault();
      },
      onBlur: () => drag.cancelKeyDrag(ref),
    };
  }, [data, drag, ref]);
}

/** Lets the view in `ref` take drags, naming itself with `data`. */
export function useDropTarget(ref: RefObject<View | null>, data: object | undefined): void {
  const drag = useContext(GpuiTabDragContext);
  useEffect(() => (data ? drag?.addTarget(ref, data) : undefined), [data, drag, ref]);
}

/** Scrolls the tab strip in `ref` while a tab is held at its edge. */
export function useDragEdgeScroll(ref: RefObject<ScrollView | null>, enabled: boolean): void {
  const drag = useContext(GpuiTabDragContext);
  useEffect(() => (enabled ? drag?.addStrip(ref) : undefined), [drag, enabled, ref]);
}
