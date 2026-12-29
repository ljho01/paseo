import { defaultKeymap, history, indentWithTab, undo } from "@codemirror/commands";
import { LanguageSupport, LRLanguage } from "@codemirror/language";
import { EditorSelection, EditorState, type Extension } from "@codemirror/state";
import { EditorView, keymap } from "@codemirror/view";
import { tagHighlighter, tags } from "@lezer/highlight";
import { parser } from "@lezer/javascript";
import { vim } from "@replit/codemirror-vim";
import { beforeEach, expect, test, vi } from "vitest";
import { codeEditorAppearance } from "./appearance";
import { readDroppedFiles } from "./dropped-files";
import { CodeEditorView } from "./editor-view";
import type { KeyPress } from "./keys";
import type { PanelElement } from "./panel-document";
import type { SurfaceEvent, SurfaceUpdate } from "./surface";

vi.hoisted(() => {
  // CodeMirror and its Vim package take from it which keys to bind, when they load.
  Object.defineProperty(globalThis, "navigator", {
    value: { platform: "MacIntel", userAgent: "", vendor: "" },
    configurable: true,
  });
});

/** The native side as JavaScript sees it, with lines 20 high in a view of 100 of them. */
const native = vi.hoisted(() => {
  const LINE = 20;
  return {
    text: "",
    styles: new Map<number, number[]>(),
    keys: null as SurfaceUpdate["keys"] | null,
    scrolls: [] as Array<[number, number]>,
    open(_id: number, text: string, update: string) {
      this.text = text;
      return this.update(_id, update);
    },
    close: () => true,
    update(_id: number, json: string) {
      const update = JSON.parse(json) as SurfaceUpdate;
      for (const [from, to, text] of update.changes ?? []) {
        this.text = this.text.slice(0, from) + text + this.text.slice(to);
      }
      for (const [first, lines] of update.styles ?? []) {
        lines.forEach((runs, index) => this.styles.set(first + index, runs));
      }
      if (update.keys) this.keys = update.keys;
      return true;
    },
    geometry() {
      const lines = this.text.split("\n").length;
      const height = Math.max(LINE * 100, LINE * lines);
      return [800, LINE * 100, 0, 800, LINE * 100, 800, height, 0, 0, LINE, 16, 8, 0, 100];
    },
    scrollTo: () => false,
    scrollBy(_id: number, left: number, top: number) {
      this.scrolls.push([left, top]);
      return true;
    },
    coordsAt(_id: number, at: number) {
      const before = this.text.slice(0, at).split("\n");
      const [left, top] = [before[before.length - 1].length * 8, (before.length - 1) * LINE];
      return [left, top, left, top + LINE];
    },
    offsetAt(_id: number, x: number, y: number) {
      const lines = this.text.split("\n");
      const row = Math.min(Math.max(0, Math.floor(y / LINE)), lines.length - 1);
      const start = lines.slice(0, row).reduce((sum, line) => sum + line.length + 1, 0);
      return [start + Math.min(Math.round(x / 8), lines[row].length), 1];
    },
    lineBox(_id: number, at: number) {
      const top = (this.text.slice(0, at).split("\n").length - 1) * LINE;
      return [top, top + LINE];
    },
    lineAtHeight(_id: number, height: number) {
      return this.offsetAt(0, 0, height)[0];
    },
  };
});
vi.mock("./NativeCodeEditor", () => ({ default: native }));

beforeEach(() => {
  native.styles.clear();
  native.scrolls.length = 0;
});

const bindings = keymap.of([indentWithTab, ...defaultKeymap]);
const free = { shift: false, ctrl: false, alt: false, meta: false };

function open(doc: string, ...extensions: Extension[]) {
  let copied = "";
  const clipboard = {
    readText: async () => copied,
    writeText: async (text: string) => void (copied = text),
  };
  const parent = { show() {}, hide() {}, focus() {} };
  const state = EditorState.create({ doc, extensions: [history(), extensions] });
  const view = new CodeEditorView({ parent, state, clipboard });
  view.receive({ type: "focus", focused: true });
  let input = 0;
  return {
    view,
    copied: () => copied,
    text: () => view.state.doc.toString(),
    type(text: string, more: Partial<Extract<SurfaceEvent, { type: "text" }>> = {}) {
      input += 1;
      view.receive({ type: "text", input, text, composing: false, ...more });
    },
    press(key: string, held: Partial<typeof free> = {}, before?: (press: KeyPress) => void) {
      const text = key.length === 1 ? key : undefined;
      view.receive({ type: "key", key, text, repeat: false, ...free, ...held }, before);
    },
  };
}

test("the native text stays the same as the document", () => {
  const { view, text } = open("one\ntwo\nthree 🚀\n");
  let seed = 7;
  const random = (below: number) => {
    seed = (seed * 16_807) % 2_147_483_647;
    return seed % below;
  };
  for (let round = 0; round < 200; round += 1) {
    if (round % 9 === 8) {
      undo(view);
    } else {
      const places = [random(view.state.doc.length + 1), random(view.state.doc.length + 1)];
      const [from, to] = places.sort((a, b) => a - b);
      const insert = ["", "x", "\n", "가나\n다", "🚀"][random(5)];
      const changes = [
        { from: 0, insert },
        { from, to: Math.min(to, from + 6), insert },
      ];
      view.dispatch({ changes });
    }
    expect(native.text).toBe(text());
  }
});

test("lines get the colors of their new text", async () => {
  const highlighter = tagHighlighter([{ tag: tags.string, class: "0" }]);
  const colors = { background: "#fff", foreground: "#000", lineNumbers: "#000", border: "#000" };
  const { view } = open(
    "x = 'a';\n".repeat(400),
    new LanguageSupport(LRLanguage.define({ parser })),
    codeEditorAppearance.of({
      fontFamily: "monospace",
      fontSize: 12,
      lineHeight: 1.45,
      dark: false,
      colors: {
        ...colors,
        selection: "#000",
        cursor: "#000",
        scrollbar: "#000",
        focusRing: "#000",
      },
      highlighter,
      syntax: ["#f00"],
      marks: [],
    }),
  );
  await vi.waitFor(() => expect(native.styles.get(399)).toEqual([4, 0, 3, 1]));

  // Everything after a place that has colors already goes.
  view.dispatch({ changes: { from: 9, to: view.state.doc.length, insert: "yy = 'bb';" } });

  expect(native.styles.get(1)).toEqual([5, 0, 4, 1]);
});

test("keys run the bindings, unless the app takes them first", () => {
  const { view, text, press, type } = open("if (a) {\n  b();\n}", bindings);
  view.dispatch({ selection: { anchor: 15 } });

  press("enter");
  type("c();");
  expect(text()).toBe("if (a) {\n  b();\n  c();\n}");

  press("enter", {}, (key) => key.preventDefault());
  expect(text()).toBe("if (a) {\n  b();\n  c();\n}");
  expect(native.keys?.commands).toContainEqual({ ...free, key: "/", meta: true });
});

test("Tab leaves the editor after Escape", () => {
  const { press, text } = open("a", bindings);
  expect(native.keys?.tabLeaves).toBe(false);

  press("escape");
  expect(native.keys?.tabLeaves).toBe(true);
  press("tab");
  expect(text()).toBe("a");

  press("x");
  expect(native.keys?.tabLeaves).toBe(false);
});

test("a composition is one change that undo takes back", () => {
  const { view, text, type } = open("a");
  view.dispatch({ selection: { anchor: 1 } });

  type("ㅎ", { composing: true });
  type("하", { composing: true });
  type("한", { composing: true });
  type("한");
  expect(text()).toBe("a한");

  undo(view);
  expect(text()).toBe("a");
});

test("a copied line is pasted as a line", () => {
  const { view, copied, text } = open("one\ntwo");
  view.receive({ type: "command", command: "copy" });
  expect(copied()).toBe("one");

  view.dispatch({ selection: { anchor: 5 } });
  view.receive({ type: "command", command: "paste", text: "one" });
  expect(text()).toBe("one\none\ntwo");
  expect(view.state.selection.main.head).toBe(9);
});

test("text that cannot be edited scrolls with the keys of a browser", () => {
  const { press, type, text } = open(
    "a\n".repeat(500),
    EditorState.readOnly.of(true),
    EditorView.editable.of(false),
  );
  expect(native.keys?.commands).toContainEqual({ ...free, key: "space" });

  press("space");
  press("down");
  press("down", { alt: true });
  type("x");

  const page = native.scrolls[0][1];
  expect(page).toBeGreaterThan(1_900);
  expect(native.scrolls).toEqual([
    [0, page],
    [0, 40],
    [0, page],
  ]);
  expect(text()).toBe("a\n".repeat(500));
});

test("a drag that starts at once on selected text selects", () => {
  const { view } = open("one two three");
  view.dispatch({ selection: EditorSelection.single(4, 7) });
  const mouse = (phase: "down" | "move" | "up", x: number, time: number) =>
    view.receive({ type: "mouse", phase, x, y: 10, button: 0, clicks: 1, time, ...free });

  mouse("down", 40, 1_000);
  mouse("move", 80, 1_020);
  mouse("up", 80, 1_040);
  expect(view.state.selection.main).toMatchObject({ anchor: 5, head: 10 });

  view.dispatch({ selection: EditorSelection.single(4, 7) });
  mouse("down", 40, 2_000);
  mouse("move", 80, 2_400);
  mouse("up", 0, 2_440);
  expect(view.state.doc.toString()).toBe("twoone  three");
});

test("dropped text is inserted where it was dropped, and selected", () => {
  const { view, text } = open("one two three");
  view.receive({ type: "drop", text: "four\nfive", x: 32, y: 10 });
  expect(text()).toBe("one four\nfivetwo three");
  expect(view.state.selection.main).toMatchObject({ anchor: 4, head: 13 });
  undo(view);
  expect(text()).toBe("one two three");
});

test("dropped files that are not text are left out", async () => {
  const files: Record<string, string> = { a: "one", b: "PNG\0\0\u0001", c: "two\n" };
  const read = async (path: string) => {
    if (path in files) return files[path];
    throw new Error("Not a file");
  };
  expect(await readDroppedFiles(["a", "b", "folder", "c"], read)).toEqual(["one", "two\n"]);
});

test("text that cannot be edited takes no dropped text", () => {
  const { view, text } = open("one", EditorState.readOnly.of(true));
  view.receive({ type: "drop", text: "two", x: 0, y: 10 });
  expect(text()).toBe("one");
});

test("Vim types the keys that were on their way when insert mode began", () => {
  const { press, text } = open("one two", vim());
  expect(native.keys?.modal).toBe(true);

  press("d");
  press("w");
  expect(text()).toBe("two");

  press("i");
  expect(native.keys?.modal).toBe(false);
  press("x");
  expect(text()).toBe("xtwo");
});

test("Vim's command line gets what is typed right after it opened", () => {
  const { view, press, text } = open("one one", vim());

  for (const key of ":s/one/two/g") press(key === ":" ? ";" : key, { shift: key === ":" });
  const field = (view.dom as unknown as PanelElement).querySelector("input");
  expect(field?.value).toBe("s/one/two/g");

  press("enter");
  expect(text()).toBe("two two");
});
