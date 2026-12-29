import { linkedHtmlToMarkdown } from "./linked-html-markdown";

/** Markdown for the paste, or null when its plain text should be pasted as is. */
export function convertLinkedPasteToMarkdown(
  html: string | null,
  plainText: string,
): string | null {
  return linkedHtmlToMarkdown(
    (markup) => new DOMParser().parseFromString(markup, "text/html"),
    html,
    plainText,
  );
}
