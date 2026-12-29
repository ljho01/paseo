import { createDocument } from "@mixmark-io/domino";
import { linkedHtmlToMarkdown } from "./linked-html-markdown";

/**
 * Markdown for the paste, or null when its plain text should be pasted as is. The runtime has no
 * DOM, so this parses with the one Turndown itself brings for that case.
 */
export function convertLinkedPasteToMarkdown(
  html: string | null,
  plainText: string,
): string | null {
  return linkedHtmlToMarkdown((markup) => createDocument(markup), html, plainText);
}
