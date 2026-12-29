import type { Delivery } from "./contract";

/** Other platforms use the plugin's own composer handling. */
export function prepareAnnotations(
  _serverId: string,
  _agentId: string | null | undefined,
  _text: string,
): Delivery | null {
  return null;
}
