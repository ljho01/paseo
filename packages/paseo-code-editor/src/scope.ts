import type { Clipboard } from "./clipboard";
import type { PanelDocument } from "./panel-document";

type Globals = Record<string, unknown>;

/**
 * Runs code that CodeMirror and its Vim package wrote for a browser. The globals it
 * builds panels and reaches the clipboard with exist only meanwhile, so that nothing
 * else takes this for one. What it schedules runs with them too.
 */
export function withDocument<Result>(
  document: PanelDocument,
  clipboard: Clipboard,
  run: () => Result,
): Result {
  const globals = globalThis as unknown as Globals;
  if (globals.document === document) return run();
  const schedule = globals.setTimeout as (callback: () => void, delay?: number) => unknown;
  const restore = [
    replace(globals, "document", document),
    // Panels compare their place with the window's height.
    replace(globals, "innerHeight", Infinity),
    replace(globals.navigator as Globals, "clipboard", clipboard),
    replace(globals, "setTimeout", (callback: (...args: unknown[]) => void, delay?: number) =>
      schedule(() => withDocument(document, clipboard, callback), delay),
    ),
  ];
  try {
    return run();
  } finally {
    for (const undo of restore) undo();
  }
}

function replace(target: Globals, name: string, value: unknown): () => void {
  const before = Object.getOwnPropertyDescriptor(target, name);
  Object.defineProperty(target, name, { value, configurable: true, writable: true });
  return () => {
    if (before) Object.defineProperty(target, name, before);
    else delete target[name];
  };
}
