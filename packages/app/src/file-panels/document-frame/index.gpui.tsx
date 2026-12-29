import { useEffect, useId } from "react";
import { Text, View } from "react-native";
import { StyleSheet } from "react-native-unistyles";
import { hasBrowserTabs } from "@/desktop/browser/host";
import { BrowserPageView, NativePaseoBrowser } from "../../../../paseo-browser/src";

/** Shows a `file:` URL, which is what `useFileUrl` gives here. */
export function DocumentFrame({ url, testID }: { url: string; testID?: string }) {
  if (!url.startsWith("file:")) return null;
  if (hasBrowserTabs()) return <DocumentPage url={url} testID={testID} />;
  return (
    <View testID={testID} style={styles.centerState}>
      <Text style={styles.mutedText}>Document preview is not available here.</Text>
    </View>
  );
}

function DocumentPage({ url, testID }: { url: string; testID?: string }) {
  const pageId = `document-frame${useId()}`;
  useEffect(() => {
    NativePaseoBrowser.openFile(pageId, url);
  }, [pageId, url]);
  useEffect(() => () => NativePaseoBrowser.closePage(pageId), [pageId]);
  return <BrowserPageView browserId={pageId} testID={testID} style={styles.page} />;
}

const styles = StyleSheet.create((theme) => ({
  page: {
    flex: 1,
    minHeight: 0,
    backgroundColor: "white",
  },
  centerState: {
    flex: 1,
    alignItems: "center",
    justifyContent: "center",
    padding: theme.spacing[4],
  },
  mutedText: {
    color: theme.colors.foregroundMuted,
    fontSize: theme.fontSize.base,
    textAlign: "center",
  },
}));
