import { type RefObject, useLayoutEffect } from "react";
import { focusSurfaces } from "./focus-surfaces";
import { setTextInputKeys } from "./sources/hardware.gpui";

/** The runtime's input acts on a press before React hears of it, so it is told the app's keys. */
export function useClaimedInputKeys(
  input: RefObject<{ isFocused(): boolean } | null>,
  keys: readonly string[],
): void {
  const serializedKeys = keys.join(" ");
  useLayoutEffect(() => {
    if (serializedKeys === "") return;
    const claimed = serializedKeys.split(" ");
    const owner = Symbol("claimed-input-keys");
    const update = () => setTextInputKeys(owner, input.current?.isFocused() ? claimed : []);
    update();
    const unsubscribe = focusSurfaces.subscribe(update);
    return () => {
      unsubscribe();
      setTextInputKeys(owner, []);
    };
  }, [input, serializedKeys]);
}
