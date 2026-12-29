import type { AlertButton } from "react-native";
import { describe, expect, it } from "vitest";
import { createGpuiDesktopBridge, type GpuiAlertOptions } from "./index";

interface ShownAlert {
  title: string;
  message: string | undefined;
  buttons: AlertButton[];
  options: GpuiAlertOptions;
}

type Answer = (command: string, args: Record<string, unknown>) => unknown;

const AGENT = { kind: "agent", serverId: "host", agentId: "a1" };
const AGENT_LINK = "paseo://h/host/agent/a1";

/** The bridge on a computer whose commands answer from `answer`. */
function setup(answer: Answer = () => null, initialUrl: string | null = null) {
  const alerts: ShownAlert[] = [];
  const opened: string[] = [];
  const commands: Array<{ command: string; args: Record<string, unknown> }> = [];
  const quitHandlers = new Set<() => void>();
  const progressHandlers = new Set<(progress: string) => void>();
  const outside = { url: (_url: string) => {}, shown: 0 };
  const bridge = createGpuiDesktopBridge(
    { deviceName: "Studio", osVersion: "27.2" },
    {
      desktop: {
        async invoke(command, json) {
          const args = JSON.parse(json) as Record<string, unknown>;
          commands.push({ command, args });
          return JSON.stringify(answer(command, args) ?? null);
        },
        onQuitting(handler) {
          quitHandlers.add(handler);
          return { remove: () => quitHandlers.delete(handler) };
        },
        onUpdateProgress(handler) {
          progressHandlers.add(handler);
          return { remove: () => progressHandlers.delete(handler) };
        },
      },
      alert: (title, message, buttons, options) => {
        alerts.push({ title, message, buttons, options });
      },
      openUrl: async (url) => opened.push(url),
      getInitialUrl: async () => initialUrl,
      onUrl: (handler) => void (outside.url = handler),
      showWindow: async () => void (outside.shown += 1),
    },
  );
  async function press(label: string, checked = false) {
    await expect.poll(() => alerts.length).toBeGreaterThan(0);
    const button = alerts.shift()?.buttons.find((candidate) => candidate.text === label);
    const onPress = button?.onPress as ((text: string, checked: boolean) => void) | undefined;
    onPress?.("", checked);
  }
  return { bridge, alerts, opened, commands, press, quitHandlers, progressHandlers, outside };
}

/** Answers the protocol commands from memory, as the file service does from disk. */
function protocolFile(): Answer {
  let contents: unknown = null;
  return (command, args) => {
    if (command === "write_external_protocols") contents = args.contents;
    return command === "read_external_protocols" ? contents : null;
  };
}

describe("GPUI desktop bridge", () => {
  it("offers what the shell supports and nothing of the browser", () => {
    const { bridge } = setup();
    expect(bridge).toMatchObject({ platform: "darwin", deviceName: "Studio", osVersion: "27.2" });
    expect(Object.keys(bridge).sort()).toEqual([
      "agentNavigation",
      "deviceName",
      "dialog",
      "editor",
      "events",
      "getPendingOpenProject",
      "invoke",
      "opener",
      "osVersion",
      "platform",
      "window",
    ]);
    expect(Object.keys(bridge.window ?? {})).toEqual(["openNew", "getCurrentWindow"]);
  });

  it("says that the app waits for its daemon before it quits", async () => {
    const { bridge, quitHandlers } = setup();
    let quitting = 0;
    const leave = await bridge.events?.on?.("quitting", () => (quitting += 1));
    await bridge.events?.on?.("browser-shortcut", () => (quitting += 1));
    for (const handler of quitHandlers) handler();
    expect(quitting).toBe(1);
    leave?.();
    expect(quitHandlers.size).toBe(0);
  });

  it("passes on how far the download of an update is", async () => {
    const { bridge, progressHandlers } = setup();
    const progress: unknown[] = [];
    const leave = await bridge.events?.on?.("app-update-download-progress", (event) =>
      progress.push(event),
    );
    for (const handler of progressHandlers) {
      handler('{"version":"1.1.0","percent":40}');
      handler("null");
    }
    expect(progress).toEqual([{ version: "1.1.0", percent: 40 }, null]);
    leave?.();
    expect(progressHandlers.size).toBe(0);
  });

  it("shows a question as Electron's message box: no title, the message in bold", async () => {
    const { bridge, alerts, press } = setup();
    const answer = bridge.dialog?.ask?.("Archive it?", {
      title: "Archive workspace",
      okLabel: "Archive",
      kind: "warning",
    });
    expect(alerts[0]).toMatchObject({
      title: "Archive it?",
      message: undefined,
      buttons: [
        { text: "Cancel", style: "cancel" },
        { text: "Archive", isPreferred: true },
      ],
      options: { critical: true },
    });
    await press("Archive");
    expect(await answer).toBe(true);
  });

  it("reports the checkbox with either button", async () => {
    const { bridge, alerts, press } = setup();
    const ask = () =>
      bridge.dialog?.askWithCheckbox?.("Where?", {
        okLabel: "Here",
        cancelLabel: "There",
        checkboxLabel: "Do not ask again",
        checkboxChecked: true,
      });
    const confirmed = ask();
    expect(alerts[0]?.options.checkbox).toEqual({ label: "Do not ask again", checked: true });
    await press("Here", true);
    expect(await confirmed).toEqual({ confirmed: true, dontAskAgain: true });
    const cancelled = ask();
    await press("There", false);
    expect(await cancelled).toEqual({ confirmed: false, dontAskAgain: false });
  });

  it("asks before another app opens a link, and remembers what is always allowed", async () => {
    const { bridge, alerts, opened, press } = setup(protocolFile());
    const link = "vscode://file/tmp/a.ts";
    const refused = bridge.opener?.openUrl?.(link);
    await expect.poll(() => alerts.length).toBe(1);
    expect(alerts[0]).toMatchObject({
      title: 'Open "vscode:" link in an external application?',
      message: link,
      buttons: [{ text: "Cancel" }, { text: "Open", isPreferred: false }],
      options: { checkbox: { label: "Always allow vscode: links" } },
    });
    await press("Cancel", true);
    await refused;
    expect(opened).toEqual([]);

    const allowed = bridge.opener?.openUrl?.(link);
    await press("Open", true);
    await allowed;
    await bridge.opener?.openUrl?.(link);
    expect(opened).toEqual([link, link]);
    expect(alerts).toEqual([]);
    expect(await bridge.opener?.listAllowedProtocols?.()).toEqual(["vscode:"]);
    await bridge.opener?.resetAllowedProtocols?.();
    expect(await bridge.opener?.listAllowedProtocols?.()).toEqual([]);
  });

  it("opens web links without asking and leaves blocked ones closed", async () => {
    const { bridge, alerts, opened } = setup();
    await bridge.opener?.openUrl?.("https://paseo.sh/docs");
    await bridge.opener?.openUrl?.("javascript:alert(1)");
    expect(opened).toEqual(["https://paseo.sh/docs"]);
    expect(alerts).toEqual([]);
  });

  it("runs commands with the arguments of the bridge member", async () => {
    const { bridge, commands } = setup((command) =>
      command.startsWith("dialog_") ? "/Users/me/project" : [],
    );
    expect(await bridge.dialog?.open?.({ directory: true })).toBe("/Users/me/project");
    expect(await bridge.dialog?.save?.({ defaultName: "project" })).toBe("/Users/me/project");
    await bridge.window?.getCurrentWindow?.().setBadgeCount?.(3);
    await bridge.window?.getCurrentWindow?.().setBadgeCount?.();
    await bridge.window?.openNew?.({ pendingOpenProjectPath: "/w" });
    await bridge.editor?.listTargets?.();
    await bridge.editor?.openTarget?.({ editorId: "zed", workspacePath: "/w", line: 3 });
    expect(commands.filter(({ command }) => command !== "take_launch")).toEqual([
      { command: "dialog_open", args: { directory: true } },
      { command: "dialog_save", args: { defaultName: "project" } },
      { command: "desktop_set_badge_count", args: { count: 3 } },
      { command: "desktop_set_badge_count", args: {} },
      { command: "open_new_window", args: { pendingOpenProjectPath: "/w" } },
      { command: "editor_list_targets", args: {} },
      { command: "editor_open_target", args: { editorId: "zed", workspacePath: "/w", line: 3 } },
    ]);
  });

  it("keeps what the window was opened with until the app asks for it", async () => {
    const { bridge } = setup(
      (command) => (command === "take_launch" ? { project: "/w" } : null),
      AGENT_LINK,
    );
    expect(await bridge.getPendingOpenProject?.()).toBe("/w");
    expect(await bridge.getPendingOpenProject?.()).toBeNull();
    expect(await bridge.agentNavigation?.ready?.()).toEqual(AGENT);
    expect(await bridge.agentNavigation?.ready?.()).toBeNull();
  });

  it("does not open the first link again when the app loads again", async () => {
    // The command answers once per window, and Linking keeps the URL.
    const { bridge } = setup(() => null, AGENT_LINK);
    expect(await bridge.agentNavigation?.ready?.()).toBeNull();
  });

  it("opens the links that come while it runs, and the project it was opened with", async () => {
    let launch: unknown = { project: "/w" };
    const { bridge, outside } = setup((command) => {
      if (command !== "take_launch") return null;
      const taken = launch;
      launch = null;
      return taken;
    });
    // A link that comes before the app listens waits.
    outside.url(AGENT_LINK);
    expect(outside.shown).toBe(1);
    expect(await bridge.agentNavigation?.ready?.()).toEqual(AGENT);

    const links: unknown[] = [];
    const projects: unknown[] = [];
    await bridge.events?.on?.("open-agent", (target) => links.push(target));
    await bridge.events?.on?.("open-project", (project) => projects.push(project));
    outside.url(AGENT_LINK);
    outside.url("https://paseo.sh/#offer=abc");
    await expect.poll(() => projects).toEqual([{ path: "/w" }]);
    expect(links).toEqual([AGENT]);
    expect(outside.shown).toBe(2);
    expect(await bridge.agentNavigation?.ready?.()).toBeNull();
    expect(await bridge.getPendingOpenProject?.()).toBeNull();
  });

  it("hands over what came between the first question and the listener", async () => {
    const { bridge, outside } = setup();
    expect(await bridge.getPendingOpenProject?.()).toBeNull();
    expect(await bridge.agentNavigation?.ready?.()).toBeNull();
    outside.url(AGENT_LINK);

    const links: unknown[] = [];
    await bridge.events?.on?.("open-agent", (target) => links.push(target));
    expect(links).toEqual([AGENT]);
    expect(await bridge.agentNavigation?.ready?.()).toBeNull();
  });
});
