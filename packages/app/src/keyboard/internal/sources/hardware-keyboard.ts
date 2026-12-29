import { AppState } from "react-native";
import {
  hardwareKeyboardClaimPolicy,
  setHardwareKeyboardClaimedShortcuts,
  setHardwareKeyboardOverlayKeys,
  subscribeHardwareKeyboard,
} from "./hardware";
import { createHardwareKeyboardSource } from "./native";

export const hardwareKeyboard = createHardwareKeyboardSource({
  subscribe: subscribeHardwareKeyboard,
  subscribeBlur: (onBlur) => {
    const subscription = AppState.addEventListener("change", (nextState) => {
      if (nextState !== "active") {
        onBlur();
      }
    });
    return () => subscription.remove();
  },
  setOverlayKeys: setHardwareKeyboardOverlayKeys,
  setClaimedShortcuts: setHardwareKeyboardClaimedShortcuts,
  claimPolicy: hardwareKeyboardClaimPolicy,
});
