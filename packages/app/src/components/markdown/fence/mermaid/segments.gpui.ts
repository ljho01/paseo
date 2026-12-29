import { fromMarkdown } from "mdast-util-from-markdown";
import type { Definition, RootContent } from "mdast";
import { writeDefinitions, type Segment } from "./definitions";

/**
 * The text itself makes room for a diagram, however deep in lists and quotes its fence is. Every
 * block of the document with a diagram in it is a part of its own, so that the keyboard and
 * assistive technology get to what is drawn over it before they get to the text below.
 */
export function splitMermaidFences(markdown: string): Segment[] {
  if (!/mermaid/i.test(markdown)) return [{ kind: "markdown", id: "0", source: markdown }];
  const definitions = new Map<string, Definition>();
  const hasDiagram = (node: RootContent): boolean => {
    if (node.type === "definition" && !definitions.has(node.identifier))
      definitions.set(node.identifier, node);
    if (node.type === "code") return node.lang?.toLowerCase() === "mermaid";
    // Every child is visited, for its definitions.
    return "children" in node && node.children.filter(hasDiagram).length > 0;
  };
  const cuts = new Set<number>();
  for (const node of fromMarkdown(markdown).children) {
    if (!hasDiagram(node) || !node.position) continue;
    // With the indent of its first line.
    cuts.add(markdown.lastIndexOf("\n", node.position.start.offset!) + 1);
    cuts.add(node.position.end.offset!);
  }
  const ends = [...cuts].filter((cut) => cut > 0 && cut < markdown.length);
  const sources = [...ends, markdown.length].map((end, index) =>
    markdown.slice(index === 0 ? 0 : ends[index - 1], end),
  );
  const parts = sources.filter((source) => source.trim().length > 0);
  const references = parts.length > 1 ? writeDefinitions(definitions) : "";
  return parts.map((source, index) => ({
    kind: "markdown",
    id: String(index),
    source: references ? `${references}\n\n${source}` : source,
  }));
}
