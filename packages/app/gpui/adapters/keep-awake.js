import { Platform } from "react-native";
import Desktop from "../desktop/src/NativePaseoDesktop";

const DEFAULT_TAG = "ExpoKeepAwakeDefaultTag";

const invoke = (command, tag) => Desktop.invoke(command, JSON.stringify({ tag }));

export const isAvailableAsync = async () => Platform.OS === "macos";
export async function activateKeepAwakeAsync(tag = DEFAULT_TAG) {
  await invoke("power_keep_display_awake", tag);
}
export async function deactivateKeepAwake(tag = DEFAULT_TAG) {
  await invoke("power_release_display", tag);
}
