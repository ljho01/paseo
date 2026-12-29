import type { RefObject } from "react";
import type { ScrollView, View } from "react-native";
import { closestRow, edgeScrollSpeed, sortedOffset, type RowBox } from "./sortable-layout";

interface Point {
  x: number;
  y: number;
}

export interface SortableDragListener {
  /** The rows in the order they are shown. */
  ids: readonly string[];
  /** What scrolls when the drag reaches an edge. */
  scroll: RefObject<ScrollView | null> | null;
  onStart(id: string): void;
  /** The dragged row is `offset` from its place. */
  onFollow(id: string, offset: number): void;
  /** Another row, or the dragged row under the keyboard, belongs `offset` from its place. */
  onDisplace(id: string, offset: number): void;
  /** The drag ended over `overId`, or was cancelled when that is null. */
  onEnd(id: string, overId: string | null): void;
}

interface Active {
  id: string;
  ids: readonly string[];
  boxes: RowBox[];
  index: number;
  over: number;
  /** The dragged row's height now. */
  height: number;
  /** Where the pointer was when the row lifted. Null when the keyboard moves the row. */
  origin: Point | null;
  pointer: Point | null;
  moved: { up: boolean; down: boolean };
  scroller: Scroller | null;
}

const ACTIVATION_PX = 6;
const MAX_FRAME_MS = 50;

/** One list's drag: which row moves, which row it is over, and the scrolling at the edges. */
export class SortableDrag {
  private readonly boxes = new Map<string, RowBox>();
  private pressed: { id: string; at: Point } | null = null;
  private active: Active | null = null;

  constructor(public listener: SortableDragListener) {}

  setBox(id: string, box: RowBox): void {
    this.boxes.set(id, box);
    const { active } = this;
    if (active?.id === id && active.height !== box.height) {
      this.displace(active, active.over, box.height);
    }
  }

  removeBox(id: string): void {
    this.boxes.delete(id);
  }

  press(id: string, at: Point): void {
    this.pressed = { id, at };
  }

  shouldStart(id: string, at: Point): boolean {
    if (this.active || this.pressed?.id !== id) return false;
    const { x, y } = this.pressed.at;
    return Math.hypot(at.x - x, at.y - y) > ACTIVATION_PX;
  }

  start(id: string, at: Point): void {
    if (this.pressed?.id !== id) return;
    const origin = this.pressed.at;
    this.pressed = null;
    if (!this.lift(id, origin)) return;
    this.move(at);
  }

  move(at: Point): void {
    const { active } = this;
    if (!active?.origin) return;
    const before = active.pointer?.y ?? active.origin.y;
    active.pointer = at;
    active.moved.up ||= at.y < before;
    active.moved.down ||= at.y > before;
    active.scroller?.sync();
    this.follow(active);
    active.scroller?.run();
  }

  drop(): void {
    const { active } = this;
    if (active) this.end(active.ids[active.over]);
  }

  cancel(): void {
    this.end(null);
  }

  /** Picks up, moves and drops row `id` from the keyboard. True when the key was for the drag. */
  handleKey(id: string, key: string): boolean {
    const { active } = this;
    if (!active) return (key === " " || key === "Enter") && this.lift(id, null);
    if (active.id !== id || active.origin) return false;
    switch (key) {
      case " ":
      case "Enter":
        this.drop();
        return true;
      case "ArrowUp":
      case "ArrowDown": {
        const next = active.over + (key === "ArrowUp" ? -1 : 1);
        if (next >= 0 && next < active.ids.length) {
          this.setOver(active, next);
          this.listener.onDisplace(
            id,
            sortedOffset(active.boxes, active.index, active.index, next),
          );
        }
        return true;
      }
      default:
        return false;
    }
  }

  private lift(id: string, origin: Point | null): boolean {
    const { ids, scroll } = this.listener;
    const boxes = ids.flatMap((row) => this.boxes.get(row) ?? []);
    const index = ids.indexOf(id);
    if (index < 0 || boxes.length !== ids.length) return false;
    const active: Active = {
      id,
      ids,
      boxes,
      index,
      over: index,
      height: boxes[index].height,
      origin,
      pointer: null,
      moved: { up: false, down: false },
      scroller: null,
    };
    if (origin && scroll?.current) {
      active.scroller = new Scroller(scroll.current, {
        speed: (viewport) =>
          active.pointer ? edgeScrollSpeed(viewport, active.pointer.y, active.moved) : 0,
        onScroll: () => this.follow(active),
      });
    }
    this.active = active;
    this.listener.onStart(id);
    return true;
  }

  private follow(active: Active): void {
    if (this.active !== active || !active.origin || !active.pointer) return;
    const offset = active.pointer.y - active.origin.y + (active.scroller?.distance ?? 0);
    this.listener.onFollow(active.id, offset);
    this.setOver(active, closestRow(active.boxes, active.index, offset));
  }

  private setOver(active: Active, over: number): void {
    if (over !== active.over) this.displace(active, over, active.height);
  }

  private displace(active: Active, over: number, height: number): void {
    const { boxes, index, ids } = active;
    ids.forEach((id, row) => {
      if (row === index) return;
      const offset = sortedOffset(boxes, row, index, over, height);
      if (offset !== sortedOffset(boxes, row, index, active.over, active.height)) {
        this.listener.onDisplace(id, offset);
      }
    });
    active.over = over;
    active.height = height;
  }

  private end(overId: string | null): void {
    const { active } = this;
    this.pressed = null;
    this.active = null;
    if (!active) return;
    active.scroller?.stop();
    this.listener.onEnd(active.id, overId);
  }
}

/** Scrolls a view while a drag is at its edge, and says how far it has scrolled since the start. */
class Scroller {
  /** How far the content has scrolled down since the drag began. */
  distance = 0;
  private viewport: RowBox | null = null;
  private contentTop = 0;
  private limits = { up: 0, down: 0 };
  private frame: number | null = null;
  private last = 0;

  constructor(
    private readonly view: ScrollView,
    private readonly drag: { speed: (viewport: RowBox) => number; onScroll: () => void },
  ) {
    const host = view as unknown as View;
    host.measureInWindow((_x, top, _width, height) => {
      this.measureContent((contentTop, contentHeight) => {
        const scrolled = top - contentTop;
        this.viewport = { top, height };
        this.contentTop = contentTop;
        this.limits = { up: -scrolled, down: Math.max(0, contentHeight - height - scrolled) };
      });
    });
  }

  /** Takes over what the wheel scrolled meanwhile. */
  sync(): void {
    if (!this.viewport || this.frame !== null) return;
    this.measureContent((top) => {
      this.distance = this.contentTop - top;
    });
  }

  run(): void {
    if (this.frame !== null || !this.viewport || this.drag.speed(this.viewport) === 0) return;
    this.last = performance.now();
    this.frame = requestAnimationFrame(this.step);
  }

  stop(): void {
    if (this.frame !== null) cancelAnimationFrame(this.frame);
    this.frame = null;
  }

  private readonly step = (): void => {
    this.frame = null;
    if (!this.viewport) return;
    const now = performance.now();
    const elapsed = Math.min(now - this.last, MAX_FRAME_MS);
    this.last = now;
    const speed = this.drag.speed(this.viewport);
    const next = Math.min(
      this.limits.down,
      Math.max(this.limits.up, this.distance + speed * elapsed),
    );
    if (next === this.distance) return;
    this.distance = next;
    this.view.scrollTo({ y: next - this.limits.up, animated: false });
    this.drag.onScroll();
    this.frame = requestAnimationFrame(this.step);
  };

  private measureContent(done: (top: number, height: number) => void): void {
    // React Native's ScrollView has it, and its types leave it out.
    const { getInnerViewRef } = this.view as ScrollView & { getInnerViewRef(): View | null };
    getInnerViewRef
      .call(this.view)
      ?.measureInWindow((_x, top, _width, height) => done(top, height));
  }
}
