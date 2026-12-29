import * as Clipboard from "expo-clipboard";
import type { MarkdownClipboardEnvironment } from "@/utils/rich-clipboard";

// The GPUI build replaces expo-clipboard with its own adapter, which can write several types at once.
const { setRichAsync } = Clipboard as typeof Clipboard & {
  setRichAsync: (plain: string, html: string) => Promise<boolean>;
};

export function getDefaultMarkdownClipboardEnvironment(): MarkdownClipboardEnvironment {
  return {
    richWriter: {
      supportsHtml: () => true,
      write: async (data) => {
        await setRichAsync(data["text/plain"], data["text/html"]);
      },
    },
    writePlainText: (text) => Clipboard.setStringAsync(text),
  };
}
