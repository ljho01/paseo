import { afterAll, beforeAll, expect, test, vi } from "vitest";

// GPUI's V8 runtime has no TransformStream, and the highlight engine needs it or
// a stand-in. Remove the platform's own, load the adapters, then highlight.
const platform = {
  TransformStream: globalThis.TransformStream,
  // The adapters replace these even where the platform has its own.
  URL: globalThis.URL,
  URLSearchParams: globalThis.URLSearchParams,
};

beforeAll(async () => {
  vi.resetModules();
  Reflect.deleteProperty(globalThis, "TransformStream");
  await import("./web-globals");
});

afterAll(() => {
  Object.assign(globalThis, platform);
});

test("the highlight engine runs on the GPUI adapters", async () => {
  expect(globalThis.TransformStream).toBeUndefined();
  // Started the way the app starts it on GPUI, so the engine compiles on first use.
  const { loadHighlightEngine } = await import("../../src/utils/highlight-engine.gpui");
  const { highlightCode } = await loadHighlightEngine();

  const code = 'const greeting = "héllo 👋 世界";\nreturn greeting;';
  const lines = highlightCode(code, "greeting.ts");

  expect(lines.map((line) => line.map((token) => token.text).join("")).join("\n")).toBe(code);
  expect(lines[0]).toContainEqual({ text: "const", style: "keyword" });
});
