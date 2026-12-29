import type { PressableProps } from "react-native";

// The renderer focuses the first control of a modal, and the backdrop comes before the content.
export const backdropFocusProps: Pick<PressableProps, "focusable"> = { focusable: false };
