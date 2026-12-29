/** The event handlers of an editor's plugins, as CodeMirror's `InputState` runs them. */
import { type EditorView, logException, type ViewPlugin } from "@codemirror/view";

export interface HandledEvent {
  type: string;
  defaultPrevented: boolean;
  preventDefault(): void;
}

type Handler = (this: unknown, event: HandledEvent, view: EditorView) => unknown;
type Handlers = Record<string, Handler | undefined>;

export interface PluginInstance {
  destroy(view: EditorView): void;
  value: unknown;
  spec: {
    plugin: ViewPlugin<never> & { domEventHandlers?: Handlers; domEventObservers?: Handlers };
  } | null;
}

/** An event with nothing to it but its name. */
export function plainEvent(type: string): HandledEvent {
  return {
    type,
    defaultPrevented: false,
    preventDefault() {
      this.defaultPrevented = true;
    },
  };
}

/** Observers run always, and handlers until one has handled the event. */
export function runHandlers(
  view: EditorView,
  plugins: readonly PluginInstance[],
  event: HandledEvent,
): void {
  const run = (plugin: PluginInstance, handler: Handler | undefined) => {
    try {
      return handler?.call(plugin.value, event, view);
    } catch (error) {
      logException(view.state, error);
      return false;
    }
  };
  for (const plugin of plugins) run(plugin, plugin.spec?.plugin.domEventObservers?.[event.type]);
  for (const plugin of plugins) {
    if (event.defaultPrevented) return;
    if (run(plugin, plugin.spec?.plugin.domEventHandlers?.[event.type])) event.preventDefault();
  }
}
