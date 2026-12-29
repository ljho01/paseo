// @vitest-environment jsdom

import { cleanup, render, waitFor } from "@testing-library/react";
import { Fragment, useEffect, type FocusEvent, type Ref } from "react";
import type { View } from "react-native";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { noteBlurred, noteFocused } from "@/keyboard/focused-view.gpui";
import {
  subscribeGpuiKeyClaims,
  type GpuiClaimedKey,
} from "@/keyboard/internal/sources/hardware.gpui";
import {
  focusFirstMenuItem,
  navigateMenuKeyboard,
  useMenuControlsRef,
  useMenuItemRef,
} from "./keyboard-navigation.gpui";

const SURFACE_ID = "menu-surface";

function Item({ name }: { name: string }) {
  const ref = useMenuItemRef(false) as unknown as Ref<HTMLButtonElement>;
  return (
    <button type="button" ref={ref} data-testid={name} tabIndex={-1}>
      {name}
    </button>
  );
}

function Buttons() {
  const ref = useMenuControlsRef() as unknown as Ref<HTMLDivElement>;
  return <div ref={ref} />;
}

function Menu({ items, buttonsAfter }: { items: readonly string[]; buttonsAfter?: string }) {
  useEffect(() => focusFirstMenuItem(SURFACE_ID), []);
  return (
    <>
      <button type="button" data-testid="backdrop">
        backdrop
      </button>
      <div id={SURFACE_ID}>
        {items.map((name) => (
          <Fragment key={name}>
            <Item name={name} />
            {name === buttonsAfter ? <Buttons /> : null}
          </Fragment>
        ))}
        <button type="button" data-testid="stop">
          stop
        </button>
      </div>
    </>
  );
}

// What `KeyboardRoot` tells the keyboard about focus.
const noteFocus = (event: FocusEvent) => noteFocused(event.target as unknown as View, true);
const noteBlur = (event: FocusEvent) => noteBlurred(event.target as unknown as View);

function openMenu(items: readonly string[], buttonsAfter?: string) {
  const menuWith = (names: readonly string[]) => (
    <div onFocusCapture={noteFocus} onBlurCapture={noteBlur}>
      <Menu items={names} buttonsAfter={buttonsAfter} />
    </div>
  );
  const view = render(menuWith(items));
  const show = (names: readonly string[]) => view.rerender(menuWith(names));
  const focused = () => (document.activeElement as HTMLElement).dataset.testid;
  // `KeyboardRoot` moves focus itself for a claimed Tab that nobody prevented.
  const press = (key: string, shiftKey = false) => {
    let isPrevented = false;
    navigateMenuKeyboard({
      key,
      code: key,
      repeat: false,
      altKey: false,
      ctrlKey: false,
      metaKey: false,
      shiftKey,
      preventDefault: () => {
        isPrevented = true;
      },
    } as Parameters<typeof navigateMenuKeyboard>[0]);
    return isPrevented;
  };
  return { ...view, show, focused, press };
}

describe("menu keys on GPUI", () => {
  let claims: readonly GpuiClaimedKey[] = [];
  let unsubscribe = () => {};
  const claimsTab = () => claims.some((claim) => "code" in claim && claim.code === "Tab");

  beforeEach(() => {
    unsubscribe = subscribeGpuiKeyClaims((next) => {
      claims = next;
    });
  });
  afterEach(() => {
    cleanup();
    unsubscribe();
  });

  it("brings focus back to the first item for Tab on an item", () => {
    const menu = openMenu(["copy", "rename", "archive"]);
    menu.press("ArrowDown");
    expect(menu.focused()).toBe("rename");

    expect(claimsTab()).toBe(true);
    expect(menu.press("Tab")).toBe(true);
    expect(menu.focused()).toBe("copy");
  });

  it("leaves Tab to the renderer on an item with a row's buttons after it", () => {
    const menu = openMenu(["manage", "archive"], "manage");
    expect(menu.focused()).toBe("manage");
    expect(menu.press("Tab")).toBe(false);

    menu.press("ArrowDown");
    expect(menu.press("Tab")).toBe(true);
    expect(menu.focused()).toBe("manage");
  });

  it("leaves Shift+Tab, and Tab on any other control, to the renderer", () => {
    const menu = openMenu(["copy", "rename"]);

    expect(menu.press("Tab", true)).toBe(false);
    menu.getByTestId("stop").focus();
    expect(claimsTab()).toBe(false);
    expect(menu.press("Tab")).toBe(false);
  });

  it("claims Tab only while the menu is open", () => {
    const menu = openMenu(["copy"]);
    expect(claimsTab()).toBe(true);

    menu.unmount();

    expect(claimsTab()).toBe(false);
  });

  it("focuses the first item of a page whose rows arrive a commit later", async () => {
    const menu = openMenu([]);
    menu.show(["bug", "docs"]);

    await waitFor(() => expect(menu.focused()).toBe("bug"));
  });

  it("focuses the first item when the one with the focus goes away", async () => {
    const menu = openMenu(["archive finished", "first", "second"]);
    menu.press("ArrowDown");
    expect(menu.focused()).toBe("first");

    menu.show(["archive finished", "second"]);

    await waitFor(() => expect(menu.focused()).toBe("archive finished"));
  });

  it("leaves the focus where it is when another item goes away", async () => {
    const menu = openMenu(["archive finished", "first", "second"]);
    menu.press("ArrowUp");
    expect(menu.focused()).toBe("second");

    menu.show(["archive finished", "second"]);
    await Promise.resolve();

    expect(menu.focused()).toBe("second");
  });

  it("focuses nothing of its own in a menu without items", () => {
    const menu = openMenu([]);

    expect(menu.focused()).toBeUndefined();
    expect(claimsTab()).toBe(false);
  });
});
