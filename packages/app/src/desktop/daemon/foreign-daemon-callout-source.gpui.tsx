import { useEffect, useState } from "react";
import { Alert } from "react-native";
import { useTranslation } from "react-i18next";
import { useSidebarCallouts } from "@/contexts/sidebar-callout-context";
import { getDesktopDaemonStatus, replaceDesktopDaemon } from "@/desktop/daemon/desktop-daemon";
import { useDesktopSettings } from "@/desktop/settings/desktop-settings";
import { formatVersionWithPrefix, isVersionMismatch } from "@/desktop/updates/desktop-updates";
import { useLocalDaemonServerId } from "@/hooks/use-is-local-daemon";
import { useStableEvent } from "@/hooks/use-stable-event";
import { upsertDesktopDaemonConnection } from "@/runtime/daemon-start-service";
import { getHostRuntimeStore } from "@/runtime/host-runtime";
import { useSessionStore } from "@/stores/session-store";
import { resolveAppVersion } from "@/utils/app-version";
import { confirmDialog } from "@/utils/confirm-dialog";

/**
 * Says that the daemon of the other desktop app has another version than this app, in the cases in
 * which Electron replaces a daemon without a question. Both apps share one daemon, and its agents
 * may be at work, so here the user decides.
 */
export function ForeignDaemonCalloutSource() {
  const { t } = useTranslation();
  const callouts = useSidebarCallouts();
  const serverId = useLocalDaemonServerId();
  const { settings } = useDesktopSettings();
  const [isReplacing, setIsReplacing] = useState(false);
  const daemonVersion = useSessionStore((state) => {
    const daemon = serverId ? state.sessions[serverId]?.serverInfo : null;
    return daemon?.desktopManaged ? daemon.version : null;
  });
  const appVersion = resolveAppVersion();
  const isForeign =
    settings.daemon.manageBuiltInDaemon && isVersionMismatch(appVersion, daemonVersion);

  const replace = useStableEvent(async () => {
    setIsReplacing(true);
    try {
      const daemon = await getDesktopDaemonStatus();
      if (!daemon.pid || !daemon.startedAt) return;
      const confirmed = await confirmDialog({
        title: t("desktop.daemon.otherVersion.confirmTitle"),
        message: t("desktop.daemon.otherVersion.confirmMessage", {
          appVersion: formatVersionWithPrefix(appVersion),
          home: daemon.home,
          pid: daemon.pid,
        }),
        confirmLabel: t("desktop.daemon.otherVersion.replace"),
        cancelLabel: t("common.actions.cancel"),
        destructive: true,
      });
      if (!confirmed) return;
      const next = await replaceDesktopDaemon({ pid: daemon.pid, startedAt: daemon.startedAt });
      if (next.status === "running") {
        await upsertDesktopDaemonConnection(getHostRuntimeStore(), next);
      }
    } catch (error) {
      Alert.alert(t("desktop.daemon.otherVersion.failed"), String(error));
    } finally {
      setIsReplacing(false);
    }
  });

  useEffect(() => {
    if (!isForeign) return;
    return callouts.show({
      id: "foreign-daemon-version",
      dismissalKey: `foreign-daemon-version:${daemonVersion}:${appVersion}`,
      priority: 250,
      title: t("desktop.daemon.otherVersion.title"),
      description: t("desktop.daemon.otherVersion.description", {
        daemonVersion: formatVersionWithPrefix(daemonVersion),
        appVersion: formatVersionWithPrefix(appVersion),
      }),
      actions: [
        {
          label: t("desktop.daemon.otherVersion.replace"),
          onPress: replace,
          disabled: isReplacing,
        },
      ],
      testID: "foreign-daemon-callout",
    });
  }, [appVersion, callouts, daemonVersion, isForeign, isReplacing, replace, t]);

  return null;
}
