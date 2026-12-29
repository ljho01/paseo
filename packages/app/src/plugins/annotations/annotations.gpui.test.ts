import { describe, expect, it, vi } from "vitest";
import { annotationAdapter } from "./adapter.gpui";
import { attachBinding, getBinding } from "./session";
import type { Binding, Annotation } from "./contract";
import { prepareAnnotations } from "./delivery.gpui";
import { selectionPassage, placePanel } from "./passage";

vi.mock("react-native", () => ({ Platform: { OS: "macos" } }));
const event = {
  scope: "gpui-selection:1",
  row: "row1",
  anchorText: "선택한 문장",
  quote: "**선택한 문장**",
  x: 33,
  y: 0,
  startX: 7,
  startY: 0,
};
function plugin(id: string) {
  const controller = new AbortController();
  const pending: Annotation[] = [
    {
      id: "one",
      agentId: "a",
      anchor: null,
      anchorText: "A",
      code: null,
      comment: "first",
      status: "pending",
      quote: "A",
      updatedAt: "now",
    },
  ];
  const markSent = vi.fn(async () => {});
  const binding = {
    store: { pending: () => pending, markSent },
    agents: { has: (agentId: string) => agentId === "a" },
    formatAnnotations: (notes: Annotation[]) => notes.map((note) => note.comment).join(","),
    paragraphAfter: (_: string, block: string) => "\n\n" + block,
  } as unknown as Binding;
  const dispose = attachBinding(id, binding, controller.signal);
  return { dispose, controller, binding, pending, markSent };
}

describe("GPUI Annotations adapter", () => {
  it("leaves other bundles and incompatible revisions untouched", () => {
    const src =
      "annotations.list annotations.remove annotations.save function startNewChat() function paragraphAfter() function formatAnnotations() removeWeb=installWebAnnotations(client,store,agents)";
    const owner = { serverId: "test", pluginId: "annotations" };
    expect(annotationAdapter({ ...owner, pluginId: "some-plugin" }, src)).toBeNull();
    expect(annotationAdapter(owner, src + src)).toBeNull();
    expect(annotationAdapter(owner, "other")).toBeNull();
    expect(annotationAdapter(owner, src)?.source).toContain("paseo:selection");
  });
  it("separates hosts, restores a failed submit and commits only unchanged notes", () => {
    const one = plugin("s1"),
      other = plugin("s2");
    try {
      expect(prepareAnnotations("s1", "other", "hello")).toBeNull();
      expect(prepareAnnotations("s1", "a", " /help")).toBeNull();
      expect(prepareAnnotations("s1", "a", "   ")).toBeNull();
      const first = prepareAnnotations("s1", "a", "hello");
      expect(first?.text).toBe("hello\n\nfirst");
      expect(prepareAnnotations("s1", "a", "again")).toBeNull();
      first?.release();
      first?.accepted();
      expect(one.markSent).not.toHaveBeenCalled();
      const retried = prepareAnnotations("s1", "a", "hello");
      expect(retried?.text).toBe(first?.text);
      one.pending[0] = { ...one.pending[0]!, comment: "new", updatedAt: "later" };
      retried?.accepted();
      expect(one.markSent).not.toHaveBeenCalled();
      const sent = prepareAnnotations("s1", "a", "next");
      sent?.accepted();
      sent?.accepted();
      expect(one.markSent).toHaveBeenCalledExactlyOnceWith("a", ["one"]);
      expect(other.markSent).not.toHaveBeenCalled();
    } finally {
      one.dispose();
      other.dispose();
    }
  });
  it("does not leak pending selections across a reload or after revocation", () => {
    const old = plugin("reload");
    const sent = prepareAnnotations("reload", "a", "x");
    const fresh = plugin("reload");
    old.controller.abort();
    expect(getBinding("reload")).toBe(fresh.binding);
    sent?.accepted();
    expect(old.markSent).not.toHaveBeenCalled();
    expect(fresh.markSent).not.toHaveBeenCalled();
    fresh.controller.abort();
    expect(prepareAnnotations("reload", "a", "x")).toBeNull();
  });
  it("keeps Markdown and display text distinct and ignores events for unknown rows", () => {
    const item = {
      kind: "assistant_message" as const,
      id: "row1",
      text: "**선택한 문장**",
      timestamp: new Date(0),
    };
    expect(selectionPassage(event, [item], "agent")).toMatchObject({
      anchor: { role: "assistant", messageId: "row1" },
      anchorText: event.anchorText,
      quote: event.quote,
      agentId: "agent",
      code: null,
    });
    expect(selectionPassage({ ...event, language: "rust" }, [item], "agent")?.code).toEqual({
      language: "rust",
    });
    expect(selectionPassage(event, [], "agent")).toBeNull();
    expect(selectionPassage({ ...event, anchorText: " " }, [item], "agent")).toBeNull();
  });
  it("keeps the toolbar in the pane even near the top or right edge", () => {
    const pane = { width: 500, height: 300 };
    expect(placePanel(pane, { x: 490, y: 5 }, { width: 280, height: 38 }, false)).toEqual({
      left: 0,
      top: 0,
      transform: [{ translateX: 212 }, { translateY: 22 }],
    });
    expect(placePanel(pane, { x: 10, y: 278 }, { width: 422, height: 170 }, true)).toEqual({
      left: 0,
      top: 0,
      transform: [{ translateX: 8 }, { translateY: 91 }],
    });
  });
  it("settles at the placement boundary when Yoga snaps the panel edges at 120% zoom", () => {
    const scale = 2 * 1.2;
    const snap = (v: number) => Math.round(v * scale) / scale;
    const pane = { width: 680, height: 390 };
    const anchor = { x: 228.3, y: 62.6 };
    const layout = (top: number) => {
      // Moving the layout origin between 8 and 80 changes its height by a device pixel.
      const height = snap(24.9 + top + 37.75) - snap(24.9 + top);
      return placePanel(pane, anchor, { width: 267.5, height }, false);
    };
    const initial = placePanel(pane, anchor, { width: 0, height: 0 }, false);
    const placed = layout(initial.top);
    expect(layout(placed.top)).toEqual(placed);
    expect(placed.transform).toEqual([{ translateX: 95 }, { translateY: 8 }]);
  });
});
