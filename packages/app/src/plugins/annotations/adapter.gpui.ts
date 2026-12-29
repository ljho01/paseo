import { Platform } from "react-native";
import { attachBinding } from "./session";
import type { Binding } from "./contract";

// The plugin keeps its store and formatter private. Adapt the single DOM mount call in the
// approved factory, not the cached file, so the native toolbar and the plugin panel share state.
const MOUNT = "removeWeb=installWebAnnotations(client,store,agents)";
const NATIVE_MOUNT =
  'removeWeb=require("paseo:selection").install({client,store,agents,formatAnnotations,paragraphAfter,startNewChat})';

export function annotationAdapter(
  installation: { serverId: string; pluginId: string },
  source: string,
  signal?: AbortSignal,
) {
  if (installation.pluginId !== "annotations" || Platform.OS !== "macos") return null;
  const at = source.indexOf(MOUNT);
  if (
    at === -1 ||
    at !== source.lastIndexOf(MOUNT) ||
    ![
      "annotations.list",
      "annotations.save",
      "annotations.remove",
      "function formatAnnotations(",
      "function startNewChat(",
      "function paragraphAfter(",
    ].every((token) => source.includes(token))
  )
    return null;
  return {
    source: source.replace(MOUNT, NATIVE_MOUNT),
    install: (binding: Binding) => attachBinding(installation.serverId, binding, signal),
  };
}
