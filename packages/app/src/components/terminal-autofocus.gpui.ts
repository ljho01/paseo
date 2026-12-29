import { hasFocusedTextInput, hasFocusManagingOverlay, subscribeOverlays } from "@/keyboard";
import { getFocusedView } from "@/keyboard/focused-view.gpui";

export interface TerminalAutofocusSources {
  /** Whether a dialog, menu or Command Center holds focus. */
  hasFocusManagingOverlay(): boolean;
  /** Whether the user is in a text input they can see, such as the composer. */
  isEditorFocused(): boolean;
  /** Whether a control the user can see has focus. One in a hidden tab may keep it. */
  isControlFocused(): boolean;
  subscribeOverlays(changed: () => void): () => void;
  /** Runs `run` after focus has settled. Returns a cancel function. */
  nextFrame(run: () => void): () => void;
}

/** Takes focus now, or once overlays that own it have closed. */
export function createTerminalAutofocus(sources: TerminalAutofocusSources) {
  return function requestTerminalAutofocus(
    requestTerminalFocus: () => void,
  ): (() => void) | undefined {
    function tryAutofocus(): void {
      if (sources.hasFocusManagingOverlay() || sources.isEditorFocused()) return;
      requestTerminalFocus();
    }
    if (!sources.hasFocusManagingOverlay()) {
      tryAutofocus();
      return undefined;
    }

    let cancelRetry: (() => void) | null = null;
    const unsubscribe = sources.subscribeOverlays(() => {
      cancelRetry?.();
      if (sources.hasFocusManagingOverlay()) return;
      // An overlay gives focus back to where it was after it closes. A control that has it, such
      // as the button that opened a menu, keeps it.
      cancelRetry = sources.nextFrame(() => {
        if (!sources.isControlFocused()) tryAutofocus();
        stop();
      });
    });
    function stop(): void {
      cancelRetry?.();
      unsubscribe();
    }
    return stop;
  };
}

export const requestTerminalAutofocus = createTerminalAutofocus({
  hasFocusManagingOverlay,
  isEditorFocused: hasFocusedTextInput,
  isControlFocused: () => {
    const view = getFocusedView() as Element | null;
    return view !== null && view.getBoundingClientRect().width > 0;
  },
  subscribeOverlays,
  nextFrame: (run) => {
    const frame = requestAnimationFrame(run);
    return () => cancelAnimationFrame(frame);
  },
});
