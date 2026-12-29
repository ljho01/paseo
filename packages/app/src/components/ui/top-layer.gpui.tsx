import type { ReactNode } from "react";
import { FullWindowOverlay } from "react-native-screens";

// The layer takes the props of a view, which its types do not list.
const passThrough: object = { pointerEvents: "box-none" };

/** Above every modal, and not one itself: focus and the mouse stay with what is below. */
export function TopLayer({ children }: { children: ReactNode }): ReactNode {
  return (
    <FullWindowOverlay {...passThrough} unstable_accessibilityContainerViewIsModal={false}>
      {children}
    </FullWindowOverlay>
  );
}
