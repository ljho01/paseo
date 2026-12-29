import { useEffect } from "react";
import { withUnistyles } from "react-native-unistyles";
import type { Theme } from "@/styles/theme";
import { WEB_SCROLLBAR_RESTING_OPACITY } from "@/styles/web-scrollbar";
import { hexColorWithAlpha } from "@/utils/color";

interface ControlColors {
  ring: string;
  thumb: string;
  thumbHovered: string;
}

/** The part of `@react-native-gpui/core/desktop`, which only GPUI installs, used here. */
const { setControlStyle } = require("@react-native-gpui/core/desktop") as {
  setControlStyle(style: {
    focusRing: object;
    scrollBar: object;
    persistentScrollBar: object;
  }): Promise<void>;
};

/** The controls that show a focus ring, as in `public/index.html`. */
const RING_ROLES = ["button", "link", "tab", "checkbox", "radio", "combobox", "slider", "textbox"];

function ControlStyleEffect({ ring, thumb, thumbHovered }: ControlColors): null {
  useEffect(() => {
    const resting = hexColorWithAlpha(thumb, WEB_SCROLLBAR_RESTING_OPACITY);
    void setControlStyle({
      focusRing: { color: ring, width: 2, offset: 2, roles: RING_ROLES },
      // `styles/install-web-scrollbar-styles.web.ts`.
      scrollBar: { width: "thin", color: resting },
      // `components/ui/overlay-scrollbar`.
      persistentScrollBar: {
        thickness: 4,
        margin: 2,
        endMargin: 0,
        minLength: 36,
        color: resting,
        hoverColor: thumbHovered,
        trackColor: "transparent",
        thumbCursor: "grab",
      },
    });
  }, [ring, thumb, thumbHovered]);
  return null;
}

const mapColors = (theme: Theme): ControlColors => ({
  ring: theme.colors.ring,
  thumb: theme.colors.foregroundExtraMuted,
  thumbHovered: theme.colors.foregroundMuted,
});

const ThemedControlStyle = withUnistyles(ControlStyleEffect, mapColors);

/** Gives the focus rings and scrollbars that the renderer draws the look they have on the web. */
export function ControlStyle() {
  return <ThemedControlStyle />;
}
