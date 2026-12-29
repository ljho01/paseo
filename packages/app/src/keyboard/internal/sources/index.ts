import type { KeyboardPolicyInput, KeyboardSourceHandlers } from "./contract";
import { hardwareKeyboard } from "./hardware-keyboard";

export function attachKeyboardSources(handlers: KeyboardSourceHandlers): () => void {
  return hardwareKeyboard.attach(handlers);
}

export function publishKeyboardPolicy(input: KeyboardPolicyInput): void {
  hardwareKeyboard.publishPolicy(input);
}
