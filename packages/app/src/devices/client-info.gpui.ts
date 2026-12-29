import { Platform } from "react-native";
import { getDesktopHost } from "@/desktop/host";
import { resolveDesktopClientIdentity, type AppClientIdentity } from "./client-info-parsers";

export function resolveAppClientIdentity(): AppClientIdentity {
  return resolveDesktopClientIdentity(getDesktopHost() ?? { platform: Platform.OS });
}
