import type { CodegenTypes, TurboModule } from "react-native";
import { TurboModuleRegistry } from "react-native";

export interface PageState {
  browserId: string;
  /** The page shown, or the one a navigation is on its way to. */
  url: string;
  title: string;
  loading: boolean;
  canGoBack: boolean;
  canGoForward: boolean;
  /** Why the last navigation failed, or an empty string. */
  error: string;
}

export interface PageReference {
  browserId: string;
}

export interface PageUrl {
  browserId: string;
  url: string;
}

/** A key the page left to the app's shortcuts. `phase` is `down` or `up`. */
export interface PageKey {
  browserId: string;
  key: string;
  code: string;
  alt: boolean;
  control: boolean;
  meta: boolean;
  shift: boolean;
  repeat: boolean;
  phase: string;
}

/** CSS pixels from the top left of the page's viewport. */
export interface CaptureRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface ClipboardContent {
  text?: string;
  imageDataUrl?: string;
}

/** Input of an agent at a point of the page's viewport, in CSS pixels. */
export interface PagePointer {
  /** `move`, `down`, `up` or `wheel`. */
  type: string;
  x: number;
  y: number;
  /** `none`, `left`, `right` or `middle`. */
  button: string;
  clickCount: number;
  /** 1 for Alt, 2 for Control, 4 for Meta and 8 for Shift, added up. */
  modifiers: number;
  deltaX: number;
  deltaY: number;
}

/** A dialog that was answered for the agent. */
export interface PageDialog {
  /** `alert`, `confirm`, `prompt` or `beforeunload`. */
  type: string;
  message: string;
  defaultValue: string;
  accepted: boolean;
  timestamp: number;
}

/** How a server answered a request of the page. */
export interface PageResponse {
  url: string;
  status: number;
}

export interface PagePicture {
  /** The base64 of a PNG. */
  png: string;
  width: number;
  height: number;
  /** Whether the page has drawn anything yet. */
  painted: boolean;
}

/** What the script in the frame of a page posted to its parent. */
export interface FrameMessage {
  browserId: string;
  /** The JSON of the message, or an empty string if it has none that can be handed over. */
  json: string;
  /** Why it has none. */
  error: string;
}

export interface PageConsoleMessage {
  browserId: string;
  /** 0 for debug, 1 for info, 2 for warnings and 3 for errors. */
  level: number;
  message: string;
  source: string;
  line: number;
}

/** Calls run in order on the main thread. Calls for a page that does not exist do nothing. */
export interface Spec extends TurboModule {
  /**
   * Makes the page exist with the data of `partition`, and reports its state.
   * A page that already uses the partition is left as it is; one that uses
   * another is replaced.
   */
  openPage(browserId: string, partition: string, url: string): void;
  /**
   * Makes the page exist and show `html`, and nothing else: it has no data store
   * that lasts, follows no links but those to places in the document, and opens
   * no windows and dialogs. It reports nothing.
   */
  openDocument(browserId: string, html: string): void;
  /**
   * Like `openDocument`, for a file of this computer that WebKit can show, such as a PDF. No script
   * in it runs, and it reaches no other file.
   */
  openFile(browserId: string, url: string): void;
  /**
   * Like `openDocument`, with `html` in a frame that has an origin of its own, as an `iframe` with
   * `sandbox="allow-scripts"` in a web page. Its scripts run and talk to the app through messages:
   * `parent.postMessage` arrives as `onFrameMessage`. With the same `html` as before only `scrolls`
   * changes, which is whether the frame scrolls when its content is larger.
   */
  openFrame(browserId: string, html: string, scrolls: boolean): void;
  /** Hands the script in the frame the value of `json` in a `message` event from its parent. */
  postToFrame(browserId: string, json: string): void;
  closePage(browserId: string): void;
  goBack(browserId: string): void;
  goForward(browserId: string): void;
  reload(browserId: string, ignoreCache: boolean): void;
  stop(browserId: string): void;
  /** Gives the keyboard to the page. Resolves with whether it is on screen to take it. */
  focusPage(browserId: string): Promise<boolean>;
  /**
   * Does what the View menu says to the popup that has the keyboard: `reload`,
   * `force-reload`, `zoom-in`, `zoom-out` or `actual-size`. Resolves with whether one has it.
   */
  commandPopup(command: string): Promise<boolean>;
  /** The zoom factor of the app's window. All pages take it, also those that open later. */
  setZoomFactor(factor: number): void;
  /**
   * Runs `code` in the page. Resolves with the JSON of the value of its last
   * statement, or null if that has none, as a promise does.
   */
  evaluate(browserId: string, code: string): Promise<string | null>;
  /** A PNG data URL of the visible part of the page inside `rect`. */
  capture(browserId: string, rect: CaptureRect): Promise<string | null>;
  copyToClipboard(content: ClipboardContent): Promise<boolean>;
  /** Resolves with whether the system could open its inspector. */
  openInspector(browserId: string): Promise<boolean>;
  /** The JSON of the shortcut prefixes that pages hand to the app. */
  setShortcutPrefixes(prefixes: string): void;
  /** Deletes the partitions' data and reloads the pages that use them. */
  clearPartitions(partitions: Array<string>): Promise<void>;
  /** Closes the partitions' pages and deletes their data and stores. */
  removePartitions(partitions: Array<string>): Promise<void>;
  /**
   * Gives the pages of a remote host's partition a port of `NativePaseoBrowserProxy`,
   * and no other way to the network. Before this, `openPage` opens none there.
   */
  bindPartition(partition: string, port: number): Promise<void>;
  /** The state that `onPageState` reports, or null when the page is closed. */
  getPageState(browserId: string): Promise<PageState | null>;
  /**
   * Resolves once `url` has loaded. A load that fails rejects with Chromium's
   * text for it, such as `ERR_CONNECTION_REFUSED (-102) loading 'http://...'`.
   */
  navigate(browserId: string, url: string): Promise<void>;
  /** The JSON of the value of `expression`, once it has settled if it is a promise. */
  evaluateExpression(browserId: string, expression: string): Promise<string | null>;
  /**
   * From now on the page's dialogs are answered instead of shown: an alert is
   * accepted, anything else dismissed. Resolves with a number for `endCommand`.
   */
  beginCommand(browserId: string): Promise<number>;
  /** Resolves with the dialogs since the `beginCommand` that gave `first`. */
  endCommand(browserId: string, first: number): Promise<Array<PageDialog>>;
  /** Makes the page believe that it has the keyboard, which stays where it is. */
  emulateFocus(browserId: string): Promise<void>;
  /** Hands the page input as from a mouse, and resolves once the page has seen it. */
  sendPointer(browserId: string, input: PagePointer): Promise<void>;
  /**
   * Hands the page a press and release of the key that Electron's accelerators
   * call `key`. `text` is what the key types, or empty for one that types nothing.
   */
  pressKey(browserId: string, key: string, text: string): Promise<void>;
  /** Types `text` at the caret, as an input method does. */
  insertText(browserId: string, text: string): Promise<void>;
  /** Puts `files` in the file input that `expression` gives. */
  chooseFiles(browserId: string, expression: string, files: Array<string>): Promise<void>;
  /** Gives the page a size of its own whatever shows it, or with zeros that of its view. */
  resizePage(browserId: string, width: number, height: number): void;
  /** A picture of the viewport, or of the whole page. */
  takePicture(browserId: string, fullPage: boolean): Promise<PagePicture | null>;
  /** Reports what the page's scripts log from now on, and notes the answers to its requests. */
  observeConsole(browserId: string): Promise<void>;
  /** The last answers since then, which WebKit does not tell the page. */
  getResponses(browserId: string): Promise<Array<PageResponse>>;
  readonly onPageState: CodegenTypes.EventEmitter<PageState>;
  /** A new document can be scripted. */
  readonly onPageReady: CodegenTypes.EventEmitter<PageReference>;
  /** The page took the keyboard. */
  readonly onPageFocus: CodegenTypes.EventEmitter<PageReference>;
  readonly onPageIcon: CodegenTypes.EventEmitter<PageUrl>;
  readonly onNewTabRequest: CodegenTypes.EventEmitter<PageUrl>;
  readonly onFocusUrlRequest: CodegenTypes.EventEmitter<PageReference>;
  readonly onPageKey: CodegenTypes.EventEmitter<PageKey>;
  readonly onConsoleMessage: CodegenTypes.EventEmitter<PageConsoleMessage>;
  /** The frame starts on its document: once it is opened, and again after WebKit had to end it. */
  readonly onFrameStart: CodegenTypes.EventEmitter<PageReference>;
  readonly onFrameMessage: CodegenTypes.EventEmitter<FrameMessage>;
  /** The frame tried to leave its document. It was stopped, unless it only loaded that again. */
  readonly onFrameNavigation: CodegenTypes.EventEmitter<PageReference>;
}

export default TurboModuleRegistry.getEnforcing<Spec>("NativePaseoBrowser");
