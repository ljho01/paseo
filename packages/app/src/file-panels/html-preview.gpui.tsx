import { useEffect, useId } from "react";
import { ScrollView, Text } from "react-native";
import { StyleSheet, withUnistyles } from "react-native-unistyles";
import { HighlightedCodeBlock } from "@/components/highlighted-code-block";
import { hasBrowserTabs } from "@/desktop/browser/host";
import type { Theme } from "@/styles/theme";
import { BrowserPageView, NativePaseoBrowser } from "../../../paseo-browser/src";
import { withPreviewCsp } from "./html-preview-csp";

const ThemedHighlightedCodeBlock = withUnistyles(HighlightedCodeBlock);

const codeBlockStyles = (theme: Theme) => ({
  inheritedStyles: {
    color: theme.colors.foreground,
    fontFamily: theme.fontFamily.mono,
    fontSize: theme.fontSize.code,
  },
  textStyle: {
    backgroundColor: theme.colors.surface2,
    padding: theme.spacing[3],
    borderRadius: theme.borderRadius.lg,
  },
});

interface HtmlPreviewProps {
  html: string;
  testID?: string;
}

export function FileHtmlPreview(props: HtmlPreviewProps) {
  return hasBrowserTabs() ? <HtmlPage {...props} /> : <HtmlSource {...props} />;
}

/**
 * A preview is a viewer, not a browser: a document page follows no links, opens no windows and
 * keeps nothing, and the policy in the document refuses everything it would fetch.
 */
function HtmlPage({ html, testID }: HtmlPreviewProps) {
  const pageId = `html-preview${useId()}`;
  useEffect(() => {
    NativePaseoBrowser.openDocument(pageId, withPreviewCsp(html));
  }, [html, pageId]);
  useEffect(() => () => NativePaseoBrowser.closePage(pageId), [pageId]);
  return <BrowserPageView browserId={pageId} testID={testID} style={styles.page} />;
}

function HtmlSource({ html, testID }: HtmlPreviewProps) {
  return (
    <ScrollView testID={testID}>
      <Text style={styles.notice}>HTML rendering is not available here. Showing source.</Text>
      <ThemedHighlightedCodeBlock code={html} language="html" uniProps={codeBlockStyles} />
    </ScrollView>
  );
}

const styles = StyleSheet.create((theme) => ({
  page: {
    flex: 1,
    minHeight: 0,
    backgroundColor: "white",
  },
  notice: {
    color: theme.colors.foregroundMuted,
    fontSize: theme.fontSize.sm,
    marginBottom: theme.spacing[2],
  },
}));
