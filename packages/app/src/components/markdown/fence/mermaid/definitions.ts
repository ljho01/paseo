import type { Definition } from "mdast";

export interface Segment {
  kind: "markdown" | "mermaid";
  id: string;
  source: string;
}

/**
 * The document's first definitions, to prepend to its parts, so fragment-local duplicates cannot
 * override them.
 */
export function writeDefinitions(definitions: ReadonlyMap<string, Definition>): string {
  return [...definitions.values()]
    .map((node) => {
      const label = node.identifier.replace(/[\\[\]]/g, "\\$&");
      const url = node.url.replace(/[\\<>]/g, "\\$&");
      const title = node.title ? ` "${node.title.replace(/[\\"]/g, "\\$&")}"` : "";
      return `[${label}]: <${url}>${title}`;
    })
    .join("\n");
}
