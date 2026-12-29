import { getDesktopHost } from "@/desktop/host";
import { ensureOsNotificationPermission } from "@/utils/os-notifications";
import { getGpuiNotificationPermission } from "@/gpui-notifications/native";
import { i18n } from "@/i18n/i18next";
import type * as DesktopPermissions from "./desktop-permissions";
import type { DesktopPermissionStatus } from "./desktop-permissions";

export type * from "./desktop-permissions";

type Microphone = "granted" | "denied" | "undetermined";

// Installed in `packages/app/gpui`, like the notifications module.
const audioCapture: {
  getPermission(): Promise<Microphone>;
  requestPermission(): Promise<Microphone>;
} = require("@react-native-gpui/audio-capture").default;

async function getNotificationStatus(): Promise<DesktopPermissionStatus> {
  const permission = await getGpuiNotificationPermission();
  if (permission === "granted") {
    return { state: "granted", detail: i18n.t("desktop.permissions.notifications.supported") };
  }
  if (permission === "denied") {
    return { state: "denied", detail: i18n.t("desktop.permissions.notifications.denied") };
  }
  return { state: "prompt", detail: i18n.t("desktop.permissions.notifications.notGranted") };
}

function describeMicrophone(permission: Microphone): DesktopPermissionStatus {
  if (permission === "granted") {
    return { state: "granted", detail: i18n.t("desktop.permissions.microphone.granted") };
  }
  if (permission === "denied") {
    return { state: "denied", detail: i18n.t("desktop.permissions.microphone.denied") };
  }
  return { state: "prompt", detail: i18n.t("desktop.permissions.microphone.notGranted") };
}

export const shouldShowDesktopPermissionSection: typeof DesktopPermissions.shouldShowDesktopPermissionSection =
  () => getDesktopHost() !== null;

export const getDesktopPermissionSnapshot: typeof DesktopPermissions.getDesktopPermissionSnapshot =
  async () => {
    const [notifications, microphone] = await Promise.all([
      getNotificationStatus(),
      audioCapture.getPermission().then(describeMicrophone),
    ]);
    return { checkedAt: Date.now(), notifications, microphone };
  };

export const requestDesktopPermission: typeof DesktopPermissions.requestDesktopPermission = async ({
  kind,
}) => {
  if (kind === "microphone") {
    return describeMicrophone(await audioCapture.requestPermission());
  }
  await ensureOsNotificationPermission();
  return await getNotificationStatus();
};
