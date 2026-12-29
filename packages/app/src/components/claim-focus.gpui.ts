import { useMemo } from "react";
import type { FocusEvent } from "react-native";
import { isTextInputTakingFocus } from "@/keyboard/internal/focused-text-input.gpui";
import type { ClaimFocusProps } from "./claim-focus";

/**
 * As on the web, a press or a text field taking focus in the view claims it. There is no DOM target
 * for `accepts` to judge, so with `accepts` a press claims only when nothing in the view handles
 * it: buttons and links take the responder before it bubbles up here.
 */
export function useClaimFocusProps(
  claim: () => void,
  accepts?: (target: EventTarget | null) => boolean,
): ClaimFocusProps {
  const exemptsControls = accepts !== undefined;
  return useMemo(() => {
    const onPress = () => {
      claim();
      return false;
    };
    const onFocus = ({ target }: FocusEvent) => {
      if (!exemptsControls || isTextInputTakingFocus(target)) claim();
    };
    return exemptsControls
      ? { onStartShouldSetResponder: onPress, onFocus }
      : { onStartShouldSetResponderCapture: onPress, onFocus };
  }, [claim, exemptsControls]);
}
