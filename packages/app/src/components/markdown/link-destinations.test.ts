import { parseMarkdown } from "react-native-enriched-markdown/src/web/parseMarkdown";
import { describe, expect, it } from "vitest";
import { scanLinkDestinations } from "./link-destinations";

type ParsedNode = NonNullable<Awaited<ReturnType<typeof parseMarkdown>>>;

/** The destinations of the links the Markdown engine reads. */
async function parsedDestinations(source: string): Promise<string[]> {
  const root = await parseMarkdown(source);
  const collect = (node: ParsedNode): string[] => [
    ...(node.type === "Link" ? [node.attributes?.url ?? ""] : []),
    ...(node.children ?? []).flatMap(collect),
  ];
  return root ? collect(root) : [];
}

describe("the destinations of links", () => {
  // A link is told apart by its destination, so it must read as the engine reads it.
  it.each([
    ["an inline link", "a [b](javascript:alert) c [d](https://example.com/a?b=c#d)"],
    ["parentheses", "[a](javascript:alert(f(1))) and [b](paseo:x(1))"],
    ["a title", '[a](vbscript:x "Title") [b]( about:blank )'],
    ["angle brackets", "[a](<data:text/html,a b>) [b](<javascript:a(>)"],
    ["escapes", String.raw`[a](javascript:a\(1\)b\_c) [b](<paseo:a\>b>)`],
    ["a reference", "[a][b] and [b]\n\n[b]: javascript:alert(1) 'Title'"],
    ["a reference in a quote", "> [a]\n>\n> [a]: <about:blank>"],
    ["an autolink", "<javascript:alert(1)> and <HTTPS://EXAMPLE.COM>"],
    ["links in a table and a list", "|a|\n|-|\n|[b](file:///c)|\n\n- [d](paseo://e)"],
  ])("are the engine's for %s", async (_, source) => {
    const parsed = await parsedDestinations(source);
    expect(parsed.length).toBeGreaterThan(0);
    expect(scanLinkDestinations(source)).toEqual(expect.arrayContaining(parsed));
  });

  it("finds none in plain text", () => {
    expect(scanLinkDestinations("a (b) [c] d: e < f")).toEqual([]);
  });
});
