import { getBrowserHost } from "@/desktop/browser/host";
import { setCommandCenterFocusRestoreElement } from "@/utils/command-center-focus-restore";
import { NativePaseoBrowser } from "../../../../../paseo-browser/src";
import type { KeyboardPolicyInput, KeyboardSourceHandlers } from "./contract";
import { attachElectronBrowserSource, buildBrowserKeyboardPolicy } from "./electron-browser";
import { hardwareKeyboard } from "./hardware-keyboard";

/** A page of a browser tab has the window's keyboard to itself, and sends the app's keys on. */
export function attachKeyboardSources(handlers: KeyboardSourceHandlers): () => void {
  const detachWindow = hardwareKeyboard.attach(handlers);
  const detachPages = attachElectronBrowserSource(
    {
      subscribe: (handler) => {
        const subscription = NativePaseoBrowser.onPageKey(handler);
        return () => subscription.remove();
      },
      captureFocusRestore: (browserId) => {
        let isFocused = false;
        setCommandCenterFocusRestoreElement({
          focus: () => {
            void NativePaseoBrowser.focusPage(browserId).then((focused) => {
              isFocused = focused;
              return undefined;
            });
          },
          isFocused: () => isFocused,
        });
      },
    },
    handlers,
  );
  return () => {
    detachWindow();
    detachPages();
  };
}

export function publishKeyboardPolicy(input: KeyboardPolicyInput): void {
  hardwareKeyboard.publishPolicy(input);
  void getBrowserHost()?.setShortcutPolicy?.(
    input.enabled ? buildBrowserKeyboardPolicy(input) : { menuPrefixes: [], prefixes: [] },
  );
}
