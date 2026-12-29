import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import type { QueryMatch } from "@react-native-gpui/driver";
import { afterAll, beforeAll, expect, test, vi } from "vitest";
import { connectGpuiDriver, type GpuiDriver } from "./driver-client";

// Opens and closes windows of the compiled GPUI app. It changes drafts and tabs, so point the app's
// isolated daemon at a disposable workspace, listed first in the sidebar, with two agents.
const endpoint = process.env.PASEO_GPUI_TEST_URL;
const token = process.env.PASEO_GPUI_TEST_TOKEN;
const multiWindowScene = process.env.PASEO_GPUI_TEST_SCENE === "multi-window";
const skipped = !endpoint || !multiWindowScene;

const WORKSPACE = "sidebar-workspace-row-";
const AGENT_TAB = "workspace-tab-agent_";
const PATIENCE = { timeout: 30_000, interval: 100 };

let driver: GpuiDriver;

beforeAll(async () => {
  if (skipped) return;
  if (!token) throw new Error("PASEO_GPUI_TEST_TOKEN is required");
  driver = await connectGpuiDriver({ endpoint: endpoint!, token });
});

afterAll(() => driver?.close());

async function openWindows(): Promise<number[]> {
  const { windows } = await driver.request<{ windows: { windowId: number }[] }>("listWindows");
  return windows.map((window) => window.windowId);
}

function windowOf(windowId: number) {
  const request = <T = unknown>(method: string, params: Record<string, unknown> = {}) =>
    driver.request<T>(method, { ...params, windowId });

  async function shown(testID: string, exact = false): Promise<QueryMatch[]> {
    const found = await request<QueryMatch[]>("query", { by: "testID", value: testID, exact });
    return found
      .filter((match) => match.visible && (match.frame?.width ?? 0) > 0)
      .sort((left, right) => left.frame!.x - right.frame!.x);
  }
  async function view(testID: string, index = 0): Promise<QueryMatch> {
    return vi.waitFor(async () => {
      const found = (await shown(testID))[index];
      if (!found) throw new Error(`Window ${windowId} shows no ${testID}`);
      return found;
    }, PATIENCE);
  }
  const click = async (testID: string, index = 0) =>
    request("click", { tag: (await view(testID, index)).tag });
  const press = (key: string) => request("press", { key });
  const focused = async () => (await request<{ focusedTag: number }>("focusReadout")).focusedTag;

  return {
    windowId,
    shown,
    view,
    click,
    press,
    title: async () => (await request<{ title: string }>("windowState")).title,
    type: async (text: string) => request("type", { tag: await focused(), text }),
    /** Puts the caret in the composer. */
    compose: () => click("message-input-root"),
    draft: async () => (await request<{ text: string }>("getProps", { tag: await focused() })).text,
    close: () => request("osCloseWindow"),
  };
}

type AppWindow = ReturnType<typeof windowOf>;

/** The window that `act` opens, once it shows the sidebar. */
async function openedBy(act: () => Promise<unknown>): Promise<AppWindow> {
  const before = await openWindows();
  await act();
  const windowId = await vi.waitFor(async () => {
    const opened = (await openWindows()).find((id) => !before.includes(id));
    if (opened === undefined) throw new Error("No window has opened");
    return opened;
  }, PATIENCE);
  const opened = windowOf(windowId);
  await opened.view(WORKSPACE);
  return opened;
}

const newWindow = () =>
  openedBy(() => driver.request("triggerMenuItem", { id: "file:new-window" }));

/** What `read` gives once it has given the same for a second. */
async function settled(read: () => Promise<string>): Promise<string> {
  let value = "";
  await expect
    .poll(
      async () => {
        const before = value;
        value = await read();
        return value !== "" && value === before;
      },
      { timeout: 30_000, interval: 1_000 },
    )
    .toBe(true);
  return value;
}

/** The only window, on the workspace's first agent, and its title. */
async function firstWindow(): Promise<{ first: AppWindow; title: string }> {
  const [windowId, ...others] = await openWindows();
  for (const other of others) await windowOf(other).close();
  await expect.poll(openWindows, PATIENCE).toEqual([windowId]);
  const first = windowOf(windowId!);
  await first.click(WORKSPACE);
  // A workspace that opens for the first time adds its tabs one after another and shows the last.
  await settled(async () => (await first.shown(AGENT_TAB)).map((tab) => tab.testID).join());
  // A new window opens on the tab chosen last in any window. Choosing the tab that is shown already
  // is no choice.
  await first.click(AGENT_TAB, 1);
  await first.click(AGENT_TAB);
  return { first, title: await settled(first.title) };
}

async function clearDraft(window: AppWindow): Promise<void> {
  await window.compose();
  await window.press("secondary-a");
  await window.press("backspace");
  await expect.poll(window.draft, PATIENCE).toBe("");
}

test.skipIf(skipped)(
  "a new window opens on the tab used last, and each then goes its own way",
  async () => {
    const { first, title } = await firstWindow();

    const second = await newWindow();
    await expect.poll(second.title, PATIENCE).toBe(title);

    await second.click(AGENT_TAB, 1);
    await expect.poll(second.title, PATIENCE).not.toBe(title);
    await first.press("secondary-k");
    await first.view("command-center-input");
    expect(await second.shown("command-center-input")).toEqual([]);
    await first.press("escape");
    expect(await first.title()).toBe(title);

    await second.close();
    await expect.poll(openWindows, PATIENCE).toEqual([first.windowId]);
  },
  120_000,
);

test.skipIf(skipped)(
  "a draft reaches the other window, and outlives the one that closes while it is typed",
  async () => {
    const { first } = await firstWindow();
    await clearDraft(first);
    const second = await newWindow();
    await second.view("message-input-root");
    await second.compose();

    await first.type("from the first");
    await expect.poll(second.draft, PATIENCE).toBe("from the first");

    await second.press("end");
    await second.type(", and the last words");
    await second.close();
    await expect.poll(first.draft, PATIENCE).toBe("from the first, and the last words");
    await clearDraft(first);
  },
  120_000,
);

test.skipIf(skipped)(
  "each window has its own page for a browser tab",
  async () => {
    const visits: (string | undefined)[] = [];
    const server = createServer((request, response) => {
      if (request.url === "/page") visits.push(request.headers["user-agent"]);
      response.writeHead(request.url === "/page" ? 200 : 404, { "Content-Type": "text/html" });
      response.end("<title>Shared tab</title>");
    });
    await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
    try {
      const { port } = server.address() as AddressInfo;
      const { first } = await firstWindow();
      await first.press("secondary-t");
      await first.click("workspace-new-tab-browser");
      await first.click("browser-url-input");
      await first.type(`http://127.0.0.1:${port}/page`);
      await first.press("enter");
      await expect.poll(() => visits.length, PATIENCE).toBe(1);
      await expect.poll(first.title, PATIENCE).toBe("Shared tab");

      const second = await newWindow();
      await expect.poll(() => visits.length, PATIENCE).toBe(2);
      await expect.poll(second.title, PATIENCE).toBe("Shared tab");

      await second.close();
      await first.press("secondary-w");
      await expect.poll(first.title, PATIENCE).not.toBe("Shared tab");
    } finally {
      server.closeAllConnections();
      server.close();
    }
  },
  120_000,
);

test.skipIf(skipped || process.platform !== "darwin")(
  "the app stays without a window, and the Dock, the menu and a link each open one",
  async () => {
    const { first, title } = await firstWindow();
    const [server] = (await first.view(WORKSPACE)).testID!.slice(WORKSPACE.length).split(":");
    const otherTab = (await first.view(AGENT_TAB, 1)).testID!;
    const link = `paseo://h/${server}/agent/${otherTab.slice(AGENT_TAB.length)}`;
    const closed = async (window: AppWindow) => {
      await window.close();
      await expect.poll(openWindows, PATIENCE).toEqual([]);
    };

    await closed(first);
    const fromDock = await openedBy(() => driver.request("appReopen"));
    await expect.poll(fromDock.title, PATIENCE).toBe(title);

    await closed(fromDock);
    const fromMenu = await newWindow();
    await expect.poll(fromMenu.title, PATIENCE).toBe(title);

    await closed(fromMenu);
    const fromLink = await openedBy(() => driver.request("openUrl", { url: link }));
    await fromLink.view("message-input-root");
    await expect.poll(fromLink.title, PATIENCE).not.toBe(title);
  },
  120_000,
);
