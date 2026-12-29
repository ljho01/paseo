import type { MenuItemSpec } from "@react-native-gpui/core/desktop";
import type { ClaimedShortcut } from "../src/keyboard";

/** The part of the runtime's `Menu` this needs. */
interface ApplicationMenuHost {
  get(): Promise<{ items: MenuItemSpec[] }>;
  setApplicationMenu(items: MenuItemSpec[] | null): Promise<void>;
}

/** The part of the runtime's `DesktopWindow` this needs. */
export interface ZoomableWindow {
  getZoomFactor(): Promise<number>;
  setZoomFactor(factor: number): Promise<void>;
}

/** What the View menu can do to a popup of the built-in browser. */
type PopupCommand = "reload" | "force-reload" | "zoom-in" | "zoom-out" | "actual-size";

interface ApplicationMenuOptions {
  dev: boolean;
  window: ZoomableWindow;
  /** Runs the command in the popup that has the keyboard, and answers whether one has it. */
  commandPopup(command: PopupCommand): Promise<boolean>;
  reload(options: { ignoreCache: boolean }): Promise<void>;
  /** Calls `listener` with the keys the app acts on itself, then on every change. */
  subscribeKeyClaims(listener: (claims: readonly Partial<ClaimedShortcut>[]) => void): void;
}

/** Electron's zoom levels: each is 20% larger than the one before, and a menu step is half a level. */
const ZOOM_LEVEL_FACTOR = 1.2;
const ZOOM_STEP = 0.5;

const commandKey = (code: string, shift = false): ClaimedShortcut => ({
  code,
  shift,
  alt: false,
  meta: true,
});

const ITEM_KEYS = {
  "file:new-window": commandKey("KeyN", true),
  "view:zoom-in": commandKey("Equal"),
  "view:zoom-out": commandKey("Minus"),
  "view:actual-size": commandKey("Digit0"),
  "view:reload": commandKey("KeyR"),
  "view:force-reload": commandKey("KeyR", true),
};

/** What the settings claim to record it, with the Edit menu's keys, which yield to a claim anyway. */
export const MENU_KEYS: readonly ClaimedShortcut[] = [
  ...Object.values(ITEM_KEYS),
  ...["KeyA", "KeyC", "KeyV", "KeyX", "KeyZ"].map((code) => commandKey(code)),
  commandKey("KeyZ", true),
];

function isClaimed(keys: ClaimedShortcut, claims: readonly Partial<ClaimedShortcut>[]): boolean {
  return claims.some(
    ({ code, shift, alt, ctrl, meta }) =>
      code === keys.code &&
      shift === keys.shift &&
      alt === keys.alt &&
      ctrl === keys.ctrl &&
      meta === keys.meta,
  );
}

/** Steps the window's zoom, or goes back to its natural size. */
export async function stepZoom(window: ZoomableWindow, step: 1 | -1 | 0): Promise<void> {
  if (step === 0) return window.setZoomFactor(1);
  const factor = await window.getZoomFactor();
  // The runtime keeps the factor in single precision.
  const level =
    Math.round((Math.log(factor) / Math.log(ZOOM_LEVEL_FACTOR)) * 1000) / 1000 + step * ZOOM_STEP;
  return window.setZoomFactor(ZOOM_LEVEL_FACTOR ** level);
}

function reportFailure(work: Promise<void>): void {
  work.catch((error: unknown) => console.warn("[menu] The command failed", error));
}

/**
 * Electron's File menu. Rust opens the window (`services/windows.rs`), so that the item works when
 * none is open and no JavaScript runs.
 */
const FILE_MENU: MenuItemSpec = {
  type: "submenu",
  label: "File",
  items: [
    {
      type: "item",
      id: "file:new-window",
      label: "New Window",
      accelerator: "CmdOrCtrl+Shift+N",
    },
  ],
};

/** Electron's View menu. The perf monitor stands where its developer tools are. */
function viewMenu({
  window,
  commandPopup,
  reload,
}: Omit<ApplicationMenuOptions, "subscribeKeyClaims">): MenuItemSpec {
  const inPopupOr = (command: PopupCommand, act: () => Promise<void>) => () =>
    reportFailure(commandPopup(command).then((isDone) => (isDone ? undefined : act())));
  // A step starts from where the one before it ended, however fast they come.
  let zoomed: Promise<void> = Promise.resolve();
  const zoom = (command: PopupCommand, step: 1 | -1 | 0) =>
    inPopupOr(command, () => {
      const stepped = zoomed.then(() => stepZoom(window, step));
      zoomed = stepped.catch(() => undefined);
      return stepped;
    });
  return {
    type: "submenu",
    label: "View",
    items: [
      {
        type: "item",
        id: "view:zoom-in",
        label: "Zoom In",
        accelerator: "CmdOrCtrl+=",
        onPress: zoom("zoom-in", 1),
      },
      {
        type: "item",
        id: "view:zoom-out",
        label: "Zoom Out",
        accelerator: "CmdOrCtrl+-",
        onPress: zoom("zoom-out", -1),
      },
      {
        type: "item",
        id: "view:actual-size",
        label: "Actual Size",
        accelerator: "CmdOrCtrl+0",
        onPress: zoom("actual-size", 0),
      },
      { type: "separator" },
      {
        type: "item",
        id: "view:reload",
        label: "Reload",
        accelerator: "CmdOrCtrl+R",
        onPress: inPopupOr("reload", () => reload({ ignoreCache: false })),
      },
      {
        type: "item",
        id: "view:force-reload",
        label: "Force Reload",
        accelerator: "CmdOrCtrl+Shift+R",
        onPress: inPopupOr("force-reload", () => reload({ ignoreCache: true })),
      },
      // The runtime performs this one itself.
      { type: "item", id: "dev:perfMonitor", label: "Toggle Perf Monitor" },
      { type: "separator" },
      { type: "role", role: "toggleFullscreen" },
    ],
  };
}

const WINDOW_MENU: MenuItemSpec = {
  type: "submenu",
  label: "Window",
  items: [
    { type: "role", role: "minimize" },
    { type: "role", role: "zoom" },
    { type: "separator" },
    { type: "role", role: "bringAllToFront" },
  ],
};

// `get` spells keys as `secondary-h`, which `setApplicationMenu` rejects. An item
// with a role gets the same keys back from the role.
function withoutReportedKeys(item: MenuItemSpec): MenuItemSpec {
  if (item.type === "submenu") {
    return { ...item, items: item.items.map(withoutReportedKeys) };
  }
  if ("role" in item && "accelerator" in item) {
    const { accelerator: _, ...rest } = item;
    return rest;
  }
  return item;
}

function withoutKeysOf(ids: readonly string[], item: MenuItemSpec): MenuItemSpec {
  if (item.type === "submenu") {
    return { ...item, items: item.items.map((inner) => withoutKeysOf(ids, inner)) };
  }
  if (item.type !== "item" || !ids.includes(item.id)) return item;
  const { accelerator: _, ...rest } = item;
  return rest;
}

function isReplaced(item: MenuItemSpec): boolean {
  if (item.type === "role") return item.role === "windowMenu" || item.role === "helpMenu";
  // Reload runs the bundle again, and the menu bar still holds what the last run set.
  return item.type === "submenu" && ["File", "View", "Window"].includes(item.label);
}

function isAppMenu(item: MenuItemSpec): boolean {
  return item.type === "submenu" || (item.type === "role" && item.role === "appMenu");
}

/**
 * Gives Paseo the menus of its Electron app.
 *
 * The runtime's Window menu has a Close item. The runtime binds Command+W (Control+W off macOS)
 * to that item and takes the press before the app hears it, and Paseo closes a tab with those keys.
 *
 * It also takes the keys of every other item first, where a web page gets them before the menu. So an
 * item goes without its keys while the app claims them: one of the user's own shortcuts has them, or
 * the settings wait for a shortcut to be pressed.
 *
 * A dev build also keeps the runtime's Help menu, which lists every Developer command.
 */
export async function installApplicationMenu(
  menu: ApplicationMenuHost,
  options: ApplicationMenuOptions,
): Promise<void> {
  const { items } = await menu.get();
  const kept = items.filter((item) => !isReplaced(item)).map(withoutReportedKeys);
  const help = items.filter((item) => item.type === "role" && item.role === "helpMenu");

  const view = viewMenu(options);
  const install = (idsWithoutKeys: readonly string[]) =>
    menu.setApplicationMenu(
      [
        ...kept.filter(isAppMenu),
        FILE_MENU,
        ...kept.filter((item) => !isAppMenu(item)),
        view,
        WINDOW_MENU,
        ...(options.dev ? help : []),
      ].map((item) => withoutKeysOf(idsWithoutKeys, item)),
    );

  let installed: Promise<void> | null = null;
  let withoutKeys = "";
  options.subscribeKeyClaims((claims) => {
    const ids = Object.entries(ITEM_KEYS).flatMap(([id, keys]) =>
      isClaimed(keys, claims) ? [id] : [],
    );
    if (installed && ids.join() === withoutKeys) return;
    withoutKeys = ids.join();
    installed = install(ids);
    reportFailure(installed);
  });
  await installed;
}
