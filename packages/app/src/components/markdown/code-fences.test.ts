import { parseMarkdown } from "react-native-enriched-markdown/src/web/parseMarkdown";
import { describe, expect, it } from "vitest";
import { scanCodeFences, type CodeFence } from "./code-fences";

type ParsedNode = NonNullable<Awaited<ReturnType<typeof parseMarkdown>>>;

function codeText(node: ParsedNode): string {
  return (node.content ?? "") + (node.children ?? []).map(codeText).join("");
}

/** The code blocks the Markdown engine reads, without the line break it ends each with. */
async function parsedFences(source: string): Promise<CodeFence[]> {
  const root = await parseMarkdown(source);
  const collect = (node: ParsedNode): CodeFence[] =>
    node.type === "CodeBlock"
      ? [{ info: node.attributes?.language ?? "", code: codeText(node).replace(/\n$/, "") }]
      : (node.children ?? []).flatMap(collect);
  return root ? collect(root) : [];
}

describe("the code of a fence", () => {
  // The painted view looks tokens up by the code itself, so a difference of one space from what the
  // engine reads leaves the block without colours.
  it.each([
    ["a plain fence", "before\n\n```ts\nconst a = 1;\n\n  b();\n```\n\nafter"],
    ["tildes and a longer fence", "~~~python\n```\n~~~\n\n````md\n```ts\nx\n```\n````"],
    ["a fence without a language", "```\n$ ls\n```"],
    ["a fence that ends in blank lines", "```sh\nls\n\n\n```"],
    ["an empty fence", "```js\n```"],
    ["an indented fence", "  ```js\n  one\n    two\n three\n  ```"],
    ["a fence in a list", "- item\n\n  ```rust\n  fn a() {\n      b();\n  }\n  ```\n- next"],
    ["a fence in a numbered list", "1. item\n   ```go\n   a\n     b\n   ```"],
    ["a fence in a quote", '> ```json\n> { "a": [\n>   1\n> ] }\n> ```'],
    ["a quote that ends inside its fence", "> ```sh\n> ls\n\nafter"],
    ["a list that ends inside its fence", "- ```sh\n  ls\nafter"],
    ["a fence that is still streaming", "text\n\n```tsx\nconst a = <div>\n  "],
    ["Windows line ends", "```ts\r\na\r\n\r\nb\r\n```\r\n"],
    ["tabs", "```go\n\tif a {\n\t\tb()\n\t}\n```"],
    ["tabs in a list", "- item\n\n  ```go\n\tif a {\n  \t\tb()\n  }\t\n\t\n  ```"],
    ["Korean and emoji", "```ts\n// 한글 😀\nlet a\n```"],
  ])("is what the engine reads for %s", async (_name, source) => {
    const fences = await parsedFences(source);
    expect(fences.length).toBeGreaterThan(0);
    const scanned = scanCodeFences(source).map(({ info, code }) => ({
      info: info.trim().split(/\s+/)[0] ?? "",
      code,
    }));
    expect(scanned).toEqual(fences);
  });

  it("finds none in text that only mentions them", () => {
    expect(scanCodeFences("Use ``` to open a fence.\n\n    ```\n    indented\n")).toEqual([]);
  });
});
