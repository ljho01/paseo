import { describe, expect, it } from "vitest";
import type { PageConsoleMessage, PageState } from "../../../../../paseo-browser/src";
import { createPageAutomation, type PageAutomationModule } from "./pages";

const SCOPE = { serverId: "server", workspaceId: "workspace" };
const PAGE = { browserId: "tab", url: "http://localhost:3000/", title: "", loading: false };
const STATE: PageState = { ...PAGE, canGoBack: false, canGoForward: false, error: "" };
const PICTURE = { png: "cGljdHVyZQ==", width: 800, height: 600, painted: true };

/** One open page, and what it was told to do. */
function openPage(overrides: Partial<PageAutomationModule> = {}) {
  const calls: unknown[] = [];
  let log: (message: PageConsoleMessage) => void = () => undefined;
  let report: (state: PageState) => void = () => undefined;
  const note =
    (name: string) =>
    async (_browserId: string, ...input: unknown[]) => {
      calls.push([name, ...input]);
    };
  const pages: PageAutomationModule = {
    goBack: note("goBack"),
    goForward: note("goForward"),
    reload: note("reload"),
    getPageState: async () => STATE,
    navigate: note("navigate"),
    evaluateExpression: async () => JSON.stringify("null"),
    beginCommand: async () => 0,
    endCommand: async () => [],
    emulateFocus: async () => undefined,
    sendPointer: async (_browserId, { type, x, y, button }) => {
      calls.push([type, x, y, button]);
    },
    pressKey: note("pressKey"),
    insertText: note("insertText"),
    chooseFiles: note("chooseFiles"),
    takePicture: async () => PICTURE,
    observeConsole: async () => undefined,
    getResponses: async () => [],
    onPageState: (handler) => {
      report = handler;
    },
    onConsoleMessage: (handler) => {
      log = handler;
    },
    ...overrides,
  };
  const automation = createPageAutomation(pages);
  automation.register("tab", SCOPE);
  const run = (command: { command: string; args: Record<string, unknown> }) =>
    automation.execute(
      {
        type: "browser.automation.execute.request",
        requestId: "request",
        workspaceId: SCOPE.workspaceId,
        command,
      } as Parameters<typeof automation.execute>[0],
      { serverId: SCOPE.serverId, uploadRoot: null },
    );
  return {
    automation,
    calls,
    run,
    log: (message: PageConsoleMessage) => log(message),
    report: (state: PageState) => report(state),
  };
}

describe("page automation", () => {
  it("lists the pages of the agent's workspace, and which of them is in front", async () => {
    const { automation, run } = openPage();
    automation.register("elsewhere", { ...SCOPE, workspaceId: "other" });
    automation.setActiveBrowser(SCOPE, "tab");

    expect(await run({ command: "list_tabs", args: {} })).toMatchObject({
      ok: true,
      result: { tabs: [{ browserId: "tab", title: "localhost:3000", isActive: true }] },
    });

    automation.unregister("tab");
    expect(await run({ command: "list_tabs", args: {} })).toMatchObject({ result: { tabs: [] } });
  });

  it("says that a page is closed once the native module has it no more", async () => {
    const { run } = openPage({ getPageState: async () => null });

    expect(await run({ command: "reload", args: { browserId: "tab" } })).toMatchObject({
      ok: false,
      error: { code: "browser_tab_closed" },
    });
  });

  it("presses a key once, with its character only if it types one", async () => {
    const { calls, run } = openPage();

    for (const key of ["a", "Enter"]) {
      await run({ command: "keypress", args: { browserId: "tab", key } });
    }

    expect(calls).toEqual([
      ["pressKey", "a", "a"],
      ["pressKey", "Enter", ""],
    ]);
  });

  it("reports the dialogs that opened during the command", async () => {
    const dialog = { message: "Sure?", defaultValue: "", timestamp: 5 };
    const { run } = openPage({
      endCommand: async () => [
        { ...dialog, type: "alert", accepted: true },
        { ...dialog, type: "confirm", accepted: false },
      ],
    });

    expect(await run({ command: "keypress", args: { browserId: "tab", key: "a" } })).toMatchObject({
      dialogs: [
        { type: "alert", action: "accepted" },
        { type: "confirm", action: "dismissed" },
      ],
    });
  });

  it("waits for a page to paint before it takes a picture", async () => {
    let pictures = 0;
    const { run } = openPage({
      takePicture: async () => ({ ...PICTURE, painted: ++pictures > 2 }),
    });

    expect(
      await run({ command: "screenshot", args: { browserId: "tab", fullPage: false } }),
    ).toMatchObject({ ok: true, result: { dataBase64: PICTURE.png, width: 800, height: 600 } });
    expect(pictures).toBe(3);
  });

  it("adds the statuses that the page does not know to its network log", async () => {
    const entry = { startTime: 1, duration: 2 };
    const entries = [
      { ...entry, url: "http://localhost:3000/gone" },
      { ...entry, url: "http://localhost:3000/told", status: 204 },
    ];
    const { log, run } = openPage({
      evaluateExpression: async () => JSON.stringify(JSON.stringify(entries)),
      getResponses: async () => entries.map(({ url }) => ({ url, status: 404 })),
    });
    await run({ command: "list_tabs", args: {} });
    log({ browserId: "tab", level: 3, message: "broken", source: PAGE.url, line: 7 });

    expect(
      await run({ command: "logs", args: { browserId: "tab", maxEntries: 10 } }),
    ).toMatchObject({
      result: {
        console: [{ level: "3", message: "broken", source: PAGE.url, line: 7 }],
        network: [{ status: 404 }, { status: 204 }],
      },
    });
  });

  it("asks a page before it leaves it, unless the page did not load", async () => {
    const evaluated: string[] = [];
    const { calls, report, run } = openPage({
      evaluateExpression: async (_browserId, expression) => {
        evaluated.push(expression);
        return "null";
      },
      getPageState: async () => ({ ...STATE, error: evaluated.length > 0 ? "refused" : "" }),
    });

    await run({ command: "reload", args: { browserId: "tab" } });
    expect(evaluated).toHaveLength(1);
    expect(evaluated[0]).toContain("location.reload()");
    report({ ...STATE, error: "refused" });
    await run({ command: "reload", args: { browserId: "tab" } });
    expect(evaluated).toHaveLength(1);
    expect(calls).toEqual([["reload", false]]);
  });
});
