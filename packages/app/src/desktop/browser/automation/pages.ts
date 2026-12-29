import { Buffer } from "buffer";
import type {
  BrowserAutomationConsoleLogEntry,
  BrowserAutomationDialogEvent,
} from "@getpaseo/protocol/browser-automation/rpc-schemas";
import type {
  AutomationExecutionContext,
  BrowserRegistry,
  TabContents,
  TabImage,
} from "../../../../../desktop/src/features/browser-automation/service";
import {
  BrowserTabClosedError,
  executeAutomationCommand,
} from "../../../../../desktop/src/features/browser-automation/service";
import { MAX_DIALOGS_PER_COMMAND } from "../../../../../desktop/src/features/browser-automation/dialog-handling";
import type { IsolatedKeyboardInputEvent } from "../../../../../desktop/src/features/browser-automation/trusted-input";
import type {
  PageConsoleMessage,
  PageDialog,
  PagePicture,
  PagePointer,
  PageResponse,
  PageState,
} from "../../../../../paseo-browser/src";

/**
 * Lets the commands of Electron's browser automation act on the pages of the GPUI app.
 *
 * Electron's `service.ts` decides what a command does and answers. It reaches a page through
 * `TabContents`, which is Electron's `webContents` and a few commands of Chromium's debugger. This
 * is the same interface over the native browser module.
 */

type AutomationRequest = Parameters<typeof executeAutomationCommand>[0];
type AutomationPayload = Awaited<ReturnType<typeof executeAutomationCommand>>;
export type BrowserScope = NonNullable<ReturnType<BrowserRegistry["getBrowserScope"]>>;

/** The part of the native browser module that automation uses. */
export interface PageAutomationModule {
  goBack(browserId: string): void;
  goForward(browserId: string): void;
  reload(browserId: string, ignoreCache: boolean): void;
  getPageState(browserId: string): Promise<PageState | null>;
  navigate(browserId: string, url: string): Promise<void>;
  evaluateExpression(browserId: string, expression: string): Promise<string | null>;
  beginCommand(browserId: string): Promise<number>;
  endCommand(browserId: string, first: number): Promise<PageDialog[]>;
  emulateFocus(browserId: string): Promise<void>;
  sendPointer(browserId: string, input: PagePointer): Promise<void>;
  pressKey(browserId: string, key: string, text: string): Promise<void>;
  insertText(browserId: string, text: string): Promise<void>;
  chooseFiles(browserId: string, expression: string, files: string[]): Promise<void>;
  takePicture(browserId: string, fullPage: boolean): Promise<PagePicture | null>;
  observeConsole(browserId: string): Promise<void>;
  getResponses(browserId: string): Promise<PageResponse[]>;
  onPageState(handler: (state: PageState) => void): unknown;
  onConsoleMessage(handler: (message: PageConsoleMessage) => void): unknown;
}

const MAX_CONSOLE_MESSAGES = 200;
const PAINT_RETRY_MS = 50;
/** How long a move in the history waits for the page to ask whether it may leave. */
const LEAVE_TIMEOUT_MS = 500;

// The service only looks for a pixel that is not clear.
const PAINTED = Buffer.from([0, 0, 0, 255]);
const CLEAR = Buffer.from([0, 0, 0, 0]);

const POINTER_TYPES: Record<string, string> = {
  mouseMoved: "move",
  mousePressed: "down",
  mouseReleased: "up",
  mouseWheel: "wheel",
};

const PAGE_SIZE_EXPRESSION = `(({ scrollWidth, scrollHeight }) => ({
  width: scrollWidth,
  height: scrollHeight,
}))(document.scrollingElement ?? { scrollWidth: innerWidth, scrollHeight: innerHeight })`;

function toImage(picture: PagePicture): TabImage {
  return {
    toPNG: () => Buffer.from(picture.png, "base64"),
    getSize: () => ({ width: picture.width, height: picture.height }),
    toBitmap: () => (picture.painted ? PAINTED : CLEAR),
  };
}

function toPointer(params: Record<string, unknown>): PagePointer {
  const number = (name: string) => (typeof params[name] === "number" ? params[name] : 0);
  return {
    type: POINTER_TYPES[String(params.type)] ?? String(params.type),
    x: number("x"),
    y: number("y"),
    button: typeof params.button === "string" ? params.button : "none",
    clickCount: number("clickCount"),
    modifiers: number("modifiers"),
    deltaX: number("deltaX"),
    deltaY: number("deltaY"),
  };
}

function toDialogEvent(dialog: PageDialog): BrowserAutomationDialogEvent {
  return {
    type: dialog.type as BrowserAutomationDialogEvent["type"],
    message: dialog.message,
    defaultValue: dialog.defaultValue,
    action: dialog.accepted ? "accepted" : "dismissed",
    timestamp: dialog.timestamp,
  };
}

let nextContentsId = 1;

class PageContents implements TabContents {
  public readonly id = nextContentsId++;
  public state: PageState;
  public closed = false;
  private readonly consoleMessages: BrowserAutomationConsoleLogEntry[] = [];
  /** Input the page has not seen yet. What reads the page has to come after it. */
  private input: Promise<void> = Promise.resolve();
  private key: { name: string; text: string } | null = null;
  private lastPicture: PagePicture | null = null;
  private onLeft: () => void = () => undefined;
  /** The element that an upload is for. */
  private element = "";

  public constructor(
    private readonly browserId: string,
    private readonly pages: PageAutomationModule,
  ) {
    this.state = {
      browserId,
      url: "",
      title: "",
      loading: false,
      canGoBack: false,
      canGoForward: false,
      error: "",
    };
    this.observeConsole();
  }

  public observeConsole(): void {
    this.pages.observeConsole(this.browserId).catch(() => undefined);
  }

  public async refresh(): Promise<void> {
    const state = await this.pages.getPageState(this.browserId);
    if (state) this.state = state;
    this.closed = state === null;
  }

  public update(state: PageState): void {
    if (state.loading || state.url !== this.state.url) this.onLeft();
    this.state = state;
  }

  public log({ level, message, source, line }: PageConsoleMessage): void {
    this.consoleMessages.push({
      level: String(level),
      message,
      ...(source ? { source } : {}),
      line,
      timestamp: Date.now(),
    });
    if (this.consoleMessages.length > MAX_CONSOLE_MESSAGES) this.consoleMessages.shift();
  }

  public getURL = () => this.state.url;
  // Chromium calls a page without a title by its address.
  public getTitle = () =>
    this.state.title || this.state.url.replace(/^https?:\/\//, "").replace(/\/$/, "");
  public canGoBack = () => this.state.canGoBack;
  public canGoForward = () => this.state.canGoForward;
  public isLoading = () => this.state.loading;
  public isDestroyed = () => this.closed;
  public getConsoleMessages = () => [...this.consoleMessages];
  public goBack = () => this.leave("history.back()", () => this.pages.goBack(this.browserId));
  public goForward = () =>
    this.leave("history.forward()", () => this.pages.goForward(this.browserId));
  public reload = () =>
    this.leave("location.reload()", () => this.pages.reload(this.browserId, false));
  public loadURL = (url: string) => this.pages.navigate(this.browserId, url);
  // WebKit draws the page anew for each picture.
  public invalidate = () => undefined;
  public withFrameProduction = <T>(capture: () => Promise<T>) => capture();

  public async executeJavaScript(code: string): Promise<unknown> {
    await this.input;
    const json = await this.pages.evaluateExpression(this.browserId, code);
    return json === null ? undefined : JSON.parse(json);
  }

  public async getResponseStatuses(): Promise<ReadonlyMap<string, number>> {
    const responses = await this.pages.getResponses(this.browserId);
    return new Map(responses.map(({ url, status }) => [url, status]));
  }

  public async captureFrame(signal: AbortSignal): Promise<TabImage> {
    while (!signal.aborted) {
      const picture = await this.takePicture(false);
      if (picture?.painted) return toImage(picture);
      await new Promise((resolve) => setTimeout(resolve, PAINT_RETRY_MS));
    }
    throw signal.reason;
  }

  public decodePng(): TabImage {
    if (!this.lastPicture) throw new Error("No frame was captured");
    return toImage(this.lastPicture);
  }

  private async takePicture(fullPage: boolean): Promise<PagePicture | null> {
    await this.input;
    if (this.closed) throw new BrowserTabClosedError();
    this.lastPicture = await this.pages.takePicture(this.browserId, fullPage);
    return this.lastPicture;
  }

  /** Electron's down, character and up of one key are one press to the native module. */
  public sendInputEvent(event: IsolatedKeyboardInputEvent): void {
    if (event.type === "keyDown") {
      this.key = { name: event.keyCode, text: "" };
    } else if (event.type === "char" && this.key) {
      this.key.text = event.keyCode;
    } else if (event.type === "keyUp" && this.key) {
      const { name, text } = this.key;
      this.key = null;
      void this.enqueue(() => this.pages.pressKey(this.browserId, name, text)).catch(
        () => undefined,
      );
    }
  }

  public insertText(text: string): Promise<void> {
    return this.enqueue(() => this.pages.insertText(this.browserId, text));
  }

  /**
   * Leaves the page by its own script, because WebKit's own commands do not ask it whether they
   * may. The timer is for the question to come before the end of this command.
   */
  private leave(script: string, leaveFailedPage: () => void): void {
    if (this.state.error) return leaveFailedPage();
    void this.enqueue(async () => {
      const left = `new Promise((resolve) => { ${script}; setTimeout(resolve, 10); })`;
      await Promise.race([
        this.pages.evaluateExpression(this.browserId, left).catch(() => null),
        new Promise<void>((resolve) => {
          this.onLeft = resolve;
          setTimeout(resolve, LEAVE_TIMEOUT_MS);
        }),
      ]);
    });
  }

  private enqueue(act: () => Promise<void>): Promise<void> {
    const done = this.input.then(act);
    this.input = done.catch(() => undefined);
    return done;
  }

  public async captureDialogs<T>(
    task: () => Promise<T>,
  ): Promise<{ result: T; dialogs: BrowserAutomationDialogEvent[] }> {
    const first = await this.pages.beginCommand(this.browserId);
    let dialogs: PageDialog[] = [];
    let result: T;
    try {
      // A page of Electron's is always visible and focused, also behind other windows.
      await this.pages.emulateFocus(this.browserId);
      result = await task();
      await this.input;
    } finally {
      dialogs = await this.pages.endCommand(this.browserId, first);
    }
    return {
      result,
      dialogs: dialogs.slice(0, MAX_DIALOGS_PER_COMMAND).map(toDialogEvent),
    };
  }

  public async sendDebugCommand(
    command: string,
    params: Record<string, unknown> = {},
  ): Promise<unknown> {
    switch (command) {
      case "Emulation.setFocusEmulationEnabled":
        return this.pages.emulateFocus(this.browserId);
      case "Input.dispatchMouseEvent":
        return this.enqueue(() => this.pages.sendPointer(this.browserId, toPointer(params)));
      case "Page.getLayoutMetrics":
        return { cssContentSize: await this.executeJavaScript(PAGE_SIZE_EXPRESSION) };
      case "Page.captureScreenshot": {
        const picture = await this.takePicture(true);
        return { data: picture?.png };
      }
      case "Runtime.evaluate": {
        this.element = String(params.expression);
        const exists = await this.executeJavaScript(`(${this.element}) != null`);
        return { result: exists ? { objectId: "element" } : { subtype: "null" } };
      }
      case "DOM.describeNode":
        return { node: { backendNodeId: 1 } };
      case "DOM.setFileInputFiles":
        return this.pages.chooseFiles(this.browserId, this.element, params.files as string[]);
      default:
        throw new Error(`${command} is not available in WebKit`);
    }
  }
}

export function createPageAutomation(pages: PageAutomationModule) {
  const scopes = new Map<string, BrowserScope>();
  const contents = new Map<string, PageContents>();
  const activeBrowserIds = new Map<string, string | null>();
  const workspaceKey = ({ serverId, workspaceId }: BrowserScope) =>
    JSON.stringify([serverId, workspaceId]);

  pages.onPageState((state) => {
    const page = contents.get(state.browserId);
    page?.update(state);
  });
  pages.onConsoleMessage((message) => contents.get(message.browserId)?.log(message));

  const registry: BrowserRegistry = {
    listRegisteredBrowserIdsForWorkspace: (scope) =>
      [...scopes].flatMap(([browserId, owner]) =>
        workspaceKey(owner) === workspaceKey(scope) ? [browserId] : [],
      ),
    getTabContents: (browserId) => contents.get(browserId) ?? null,
    getBrowserScope: (browserId) => scopes.get(browserId) ?? null,
    getWorkspaceActiveBrowserId: (scope) => activeBrowserIds.get(workspaceKey(scope)) ?? null,
  };

  return {
    /** The page belongs to the workspace. Call it each time the page opens. */
    register(browserId: string, scope: BrowserScope): void {
      scopes.set(browserId, scope);
      contents.get(browserId)?.observeConsole();
    },
    unregister(browserId: string): void {
      const page = contents.get(browserId);
      if (page) page.closed = true;
      contents.delete(browserId);
      scopes.delete(browserId);
    },
    setActiveBrowser(scope: BrowserScope, browserId: string | null): void {
      activeBrowserIds.set(workspaceKey(scope), browserId);
    },
    async execute(
      request: AutomationRequest,
      context: AutomationExecutionContext,
    ): Promise<AutomationPayload> {
      const scope = {
        serverId: context.serverId.trim(),
        workspaceId: request.workspaceId?.trim() ?? "",
      };
      await Promise.all(
        registry.listRegisteredBrowserIdsForWorkspace(scope).map(async (browserId) => {
          let page = contents.get(browserId);
          if (!page) {
            page = new PageContents(browserId, pages);
            contents.set(browserId, page);
          }
          await page.refresh();
        }),
      );
      return executeAutomationCommand(request, registry, context);
    },
  };
}
