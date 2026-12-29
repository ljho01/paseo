import type { MenuItemSpec } from "@react-native-gpui/core/desktop";
import { expect, it } from "vitest";
import type { ClaimedShortcut } from "../src/keyboard";
import { installApplicationMenu, MENU_KEYS, stepZoom } from "./application-menu";

/** Stands in for the runtime's application menu. */
class FakeMenu {
  public constructor(public items: MenuItemSpec[]) {}

  public async get() {
    return { items: this.items };
  }

  public async setApplicationMenu(items: MenuItemSpec[] | null) {
    this.items = items ?? [];
  }

  public item(id: string) {
    const item = this.items
      .flatMap((entry) => (entry.type === "submenu" ? entry.items : [entry]))
      .find((entry) => entry.type === "item" && entry.id === id);
    if (item?.type !== "item") throw new Error(`No menu item ${id}`);
    return item;
  }
}

class FakeWindow {
  public factor = 1;

  public async getZoomFactor() {
    return this.factor;
  }

  public async setZoomFactor(factor: number) {
    this.factor = factor;
  }
}

function runtimeMenu() {
  return new FakeMenu([
    {
      type: "submenu",
      label: "Paseo",
      items: [
        { type: "item", id: "role:hide", label: "Hide", role: "hide", accelerator: "secondary-h" },
        { type: "separator" },
        { type: "item", id: "role:quit", label: "Quit", role: "quit", accelerator: "secondary-q" },
      ],
    },
    { type: "role", role: "editMenu" },
    // The runtime expands this role to a menu with Close, bound to Command+W or Control+W.
    { type: "role", role: "windowMenu" },
    { type: "role", role: "helpMenu" },
  ]);
}

function setup({ dev = false, window = new FakeWindow() } = {}) {
  const reloads: { ignoreCache: boolean }[] = [];
  const popup = { hasKeyboard: false, commands: [] as string[] };
  let onClaims = (_claims: readonly ClaimedShortcut[]) => {};
  const options = {
    dev,
    window,
    commandPopup: async (command: string) => {
      if (popup.hasKeyboard) popup.commands.push(command);
      return popup.hasKeyboard;
    },
    reload: async (reload: { ignoreCache: boolean }) => void reloads.push(reload),
    subscribeKeyClaims: (listener: typeof onClaims) => {
      onClaims = listener;
      listener([]);
    },
  };
  const claim = (claims: readonly ClaimedShortcut[]) => onClaims(claims);
  return { menu: runtimeMenu(), window, reloads, popup, options, claim };
}

/** Each menu as its label or role, with its items spelled the same way. */
function outline(items: MenuItemSpec[]): unknown[] {
  return items.map((item) => {
    if (item.type === "submenu") return { [item.label]: outline(item.items) };
    if (item.type === "separator") return "-";
    if (item.type === "role") return `role:${item.role}`;
    return item.accelerator ? `${item.label} ${item.accelerator}` : item.label;
  });
}

const RELEASE_MENUS = [
  { Paseo: ["Hide", "-", "Quit"] },
  { File: ["New Window CmdOrCtrl+Shift+N"] },
  "role:editMenu",
  {
    View: [
      "Zoom In CmdOrCtrl+=",
      "Zoom Out CmdOrCtrl+-",
      "Actual Size CmdOrCtrl+0",
      "-",
      "Reload CmdOrCtrl+R",
      "Force Reload CmdOrCtrl+Shift+R",
      "Toggle Perf Monitor",
      "-",
      "role:toggleFullscreen",
    ],
  },
  { Window: ["role:minimize", "role:zoom", "-", "role:bringAllToFront"] },
];

it("has the menus of the Electron app in a release build", async () => {
  const { menu, options } = setup();

  await installApplicationMenu(menu, options);

  expect(outline(menu.items)).toEqual(RELEASE_MENUS);
});

it("leaves the Help menu to the runtime in a dev build", async () => {
  const { menu, options } = setup({ dev: true });

  await installApplicationMenu(menu, options);

  expect(outline(menu.items)).toEqual([...RELEASE_MENUS, "role:helpMenu"]);
});

// Reload runs the bundle again, and the native menu keeps what the last run set.
it("keeps the same menus when installed again after a reload", async () => {
  const { menu, options } = setup();
  await installApplicationMenu(menu, options);

  await installApplicationMenu(menu, options);

  expect(outline(menu.items)).toEqual(RELEASE_MENUS);
});

// `multi-window.native.test.ts` presses it, also when no window is open.
it("offers New Window whatever is open, and leaves it to Rust", async () => {
  const { menu, options } = setup();

  await installApplicationMenu(menu, options);

  expect(menu.item("file:new-window")).toEqual({
    type: "item",
    id: "file:new-window",
    label: "New Window",
    accelerator: "CmdOrCtrl+Shift+N",
  });
});

it("leaves an item without its keys while the app acts on them", async () => {
  const { menu, options, claim } = setup();
  await installApplicationMenu(menu, options);

  claim([{ code: "KeyN", shift: true, alt: false, meta: true }]);
  expect(menu.item("file:new-window")).not.toHaveProperty("accelerator");
  expect(menu.item("view:reload").accelerator).toBe("CmdOrCtrl+R");

  claim(MENU_KEYS);
  expect(JSON.stringify(menu.items)).not.toContain("accelerator");

  claim([{ code: "KeyN", shift: true, alt: false, ctrl: true }]);
  expect(outline(menu.items)).toEqual(RELEASE_MENUS);
});

it("reloads, and says when the cache does not count", async () => {
  const { menu, reloads, options } = setup();
  await installApplicationMenu(menu, options);

  menu.item("view:reload").onPress?.();
  menu.item("view:force-reload").onPress?.();

  await expect.poll(() => reloads).toEqual([{ ignoreCache: false }, { ignoreCache: true }]);
});

it("reloads and zooms a browser popup that has the keyboard, and not the app", async () => {
  const { menu, window, reloads, popup, options } = setup();
  await installApplicationMenu(menu, options);
  popup.hasKeyboard = true;

  for (const id of ["reload", "force-reload", "zoom-in", "zoom-out", "actual-size"]) {
    menu.item(`view:${id}`).onPress?.();
  }

  await expect
    .poll(() => popup.commands)
    .toEqual(["reload", "force-reload", "zoom-in", "zoom-out", "actual-size"]);
  expect(reloads).toEqual([]);
  expect(window.factor).toBe(1);
});

it("steps the zoom by Electron's half levels and comes back to the same sizes", async () => {
  const window = new FakeWindow();

  await stepZoom(window, 1);
  expect(window.factor).toBeCloseTo(1.095, 3);
  // The runtime reports the factor in single precision.
  window.factor = Math.fround(window.factor);
  await stepZoom(window, 1);
  expect(window.factor).toBeCloseTo(1.2, 5);
  await stepZoom(window, -1);
  await stepZoom(window, -1);
  expect(window.factor).toBeCloseTo(1, 5);
  await stepZoom(window, -1);
  await stepZoom(window, 0);
  expect(window.factor).toBe(1);
});

it("makes every step of a held shortcut", async () => {
  const { menu, window, options } = setup();
  await installApplicationMenu(menu, options);
  for (let press = 0; press < 4; press += 1) menu.item("view:zoom-in").onPress?.();
  await expect.poll(() => window.factor).toBeCloseTo(1.44, 5);
});
