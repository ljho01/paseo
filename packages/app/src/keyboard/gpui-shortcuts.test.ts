import { describe, expect, it, onTestFinished } from "vitest";
import { createRecordingCoreRegistries } from "@/core-actions/testing";
import type { SwitcherWorkspaceCandidate } from "@/workspace-switcher/internal/candidates";
import { createWorkspaceSwitcherSession } from "@/workspace-switcher/internal/session";
import { focusSurfaces } from "./internal/focus-surfaces";
import { createKeyboardPipeline } from "./internal/pipeline";
import { overlays } from "./internal/overlays";
import type { ClaimedShortcut } from "./internal/sources/hardware";
import { createHardwareKeyboardSource } from "./internal/sources/native";
import * as gpuiHardware from "./internal/sources/hardware.gpui";
import type { ShortcutOverrides } from "./shortcut-override-store";

// The `nativeEvent` GPUI gives a root view's `onKeyDown`: web key names, the
// physical `code`, and `metaKey` for Command on macOS.
function gpuiKey(
  key: string,
  code: string,
  modifiers: { metaKey?: boolean; ctrlKey?: boolean; shiftKey?: boolean },
) {
  return {
    key,
    code,
    repeat: false,
    altKey: false,
    shiftKey: modifiers.shiftKey ?? false,
    metaKey: modifiers.metaKey ?? false,
    ctrlKey: modifiers.ctrlKey ?? false,
  };
}

const gpuiKeySource = {
  claimPolicy: gpuiHardware.hardwareKeyboardClaimPolicy,
  subscribe: gpuiHardware.subscribeHardwareKeyboard,
  setOverlayKeys: gpuiHardware.setHardwareKeyboardOverlayKeys,
  setClaimedShortcuts: gpuiHardware.setHardwareKeyboardClaimedShortcuts,
};

function attachGpuiShortcuts(
  isMac: boolean,
  overrides: ShortcutOverrides = {},
  shortcutsEnabled = true,
) {
  const core = createRecordingCoreRegistries(overrides);
  const pipeline = createKeyboardPipeline({
    getContext: () => ({ isMac, usesDesktopBindings: true, commandCenterOpen: false }),
    keybindings: core.keybindings,
    isCapturing: () => false,
    shortcutsEnabled: () => shortcutsEnabled,
    overlays,
  });
  const source = createHardwareKeyboardSource(gpuiKeySource);
  const detach = source.attach({
    keyDown: (input) => pipeline.keyDown(input),
    keyUp: () => {},
    blur: () => {},
    commandCenterOpen: () => false,
    subscribeCommandCenter: () => () => {},
    activeScopes: () => core.scopes.getActiveScopes(),
    subscribeScopes: (listener) => core.scopes.subscribe(listener),
  });
  const publishBindings = () =>
    source.publishPolicy({
      bindings: core.keybindings.getBindings(),
      chordState: { step: 0, candidateIds: [] },
      isMac,
      usesDesktopBindings: true,
      enabled: shortcutsEnabled,
    });
  publishBindings();
  return {
    ranIds: core.ranIds,
    scopes: core.scopes,
    bindInScope(scope: string, combo: string) {
      const actionId = `${scope}.run` as const;
      core.actions.registerAction({ id: actionId, title: actionId, run() {} });
      core.keybindings.registerBinding({
        id: actionId,
        owner: scope,
        actionId,
        combo,
        when: { scope },
      });
      publishBindings();
    },
    rebind(next: ShortcutOverrides) {
      core.keybindings.setOverrides(next);
      publishBindings();
    },
    dispose() {
      detach();
      pipeline.dispose();
    },
  };
}

/** A native view's subscription to the shortcuts it has to leave to the app. */
function watchClaims() {
  let claims: readonly ClaimedShortcut[] = [];
  const unsubscribe = gpuiHardware.subscribeHardwareKeyboardClaimedShortcuts((next) => {
    claims = next;
  });
  return {
    unsubscribe,
    names: () =>
      claims.map((claim) =>
        [
          claim.ctrl && "Ctrl",
          claim.meta && "Meta",
          claim.alt && "Alt",
          claim.shift && "Shift",
          claim.code,
        ]
          .filter(Boolean)
          .join("+"),
      ),
  };
}

/** The presses the runtime is told to leave to the app, with or without a focused text input. */
function watchKeyClaims() {
  let claims: readonly gpuiHardware.GpuiClaimedKey[] = [];
  onTestFinished(
    gpuiHardware.subscribeGpuiKeyClaims((next) => {
      claims = next;
    }),
  );
  return {
    commandKeys: (inTextInput: boolean) =>
      claims.flatMap((claim) =>
        "code" in claim &&
        claim.inTextInput === inTextInput &&
        claim.meta &&
        !(claim.shift || claim.alt || claim.ctrl)
          ? [claim.code]
          : [],
      ),
    textInputKeys: () =>
      claims.flatMap((claim) => ("key" in claim && claim.inTextInput ? [claim.key] : [])),
  };
}

/** What a view is told while the terminal holds focus. */
function terminalViewClaims(isMac: boolean) {
  const releaseTerminal = focusSurfaces.declare("terminal");
  const shortcuts = attachGpuiShortcuts(isMac);
  const view = watchClaims();
  const names = view.names();
  shortcuts.dispose();
  const afterDetach = view.names();
  view.unsubscribe();
  releaseTerminal();
  return { names, afterDetach };
}

function workspaceCandidate(id: string): SwitcherWorkspaceCandidate {
  return {
    serverId: "host-a",
    workspaceId: id,
    workspaceKey: `host-a:${id}`,
    name: `Workspace ${id}`,
    title: `Workspace ${id}`,
    project: { viewKey: "proj-1", name: "paseo", id: "proj-1", repoRoot: "/repo" },
    currentBranch: `feat/${id}`,
    prHint: null,
    changeRequestNumber: null,
    activityAt: new Date("2026-12-05T00:00:00Z"),
    background: false,
    archivingAt: null,
  };
}

describe("GPUI keyboard shortcuts", () => {
  it("runs Cmd shortcuts from the root view's key events on macOS", () => {
    const shortcuts = attachGpuiShortcuts(true);

    gpuiHardware.forwardGpuiKeyEvent(gpuiKey("k", "KeyK", { metaKey: true }), "down");
    gpuiHardware.forwardGpuiKeyEvent(gpuiKey("n", "KeyN", { ctrlKey: true }), "down");
    gpuiHardware.forwardGpuiKeyEvent(gpuiKey("2", "Digit2", { metaKey: true }), "down");

    expect(shortcuts.ranIds()).toEqual([
      "paseo/command-center.toggle",
      "paseo/workspace.navigate.index",
    ]);
    shortcuts.dispose();
  });

  it("dispatches Cmd+Shift+W to close the focused pane on macOS regardless of key case or focus scope", () => {
    const shortcuts = attachGpuiShortcuts(true);
    try {
      gpuiHardware.forwardGpuiKeyEvent(
        gpuiKey("W", "KeyW", { metaKey: true, shiftKey: true }),
        "down",
      );
      const releaseComposerFocus = focusSurfaces.declare("message-input");
      try {
        gpuiHardware.forwardGpuiKeyEvent(
          gpuiKey("w", "KeyW", { metaKey: true, shiftKey: true }),
          "down",
        );
      } finally {
        releaseComposerFocus();
      }

      expect(shortcuts.ranIds()).toEqual([
        "paseo/workspace.pane.close",
        "paseo/workspace.pane.close",
      ]);
    } finally {
      shortcuts.dispose();
    }
  });

  it("runs Ctrl shortcuts from the root view's key events on Linux and Windows", () => {
    const shortcuts = attachGpuiShortcuts(false);

    gpuiHardware.forwardGpuiKeyEvent(gpuiKey("k", "KeyK", { metaKey: true }), "down");
    gpuiHardware.forwardGpuiKeyEvent(gpuiKey("k", "KeyK", { ctrlKey: true }), "down");

    expect(shortcuts.ranIds()).toEqual(["paseo/command-center.toggle"]);
    shortcuts.dispose();
  });

  it("hands a focused terminal view the Cmd shortcuts on macOS", () => {
    const { names, afterDetach } = terminalViewClaims(true);

    expect(names).toEqual(expect.arrayContaining(["Meta+KeyK", "Meta+KeyW", "Meta+Digit1"]));
    expect(names).not.toContain("Meta+KeyC");
    expect(names).not.toContain("Meta+KeyV");
    expect(afterDetach).toEqual([]);
  });

  it("leaves a focused terminal view its Ctrl keys on Linux and Windows", () => {
    const { names } = terminalViewClaims(false);

    expect(names).toEqual(expect.arrayContaining(["Ctrl+Backquote", "Alt+Digit1"]));
    for (const terminalKey of ["Ctrl+KeyC", "Ctrl+KeyK", "Ctrl+KeyW"]) {
      expect(names).not.toContain(terminalKey);
    }
  });

  it("keeps a subscribed view current as focus and bindings change", () => {
    const shortcuts = attachGpuiShortcuts(false);
    onTestFinished(shortcuts.dispose);
    const view = watchClaims();
    onTestFinished(view.unsubscribe);
    expect(view.names()).toContain("Ctrl+KeyK");

    const releaseTerminal = focusSurfaces.declare("terminal");
    onTestFinished(releaseTerminal);
    expect(view.names()).not.toContain("Ctrl+KeyK");

    releaseTerminal();
    expect(view.names()).toContain("Ctrl+KeyK");

    shortcuts.rebind({ "command-center-toggle-ctrl-k-non-mac": "Ctrl+J" });
    expect(view.names()).toContain("Ctrl+KeyJ");
    expect(view.names()).not.toContain("Ctrl+KeyK");
    gpuiHardware.forwardGpuiKeyEvent(gpuiKey("j", "KeyJ", { ctrlKey: true }), "down");
    expect(shortcuts.ranIds()).toEqual(["paseo/command-center.toggle"]);
  });

  it("claims a scoped shortcut for a subscribed view only while its scope is visible", () => {
    const shortcuts = attachGpuiShortcuts(false);
    onTestFinished(shortcuts.dispose);
    shortcuts.bindInScope("inbox/list", "Alt+J");
    const view = watchClaims();
    onTestFinished(view.unsubscribe);
    expect(view.names()).not.toContain("Alt+KeyJ");

    const list = shortcuts.scopes.activate("inbox/list");
    onTestFinished(list.release);
    expect(view.names()).toContain("Alt+KeyJ");

    const dialog = shortcuts.scopes.activate("inbox/dialog", { covers: true });
    onTestFinished(dialog.release);
    expect(view.names()).not.toContain("Alt+KeyJ");

    dialog.release();
    expect(view.names()).toContain("Alt+KeyJ");

    list.release();
    expect(view.names()).not.toContain("Alt+KeyJ");
  });

  it("claims the presses that would otherwise edit a focused text input", () => {
    const shortcuts = attachGpuiShortcuts(true);
    onTestFinished(shortcuts.dispose);
    const claims = watchKeyClaims();

    expect(claims.commandKeys(true)).toContain("KeyK");
    for (const editing of ["KeyA", "KeyC", "KeyV", "KeyX", "KeyZ"]) {
      expect(claims.commandKeys(true)).not.toContain(editing);
    }
    // Undoing an archive is for when no text input has focus.
    expect(claims.commandKeys(false)).toContain("KeyZ");
  });

  it("claims an overlay's navigation keys but none that edit its search text", () => {
    const shortcuts = attachGpuiShortcuts(true);
    onTestFinished(shortcuts.dispose);
    const claims = watchKeyClaims();
    const unregister = overlays.register({
      manageFocus: false,
      getLayer: () => 0,
      getKeys: () => ["Escape", "ArrowDown", "ArrowLeft", "Backspace", "1"],
      onKeyDown: () => true,
    });
    expect(claims.textInputKeys()).toEqual(["Escape", "ArrowDown"]);

    unregister();
    expect(claims.textInputKeys()).toEqual([]);
  });

  it("gives an overlay its keys while the shortcuts are off", () => {
    const shortcuts = attachGpuiShortcuts(true, {}, false);
    onTestFinished(shortcuts.dispose);
    const claims = watchKeyClaims();
    const pressed: (string | undefined)[] = [];
    const unregister = overlays.register({
      manageFocus: false,
      getLayer: () => 0,
      getKeys: () => ["Escape"],
      onKeyDown: (event) => {
        pressed.push(event.key);
        return event.key === "Escape";
      },
    });
    onTestFinished(unregister);

    gpuiHardware.forwardGpuiKeyEvent(gpuiKey("Escape", "Escape", {}), "down");
    gpuiHardware.forwardGpuiKeyEvent(gpuiKey("k", "KeyK", { metaKey: true }), "down");

    expect(pressed).toEqual(["Escape", "k"]);
    expect(shortcuts.ranIds()).toEqual([]);
    expect(claims.textInputKeys()).toEqual(["Escape"]);
    expect(claims.commandKeys(true)).toEqual([]);
  });

  it("holds Shift+Tab from the renderer only where the composer has it", () => {
    const shortcuts = attachGpuiShortcuts(true);
    onTestFinished(shortcuts.dispose);
    const shiftTab = gpuiKey("Tab", "Tab", { shiftKey: true });
    expect(gpuiHardware.isTabHeldForShortcut(shiftTab)).toBe(false);

    const releaseComposer = focusSurfaces.declare("message-input");
    onTestFinished(releaseComposer);
    expect(gpuiHardware.isTabHeldForShortcut(shiftTab)).toBe(true);
    expect(gpuiHardware.isTabHeldForShortcut(gpuiKey("Tab", "Tab", {}))).toBe(false);
    expect(gpuiHardware.forwardGpuiKeyEvent(shiftTab, "down")).toBe(true);
    expect(shortcuts.ranIds()).toEqual(["paseo/message-input.mode-cycle"]);

    const owner = Symbol("autocomplete");
    gpuiHardware.setTextInputKeys(owner, ["Tab"]);
    onTestFinished(() => gpuiHardware.setTextInputKeys(owner, []));
    expect(gpuiHardware.isTabHeldForShortcut(shiftTab)).toBe(false);
  });

  it("says when no action takes a press it held", () => {
    const shortcuts = attachGpuiShortcuts(true, {}, false);
    onTestFinished(shortcuts.dispose);

    const shiftTab = gpuiKey("Tab", "Tab", { shiftKey: true });
    expect(gpuiHardware.forwardGpuiKeyEvent(shiftTab, "down")).toBe(false);
  });

  it("claims the keys an editor acts on until it lets them go", () => {
    const shortcuts = attachGpuiShortcuts(true);
    onTestFinished(shortcuts.dispose);
    const claims = watchKeyClaims();
    const editor = Symbol("editor");

    gpuiHardware.setTextInputKeys(editor, ["Tab", "Enter"]);
    expect(claims.textInputKeys()).toEqual(["Tab", "Enter"]);

    gpuiHardware.setTextInputKeys(editor, []);
    expect(claims.textInputKeys()).toEqual([]);
  });

  it("keeps a captured press from the focused view and still runs its shortcut", () => {
    const shortcuts = attachGpuiShortcuts(true);
    onTestFinished(shortcuts.dispose);
    const release = gpuiHardware.captureGpuiKeys((event) => event.key === "k", []);
    onTestFinished(release);

    expect(gpuiHardware.captureGpuiKeyEvent(gpuiKey("n", "KeyN", { metaKey: true }))).toBe(false);
    expect(shortcuts.ranIds()).toEqual([]);

    expect(gpuiHardware.captureGpuiKeyEvent(gpuiKey("k", "KeyK", { metaKey: true }))).toBe(true);
    expect(shortcuts.ranIds()).toEqual(["paseo/command-center.toggle"]);

    release();
    expect(gpuiHardware.captureGpuiKeyEvent(gpuiKey("k", "KeyK", { metaKey: true }))).toBe(false);
  });

  it("claims captured keys for a subscribed view next to the app's shortcuts", () => {
    const shortcuts = attachGpuiShortcuts(true);
    onTestFinished(shortcuts.dispose);
    const view = watchClaims();
    onTestFinished(view.unsubscribe);
    const before = view.names();

    const release = gpuiHardware.captureGpuiKeys(
      () => true,
      [{ code: "Escape", shift: false, alt: false }],
    );
    onTestFinished(release);
    expect(view.names()).toEqual([...before, "Escape"]);
    // The app's shortcuts change while the capture goes on.
    shortcuts.rebind({});
    expect(view.names()).toEqual([...before, "Escape"]);

    release();
    expect(view.names()).toEqual(before);
  });

  it("does not run a shortcut for a key that composes text", () => {
    const shortcuts = attachGpuiShortcuts(true);
    onTestFinished(shortcuts.dispose);

    gpuiHardware.forwardGpuiKeyEvent(
      { ...gpuiKey("k", "KeyK", { metaKey: true }), isComposing: true },
      "down",
    );

    expect(shortcuts.ranIds()).toEqual([]);
  });

  it("stops delivering keys once the shortcut source detaches", () => {
    const shortcuts = attachGpuiShortcuts(true);
    shortcuts.dispose();

    gpuiHardware.forwardGpuiKeyEvent(gpuiKey("k", "KeyK", { metaKey: true }), "down");

    expect(shortcuts.ranIds()).toEqual([]);
  });

  it("reports a hardware keyboard, since a desktop window always has one", () => {
    expect(gpuiHardware.getHardwareKeyboardPresent()).toBe(true);
  });

  it("commits the workspace switcher when the runtime reports Control released", () => {
    const committed: string[] = [];
    const session = createWorkspaceSwitcherSession({
      onCommit: (target) => committed.push(target.workspaceId),
    });
    const detach = createHardwareKeyboardSource(gpuiKeySource).attach({
      keyDown: () => {},
      keyUp: (event) => session.handleKeyUp(event),
      blur: () => {},
      commandCenterOpen: () => false,
      subscribeCommandCenter: () => () => {},
      activeScopes: () => [],
      subscribeScopes: () => () => {},
    });
    session.triggerCycle({
      delta: 1,
      releaseModifier: "Control",
      currentWorkspace: { serverId: "host-a", workspaceId: "a" },
      getItems: () => [workspaceCandidate("a"), workspaceCandidate("b")],
    });
    expect(session.getSnapshot().phase).toBe("pending");

    // GPUI reports a bare modifier release as a key-up of the modifier itself,
    // with its own flag already cleared.
    gpuiHardware.forwardGpuiKeyEvent(gpuiKey("Control", "ControlLeft", { ctrlKey: false }), "up");

    expect(committed).toEqual(["b"]);
    expect(session.getSnapshot().phase).toBe("idle");
    detach();
  });
});
