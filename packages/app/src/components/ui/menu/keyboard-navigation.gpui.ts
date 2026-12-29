import { useEffect, useRef, type Ref } from "react";
import type { View } from "react-native";
import type { KeyboardInputEvent } from "@/keyboard";
import { focusView, getFocusedView, subscribeFocusedView } from "@/keyboard/focused-view.gpui";
import { captureGpuiKeys } from "@/keyboard/internal/sources/hardware.gpui";

// A Fabric view knows its `nativeID` and where it is in the tree, but no other prop, so the enabled
// items say which views they are and the surfaces which ids.
const items = new Set<View>();
const surfaces = new Set<string>();
const controlGroups = new Set<View>();

function surfaceAround(view: View): Element | null {
  for (let element: Element | null = view as unknown as Element; element; ) {
    if (surfaces.has(element.id)) return element;
    element = element.parentElement;
  }
  return null;
}

/** The enabled items of `surface`, or of every open one, from top to bottom. */
function itemsOf(surface?: Element): View[] {
  return Array.from(items)
    .filter((view) =>
      surface ? surface.contains(view as unknown as Node) : surfaceAround(view) !== null,
    )
    .sort((a, b) => (comesFirst(a, b) ? -1 : 1));
}

const DOCUMENT_POSITION_FOLLOWING = 4;

function comesFirst(a: View, b: View): boolean {
  const position = (a as unknown as Node).compareDocumentPosition(b as unknown as Node);
  return (position & DOCUMENT_POSITION_FOLLOWING) !== 0;
}

function nextIndex(key: string, current: number, count: number): number | null {
  if (key === "ArrowDown") return (current + 1) % count;
  if (key === "ArrowUp") return current < 0 ? count - 1 : (current - 1 + count) % count;
  if (key === "Home") return 0;
  if (key === "End") return count - 1;
  // The renderer presses the focused item for Enter and Space.
  return null;
}

/** Whether a row's own buttons come after `item`, or are in it. */
function hasControlsAfter(item: View, surface: Element): boolean {
  return Array.from(controlGroups).some(
    (group) => surface.contains(group as unknown as Node) && comesFirst(item, group),
  );
}

const TAB = { code: "Tab", shift: false, alt: false };
let releaseTab: (() => void) | null = null;
let unsubscribeFocus: (() => void) | null = null;

/**
 * Items are no tab stops. In a browser Tab leaves the menu from one, and the overlay brings focus
 * back to the first. Here the renderer would go on to the backdrop, so while an item has focus Tab
 * belongs to `navigateMenuKeyboard`. Shift+Tab does go to the backdrop, in both.
 */
function claimTabOnItems(): void {
  if (surfaces.size === 0) {
    unsubscribeFocus?.();
    unsubscribeFocus = null;
    releaseTab?.();
    releaseTab = null;
    return;
  }
  unsubscribeFocus ??= subscribeFocusedView(({ view }) => {
    const isOnItem = view !== null && items.has(view);
    if (isOnItem === (releaseTab !== null)) return;
    releaseTab?.();
    releaseTab = isOnItem ? captureGpuiKeys(() => false, [TAB]) : null;
  });
}

export function navigateMenuKeyboard(event: KeyboardInputEvent): boolean {
  const focused = getFocusedView();
  const surface = focused && surfaceAround(focused);
  if (!surface) return false;
  if (event.key === "Tab") {
    if (event.shiftKey || event.ctrlKey || event.altKey || event.metaKey) return false;
    if (!items.has(focused)) return false;
    // `KeyboardRoot` moves on to them.
    if (hasControlsAfter(focused, surface)) return false;
    event.preventDefault();
    focusView(itemsOf()[0]);
    return true;
  }
  const views = itemsOf(surface);
  if (views.length === 0) return false;
  const next = nextIndex(event.key, views.indexOf(focused), views.length);
  if (next === null) return false;
  event.preventDefault();
  focusView(views[next]);
  return true;
}

function focusFirstItemOf(surfaceNativeID: string): boolean {
  for (const view of items) {
    const surface = surfaceAround(view);
    if (surface?.id !== surfaceNativeID) continue;
    focusView(itemsOf(surface)[0]);
    return true;
  }
  return false;
}

export function focusFirstMenuItem(surfaceNativeID: string): (() => void) | undefined {
  surfaces.add(surfaceNativeID);
  claimTabOnItems();
  // A page that reads its rows from a store has them one commit later.
  const frame = focusFirstItemOf(surfaceNativeID)
    ? null
    : requestAnimationFrame(() => focusFirstItemOf(surfaceNativeID));
  return () => {
    if (frame !== null) cancelAnimationFrame(frame);
    surfaces.delete(surfaceNativeID);
    claimTabOnItems();
  };
}

/**
 * An item that goes away in an open menu, such as an archived row, leaves the focus nowhere. In a
 * browser the overlay brings it back to the first one.
 */
function keepFocusInMenu(): void {
  if (getFocusedView()) return;
  const [first] = itemsOf();
  if (first) focusView(first);
}

export function useMenuItemRef(disabled: boolean): Ref<View> | undefined {
  const ref = useRef<View>(null);
  useEffect(() => {
    const view = ref.current;
    if (!view || disabled) return undefined;
    items.add(view);
    return () => {
      items.delete(view);
      if (surfaces.size > 0) queueMicrotask(keepFocusInMenu);
    };
  }, [disabled]);
  return ref;
}

function registerControls(group: View | null): (() => void) | undefined {
  if (!group) return undefined;
  controlGroups.add(group);
  return () => {
    controlGroups.delete(group);
  };
}

export function useMenuControlsRef(): Ref<View> | undefined {
  return registerControls;
}
