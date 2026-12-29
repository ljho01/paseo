import type { Binding } from "./contract";

const sessions = new Map<string, Binding>();
const listeners = new Set<() => void>();
export function getBinding(serverId: string) {
  return sessions.get(serverId);
}
export function subscribeBindings(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}
function notify() {
  for (const listener of listeners) listener();
}

/** The plugin owns the store and disposes the registration with its composer pills. */
export function attachBinding(serverId: string, binding: Binding, signal?: AbortSignal) {
  function detach() {
    signal?.removeEventListener("abort", detach);
    if (sessions.get(serverId) !== binding) return;
    sessions.delete(serverId);
    notify();
  }
  if (!signal?.aborted) {
    sessions.set(serverId, binding);
    signal?.addEventListener("abort", detach, { once: true });
    notify();
  }
  return detach;
}
