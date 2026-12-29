import { hasFocusedTextInput } from "../focused-text-input.gpui";
import type { ClaimedShortcut, HardwareKeyboardEvent, ShortcutClaimPolicy } from "./hardware";

/**
 * The `nativeEvent` of a GPUI `onKeyDown`/`onKeyUp`: web key names, the
 * physical `code`, and `metaKey` for Command on macOS (Windows key elsewhere).
 */
export interface GpuiKeyEvent {
  key: string;
  code: string;
  repeat: boolean;
  altKey: boolean;
  ctrlKey: boolean;
  metaKey: boolean;
  shiftKey: boolean;
  /** Set on a press that scrolls unless the app prevents it. */
  preventDefault?(): void;
  /** An IME is composing text, so the key was for it. */
  isComposing?: boolean;
}

/** `ClaimedKey` of `@react-native-gpui/core/desktop`: by web key name, or by physical key. */
export type GpuiClaimedKey = ({ key: string } | ClaimedShortcut) & { inTextInput: boolean };

// GPUI sends a key to the focused view and it bubbles through React to the
// app's `KeyboardRoot`, which forwards every press here. An interactive native
// component is the exception: a press it claims never reaches React, so it needs
// the app's shortcuts up front to leave them unclaimed. A text input does send
// every press on, but has acted on it by then, so the runtime is told which keys
// are the app's.
const handlers = new Set<(event: HardwareKeyboardEvent) => void>();

/** Offers the press to the app, and returns whether the app acted on it. */
export function forwardGpuiKeyEvent(event: GpuiKeyEvent, phase: "down" | "up"): boolean {
  let isTaken = false;
  const input: HardwareKeyboardEvent = {
    key: event.key,
    code: event.code,
    repeat: event.repeat,
    altKey: event.altKey,
    ctrlKey: event.ctrlKey,
    metaKey: event.metaKey,
    shiftKey: event.shiftKey,
    isComposing: event.isComposing ?? false,
    phase,
    preventDefault: () => {
      isTaken = true;
      event.preventDefault?.();
    },
  };
  for (const handler of handlers) handler(input);
  return isTaken;
}

interface KeyCapture {
  capture(event: GpuiKeyEvent): boolean;
  shortcuts: readonly ClaimedShortcut[];
}

const captures = new Set<KeyCapture>();

/**
 * Offers every press to `capture` before the focused view, which misses those it returns true for.
 * `shortcuts` names them for a native view, which would act on them without offering them.
 */
export function captureGpuiKeys(
  capture: KeyCapture["capture"],
  shortcuts: KeyCapture["shortcuts"],
): () => void {
  const entry = { capture, shortcuts };
  captures.add(entry);
  publishClaimedShortcuts();
  return () => {
    captures.delete(entry);
    publishClaimedShortcuts();
  };
}

/** Whether the focused view has to miss the press. The app's shortcuts still hear it. */
export function captureGpuiKeyEvent(event: GpuiKeyEvent): boolean {
  for (const { capture } of captures) {
    if (!capture(event)) continue;
    forwardGpuiKeyEvent(event, "down");
    return true;
  }
  return false;
}

export function subscribeHardwareKeyboard(
  handler: (event: HardwareKeyboardEvent) => void,
): () => void {
  handlers.add(handler);
  return () => {
    handlers.delete(handler);
  };
}

// An overlay with a search field acts on these only while the field has nothing
// to do with them.
const TEXT_EDITING_KEYS = new Set(["ArrowLeft", "ArrowRight", "Backspace"]);

let overlayKeys: readonly string[] = [];
let textInputShortcuts: readonly ClaimedShortcut[] = [];
const inputKeys = new Map<symbol, readonly string[]>();
const keyClaimListeners = new Set<(claims: readonly GpuiClaimedKey[]) => void>();
let keyClaims: readonly GpuiClaimedKey[] = [];
let publishedKeyClaims = "[]";

function publishKeyClaims(): void {
  const names = new Set([...overlayKeys, ...[...inputKeys.values()].flat()]);
  const next: GpuiClaimedKey[] = [];
  for (const key of names) {
    // A single character is typed text.
    if (key.length > 1 && !TEXT_EDITING_KEYS.has(key)) next.push({ key, inTextInput: true });
  }
  for (const shortcut of textInputShortcuts) next.push({ ...shortcut, inTextInput: true });
  for (const shortcut of claimedShortcuts) next.push({ ...shortcut, inTextInput: false });
  const serialized = JSON.stringify(next);
  if (serialized === publishedKeyClaims) return;
  publishedKeyClaims = serialized;
  keyClaims = next;
  for (const listener of keyClaimListeners) listener(next);
}

/** Calls `listener` with the keys the runtime has to leave to the app, then on every change. */
export function subscribeGpuiKeyClaims(
  listener: (claims: readonly GpuiClaimedKey[]) => void,
): () => void {
  keyClaimListeners.add(listener);
  listener(keyClaims);
  return () => {
    keyClaimListeners.delete(listener);
  };
}

/** The web key names the app acts on in the focused text input, for as long as `owner` says so. */
export function setTextInputKeys(owner: symbol, keys: readonly string[]): void {
  if (keys.length > 0) inputKeys.set(owner, keys);
  else inputKeys.delete(owner);
  publishKeyClaims();
}

export function setHardwareKeyboardOverlayKeys(keys: readonly string[]): void {
  overlayKeys = keys;
  publishKeyClaims();
}

export const hardwareKeyboardClaimPolicy: ShortcutClaimPolicy = "every-shortcut";

let appShortcuts: readonly ClaimedShortcut[] = [];
/** The app's shortcuts, and what is captured on top of them. */
let claimedShortcuts: readonly ClaimedShortcut[] = [];
const claimListeners = new Set<(shortcuts: readonly ClaimedShortcut[]) => void>();

export function setHardwareKeyboardClaimedShortcuts(
  shortcuts: readonly ClaimedShortcut[],
  inTextInput: readonly ClaimedShortcut[] = [],
): void {
  appShortcuts = shortcuts;
  textInputShortcuts = inTextInput;
  publishClaimedShortcuts();
}

function publishClaimedShortcuts(): void {
  claimedShortcuts = [...appShortcuts, ...[...captures].flatMap((entry) => entry.shortcuts)];
  for (const listener of claimListeners) listener(claimedShortcuts);
  publishKeyClaims();
}

/**
 * Whether the runtime leaves this Tab to one of the app's shortcuts and so does not move focus. An
 * overlay or a text input that asked for Tab by name acts on it itself.
 */
export function isTabHeldForShortcut(event: GpuiKeyEvent): boolean {
  if (event.code !== "Tab" || event.altKey || event.ctrlKey || event.metaKey) return false;
  const isTextInputFocused = hasFocusedTextInput();
  return (
    keyClaims.some(
      (claim) =>
        claim.inTextInput === isTextInputFocused &&
        "code" in claim &&
        claim.code === "Tab" &&
        claim.shift === event.shiftKey &&
        !(claim.alt || claim.ctrl || claim.meta),
    ) && !keyClaims.some((claim) => "key" in claim && claim.key === "Tab")
  );
}

/** Calls `listener` with the current shortcuts, then on every change. */
export function subscribeHardwareKeyboardClaimedShortcuts(
  listener: (shortcuts: readonly ClaimedShortcut[]) => void,
): () => void {
  claimListeners.add(listener);
  listener(claimedShortcuts);
  return () => {
    claimListeners.delete(listener);
  };
}

/** A desktop window always has a keyboard. */
export function getHardwareKeyboardPresent(): boolean {
  return true;
}
export function subscribeHardwareKeyboardPresence(_changed: () => void): () => void {
  return () => {};
}
