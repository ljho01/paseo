import type { ComponentProps } from "react";
import { EnrichedMarkdownText } from "react-native-enriched-markdown";
import { withUnistyles } from "react-native-unistyles";
import type { MarkdownImageSize } from "./image-decoding";
import { useLinkMenuLongPress } from "./link-menu";

const ThemedMarkdown = withUnistyles(EnrichedMarkdownText);

export type MarkdownTextProps = ComponentProps<typeof ThemedMarkdown> & {
  markdown: string;
  /** Natural sizes of the images from the web, by URL. */
  imageSizes?: Record<string, MarkdownImageSize>;
  /** What the message named, by the URL its image is shown from. */
  imageSources?: Record<string, string>;
  /** More of the same text is in a view below this one. */
  isFollowed?: boolean;
};

/** The text view, with the link menu's native gestures. */
export function MarkdownText({
  imageSizes: _imageSizes,
  imageSources: _imageSources,
  isFollowed: _isFollowed,
  ...props
}: MarkdownTextProps) {
  const linkMenuGestures = useLinkMenuLongPress(props.markdown);
  return <ThemedMarkdown {...props} {...linkMenuGestures} />;
}
