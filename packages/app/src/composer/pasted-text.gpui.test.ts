import { describe, expect, it } from "vitest";
import { convertLinkedPasteToMarkdown } from "./pasted-text.gpui";

describe("pasted prompt links without a DOM", () => {
  it("writes a labeled link as Markdown", () => {
    expect(
      convertLinkedPasteToMarkdown(
        '<meta charset="utf-8"><p>See <a href="https://example.com/a">one</a></p><p>and <a href="https://example.com/b">two</a></p>',
        "See one\n\nand two",
      ),
    ).toBe("See [one](https://example.com/a)\n\nand [two](https://example.com/b)");
  });

  it("writes a table with links as a Markdown table", () => {
    expect(
      convertLinkedPasteToMarkdown(
        '<table><tr><th>Resource</th><th>Status</th></tr><tr><td><a href="https://example.com/issue">Issue | tracker</a></td><td>closed<br>today</td></tr></table>',
        "Resource\tStatus\nIssue | tracker\tclosed today",
      ),
    ).toBe(
      "| Resource | Status |\n| --- | --- |\n| [Issue \\| tracker](https://example.com/issue) | closed<br>today |",
    );
  });

  it("keeps plain text that already has every destination", () => {
    expect(
      convertLinkedPasteToMarkdown(
        '<a href="https://example.com/%E6%97%A5%E6%9C%AC%E8%AA%9E">日本語</a>',
        "[日本語](https://example.com/日本語)",
      ),
    ).toBeNull();
  });

  it("leaves text without links as pasted", () => {
    expect(convertLinkedPasteToMarkdown(null, "[link](https://example.com)")).toBeNull();
    expect(convertLinkedPasteToMarkdown("<b>hello</b>", "hello")).toBeNull();
  });
});
