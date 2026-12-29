import type { RefObject } from "react";

/**
 * Keys the app acts on in a text input before the input does, while the input has focus. A
 * browser or iOS/Android input asks the app about each press, so there is nothing to announce.
 */
export function useClaimedInputKeys(
  _input: RefObject<{ isFocused(): boolean } | null>,
  _keys: readonly string[],
): void {}
