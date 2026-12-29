import { StyleSheet } from "react-native-unistyles";

/** The pane around the page, which is where the builds differ. */
export const browserPaneStyles = StyleSheet.create((theme) => ({
  container: {
    flex: 1,
    minHeight: 0,
    backgroundColor: theme.colors.surface0,
  },
  pageWrap: {
    flex: 1,
    minHeight: 0,
    overflow: "hidden",
  },
  // When a fixed device size is active, center the framed page both axes over
  // a muted backdrop instead of left-aligning it.
  pageWrapDevice: {
    alignItems: "center",
    justifyContent: "center",
    backgroundColor: theme.colors.surface1,
    padding: theme.spacing[3],
  },
}));
