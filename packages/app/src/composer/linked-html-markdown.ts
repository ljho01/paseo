import TurndownService from "turndown";
import { tables } from "turndown-plugin-gfm";
import { createAssistantMarkdownParser } from "@/utils/assistant-markdown-parser";

const markdown = new TurndownService({
  codeBlockStyle: "fenced",
  bulletListMarker: "-",
});
// Heading tables become Markdown; headerless tables retain their HTML structure.
markdown.use(tables);
markdown.addRule("rowlessTable", {
  filter: (node) => node.nodeName === "TABLE" && (node as HTMLTableElement).rows.length === 0,
  replacement: (content) => (content ? `\n\n${content}\n\n` : ""),
});
markdown.addRule("tableCell", {
  filter: ["th", "td"],
  replacement: (content, node) => {
    const prefix = node.previousElementSibling ? " " : "| ";
    const cell = content.trim().replace(/\|/g, "\\|").replace(/ *\n/g, "<br>");
    return `${prefix}${cell} |`;
  },
});
const copiedMarkdown = createAssistantMarkdownParser();

/** Parses into a detached document. Clipboard markup is never mounted in the app. */
export type ParseHtml = (html: string) => Document;

function linkDestinations(fragment: Document): string[] {
  return Array.from(fragment.querySelectorAll("a[href]"), (link) => link.getAttribute("href")!);
}

function containsDestinations(
  parseHtml: ParseHtml,
  plainText: string,
  destinations: string[],
): boolean {
  if (destinations.every((url) => plainText.includes(url))) return true;

  // Copy normalizes Markdown URLs in HTML (percent encoding, internationalized
  // domains). Compare parsed destinations using that same parser, not URL spelling.
  const rendered = parseHtml(copiedMarkdown.render(plainText));
  const links = new Set(linkDestinations(rendered));
  return destinations.every((url) => plainText.includes(url) || links.has(url));
}

/**
 * Markdown for a paste whose HTML carries link destinations its plain text omits, or null when the
 * plain text already says everything and should be pasted as is.
 */
export function linkedHtmlToMarkdown(
  parseHtml: ParseHtml,
  html: string | null,
  plainText: string,
): string | null {
  if (!html) return null;

  const fragment = parseHtml(html);
  const destinations = linkDestinations(fragment);
  // Copy actions already put complete Markdown on the clipboard. Keep that
  // representation, including tables and formatting, whenever it carries the URLs.
  if (containsDestinations(parseHtml, plainText, destinations)) return null;
  return markdown.turndown(fragment.body);
}
