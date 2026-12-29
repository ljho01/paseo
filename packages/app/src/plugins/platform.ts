import type { PluginHostProps } from "@getpaseo/plugin/client";
import { Platform } from "react-native";

/**
 * The platform plugins see in `layout.platform`: the value of `Platform.OS`. The GPUI app says
 * `macos`, `windows` or `linux` and not `web`, because `web` promises a DOM.
 */
export function resolvePluginPlatform(): PluginHostProps["layout"]["platform"] {
  return Platform.OS;
}
