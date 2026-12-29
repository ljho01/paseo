import { readVisualizeDocument, sourceRuns } from "@/plugins/react-native/visualize-data";
import { describe, expect, it, vi } from "vitest";
import type { AgentToolCallData, PluginTimelineStreamItem, ToolCallItem } from "@/types/stream";
import { createStreamPresentation } from "./presentation";
import { codexVisualize } from "./visualize.gpui";

vi.mock("react-native", () => ({ Platform: { OS: "macos" } }));
vi.mock("./visualize", () => import("./visualize.gpui"));

const timestamp = new Date(0);
const code = '<svg viewBox="0 0 20 20"><circle cx="10" cy="10" r="8"/></svg>';
const mcp = { server: "visualize", tool: "show_widget" };
function call(changes: Partial<AgentToolCallData> = {}): ToolCallItem {
  const data: AgentToolCallData = {
    provider: "codex",
    callId: "widget",
    name: "visualize.show_widget",
    mcp,
    status: "completed",
    error: null,
    detail: { type: "unknown", input: { widget_code: code }, output: null },
    ...changes,
  };
  return { kind: "tool_call", id: data.callId, timestamp, payload: { source: "agent", data } };
}

describe("Codex Visualize on GPUI", () => {
  it("accepts completed MCP widgets with structured or serialized arguments", () => {
    expect(codexVisualize(call())).toBe(code);
    expect(
      codexVisualize(
        call({
          mcp: undefined,
          name: "mcp__visualize__show_widget",
          detail: {
            type: "unknown",
            input: JSON.stringify({ widget_code: "<div>One</div>" }),
            output: null,
          },
        }),
      ),
    ).toBe("<div>One</div>");
  });
  it("leaves unrelated, failed and incomplete tools and normal Markdown alone", () => {
    for (const changes of [
      { mcp: { ...mcp, server: "other" } },
      { mcp: { ...mcp, tool: "read_me" } },
      { provider: "claude" },
      { status: "failed" },
      { status: "canceled" },
      { status: "running" },
      { mcp: undefined, name: "show_widget" },
      { detail: { type: "unknown", input: "{", output: code } },
      { detail: { type: "unknown", input: { widget_code: "Pending" }, output: null } },
    ] satisfies Partial<AgentToolCallData>[])
      expect(codexVisualize(call(changes))).toBeNull();
    expect(
      codexVisualize({ kind: "assistant_message", id: "a", text: code, timestamp }),
    ).toBeNull();
  });
  it("recognizes a projected Visualize card but not other plugins or item kinds", () => {
    const card: PluginTimelineStreamItem = {
      kind: "plugin",
      timestamp,
      id: "c",
      pluginId: "codex-style",
      pluginItemId: "1",
      itemKind: "visualize",
      version: 1,
      data: {},
      source: call(),
    };
    expect(codexVisualize(card)).toBe(code);
    expect(codexVisualize({ ...card, source: undefined, data: { html: code } })).toBe(code);
    expect(codexVisualize({ ...card, pluginId: "another" })).toBeNull();
    expect(codexVisualize({ ...card, itemKind: "tool-info" })).toBeNull();
  });
  it("does not add an empty work summary when the widget is the only call", () => {
    const widget = call();
    const result = createStreamPresentation()({
      display: "collapseTurns",
      isTurnActive: false,
      transform: undefined,
      expandedTurnHostIds: new Set(),
      head: [],
      tail: [
        { kind: "user_message", id: "u", text: "draw", timestamp },
        widget,
        { kind: "assistant_message", id: "a", text: "done", timestamp },
      ],
    });
    expect(result.tail.map((item) => item.id)).toEqual(["u", widget.id, "a"]);
  });
  it.each(["full", "collapseToolCalls", "collapseTurns"] as const)(
    "keeps one standalone widget in %s",
    (display) => {
      const widget = call();
      const other = (callId: string) => call({ mcp: undefined, name: "read", callId });
      const input = {
        display,
        isTurnActive: false,
        expandedTurnHostIds: new Set<string>(),
        transform: undefined,
      };
      const present = createStreamPresentation();
      const calls = [other("a"), widget, other("b")];
      const live = present({ ...input, head: calls, tail: [], isTurnActive: true });
      expect(live.head.filter((item) => item.id === widget.id)).toEqual([widget]);
      const completed = present({
        ...input,
        head: [],
        tail: [
          { kind: "user_message", id: "u", text: "draw", timestamp },
          ...calls,
          { kind: "assistant_message", id: "f", text: "done", timestamp },
        ],
      });
      expect(completed.tail.filter((item) => item.id === widget.id)).toEqual([widget]);
      expect(completed.groupsByHostId.has(widget.id)).toBe(false);
      expect(completed.turns.hostIdByHiddenRowId.has(widget.id)).toBe(false);
    },
  );
});

describe("paseo-codex-visualize native surfaces", () => {
  it("decodes the complete document exactly once, preserving the plugin theme, script and image data", () => {
    const html =
      '<!doctype html><style>:root{--pv-text:#fff}</style><p>한글 100% + %20</p><img src="data:image/png;base64,+a/b=="><script>void 0;</script>';
    expect(readVisualizeDocument(`data:text/html;charset=utf-8,${encodeURIComponent(html)}`)).toBe(
      html,
    );
  });
  it.each([
    "file:///tmp/test.pdf",
    "https://example.invalid/",
    "data:text/html;charset=utf-8,%zz",
    "data:text/html;base64,PGgxPg==",
    "data:text/plain,hello",
    "javascript:void(0)",
  ])("does not treat %s as an inline document", (url) => {
    expect(readVisualizeDocument(url)).toBeNull();
  });
  it("bounds source layout on embedded images without dropping any of the original text", () => {
    const source =
      "a".repeat(2047) +
      "🎨" +
      "b".repeat(2046) +
      "\r\n한글\n" +
      "data:image/jpeg;base64," +
      "A".repeat(4500000) +
      "\n</html>";
    const chunks = sourceRuns(source);
    expect(chunks.join("")).toBe(source);
    expect(
      chunks.every(
        (part) =>
          part.length > 0 &&
          part.length <= 2048 &&
          !part.endsWith("\r") &&
          !/[\ud800-\udbff]$/.test(part),
      ),
    ).toBe(true);
  });
});
