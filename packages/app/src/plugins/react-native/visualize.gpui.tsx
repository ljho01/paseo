import { forwardRef, isValidElement, useCallback, useMemo, type ComponentProps } from "react";
// eslint-disable-next-line no-restricted-imports -- Compare with the raw Text supplied by the plugin runtime, not the app's styled component.
import * as PluginNative from "react-native";
import {
  Platform,
  Text,
  type ScrollView as NativeScrollView,
  type ScrollViewProps,
  type TextProps,
} from "react-native";
import { LegendList, type LegendListRenderItemProps } from "@legendapp/list/react-native";
import { useRetainedPanelActive } from "@/components/retained-panel";
import { DocumentFrame } from "@/file-panels/document-frame";
import { HtmlFrame } from "@/html-frame";
import { ScrollView } from "./scroll-view";
import { readVisualizeDocument, sourceRuns } from "./visualize-data";

/** The native plugin supplies its own fixed-height parent. Never pass data URLs to the file viewer. */
function WidgetDocument(props: ComponentProps<typeof DocumentFrame>) {
  const active = useRetainedPanelActive();
  const html = useMemo(() => readVisualizeDocument(props.url), [props.url]);
  if (html === null) return <DocumentFrame {...props} />;
  return (
    <HtmlFrame
      testID={props.testID ?? "codex-visualize-frame"}
      html={html}
      fill
      scrollEnabled
      active={active}
    />
  );
}

const RUN_STYLE = { paddingVertical: 0 } as const;
const SOURCE_STYLE = { height: 320, flexGrow: 0 } as const;
const CONTENT_STYLE = { paddingVertical: 10 } as const;
const keyForRun = (_item: string, index: number) => String(index);

function Source({
  source,
  style,
  textStyle,
}: {
  source: string;
  style: ScrollViewProps["style"];
  textStyle: TextProps["style"];
}) {
  const runs = useMemo(() => sourceRuns(source), [source]);
  const renderItem = useCallback(
    ({ item, index }: LegendListRenderItemProps<string>) => (
      <Text selectable style={[textStyle, RUN_STYLE]}>
        {index + 1 < runs.length ? item.replace(/\r?\n$/, "") : item}
      </Text>
    ),
    [textStyle, runs.length],
  );
  return (
    <LegendList
      testID="codex-visualize-source"
      style={[style, SOURCE_STYLE]}
      contentContainerStyle={CONTENT_STYLE}
      data={runs}
      keyExtractor={keyForRun}
      estimatedItemSize={340}
      drawDistance={320}
      renderItem={renderItem}
    />
  );
}

/** The plugin keeps the original source for Copy. Only the visible part needs text layout. */
const WidgetScroll = forwardRef<NativeScrollView, ScrollViewProps>(
  function WidgetScroll(props, ref) {
    const child = props.children;
    if (
      !ref &&
      isValidElement<TextProps>(child) &&
      child.type === PluginNative.Text &&
      child.props.selectable &&
      typeof child.props.children === "string" &&
      child.props.children.length > 16384
    ) {
      return (
        <Source source={child.props.children} style={props.style} textStyle={child.props.style} />
      );
    }
    return <ScrollView {...props} ref={ref} />;
  },
);

export function visualizeUi(pluginId: string) {
  if (pluginId !== "paseo-codex-visualize" || Platform.OS !== "macos") return undefined;
  return { DocumentFrame: WidgetDocument, ScrollView: WidgetScroll };
}
