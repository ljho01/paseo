import {
  createExternalProtocolPolicy,
  parsePersistedExternalProtocols,
  serializePersistedExternalProtocols,
} from "@getpaseo/protocol/external-protocol-policy";
import { classifyLink } from "@getpaseo/protocol/link-classification";
import type { AlertButton, AlertOptions } from "react-native";
import type {
  DesktopDialogAskOptions,
  DesktopDialogAskWithCheckboxResult,
  DesktopEditorTargetDescriptor,
  DesktopHostBridge,
} from "@/desktop/host";
import { createOpenRequests, type OpenRequestDeps } from "./open-requests";

/**
 * The desktop bridge of the GPUI app: the members of Electron's `window.paseoDesktop` that its
 * Rust services and React Native modules can answer.
 *
 * A member is present only when it works, because callers show a feature when its member is there.
 * The built-in browser has a host of its own, `@/desktop/browser/host`. `@/desktop/host` binds this to the real modules;
 * tests bind it to fakes.
 */

/** The part of the app's native module that this uses. */
export interface GpuiDesktopModule {
  /** `GpuiComputer` as JSON, or null where the app has no desktop shell. */
  host(): string | null;
  invoke(command: string, args: string): Promise<string>;
  /** The app ends once the daemon it launched has stopped. */
  onQuitting(handler: () => void): { remove(): void };
  /** The download of an app update as JSON. */
  onUpdateProgress(handler: (progress: string) => void): { remove(): void };
}

export interface GpuiAlertOptions extends AlertOptions {
  /** Shows the caution icon. */
  critical?: boolean;
  checkbox?: { label: string; checked?: boolean };
}

export interface GpuiDesktopDeps extends Omit<OpenRequestDeps, "invoke"> {
  desktop: Pick<GpuiDesktopModule, "invoke" | "onQuitting" | "onUpdateProgress">;
  /** `Alert.alert`, which shows a sheet on the window. */
  alert: (
    title: string,
    message: string | undefined,
    buttons: AlertButton[],
    options: GpuiAlertOptions,
  ) => void;
  /** Hands a link to the application the system opens it with. */
  openUrl: (url: string) => Promise<unknown>;
}

export interface GpuiComputer {
  deviceName?: string;
  osVersion?: string;
  /** What agents call this window when it offers them its browser. */
  browserHostLabel?: string;
  browserHostInstanceId?: string;
}

export function createGpuiDesktopBridge(
  computer: GpuiComputer,
  { desktop, alert, openUrl, ...outside }: GpuiDesktopDeps,
): DesktopHostBridge {
  async function invoke(command: string, args: object = {}): Promise<unknown> {
    return JSON.parse(await desktop.invoke(command, JSON.stringify(args)));
  }

  const requests = createOpenRequests({ invoke, ...outside });

  /**
   * Cancel stands before the action, and Escape presses it. Return presses the action, except when
   * a prompt must not be confirmed by accident.
   */
  function showAlert(input: {
    title: string;
    message?: string;
    cancelLabel: string;
    okLabel: string;
    returnConfirms: boolean;
    options: GpuiAlertOptions;
  }): Promise<DesktopDialogAskWithCheckboxResult> {
    return new Promise((resolve) => {
      const answer = (confirmed: boolean) => (_text?: string, checked?: boolean) =>
        resolve({ confirmed, dontAskAgain: checked === true });
      alert(
        input.title,
        input.message,
        [
          { text: input.cancelLabel, style: "cancel", onPress: answer(false) },
          { text: input.okLabel, isPreferred: input.returnConfirms, onPress: answer(true) },
        ],
        input.options,
      );
    });
  }

  // macOS has no place for a title in a message box, so Electron leaves `title` out there. The
  // message takes its place in bold.
  function ask(
    message: string,
    options: DesktopDialogAskOptions = {},
    checkbox?: GpuiAlertOptions["checkbox"],
  ): Promise<DesktopDialogAskWithCheckboxResult> {
    return showAlert({
      title: message,
      cancelLabel: options.cancelLabel ?? "Cancel",
      okLabel: options.okLabel ?? "OK",
      returnConfirms: true,
      options: { critical: options.kind === "warning" || options.kind === "error", checkbox },
    });
  }

  const protocols = createExternalProtocolPolicy({
    storage: {
      async load() {
        const contents = await invoke("read_external_protocols");
        return typeof contents === "string" ? parsePersistedExternalProtocols(contents) : [];
      },
      async save(allowed) {
        await invoke("write_external_protocols", {
          contents: serializePersistedExternalProtocols(allowed),
        });
      },
    },
    async prompt({ protocol, url }) {
      const { confirmed, dontAskAgain } = await showAlert({
        title: `Open "${protocol}" link in an external application?`,
        message: url,
        cancelLabel: "Cancel",
        okLabel: "Open",
        returnConfirms: false,
        options: { checkbox: { label: `Always allow ${protocol} links` } },
      });
      return { allowed: confirmed, alwaysAllow: confirmed && dontAskAgain };
    },
    onStorageError: (error) => {
      console.warn("[external-protocols] Failed to read or write the allowed protocols", error);
    },
  });

  return {
    platform: "darwin",
    ...computer,
    invoke,
    events: {
      on(event, handler) {
        switch (event) {
          case "quitting": {
            const subscription = desktop.onQuitting(() => handler(undefined));
            return () => subscription.remove();
          }
          case "app-update-download-progress": {
            const subscription = desktop.onUpdateProgress((json) => handler(JSON.parse(json)));
            return () => subscription.remove();
          }
          case "open-project":
            return requests.projects.listen(handler);
          case "open-agent":
            return requests.links.listen(handler);
          default:
            // The other events of the Electron shell never happen here.
            return () => {};
        }
      },
    },
    async getPendingOpenProject() {
      await requests.launch;
      return requests.projects.take()?.path ?? null;
    },
    agentNavigation: {
      async ready() {
        await requests.launch;
        return requests.links.take();
      },
    },
    window: {
      async openNew(options) {
        await invoke("open_new_window", options);
      },
      getCurrentWindow: () => ({
        async setBadgeCount(count) {
          await invoke("desktop_set_badge_count", { count });
        },
      }),
    },
    dialog: {
      ask: async (message, options) => (await ask(message, options)).confirmed,
      askWithCheckbox: (message, options) =>
        ask(message, options, { label: options.checkboxLabel, checked: options.checkboxChecked }),
      open: async (options) => (await invoke("dialog_open", options)) as string | string[] | null,
      save: async (options) => (await invoke("dialog_save", options)) as string | null,
    },
    opener: {
      async openUrl(url) {
        const link = classifyLink(url);
        if (link.kind === "external-protocol" && !(await protocols.authorize(link.url))) return;
        if (link.kind === "external-protocol" || link.kind === "web") await openUrl(link.url);
      },
      listAllowedProtocols: protocols.listAllowedProtocols,
      resetAllowedProtocols: protocols.resetAllowedProtocols,
    },
    editor: {
      listTargets: async (input) =>
        (await invoke("editor_list_targets", input)) as DesktopEditorTargetDescriptor[],
      async openTarget(input) {
        await invoke("editor_open_target", input);
      },
      async openDefaultApp(input) {
        await invoke("editor_open_default_app", input);
      },
    },
  };
}
