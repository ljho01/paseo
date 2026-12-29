import { Text, View } from "react-native";
import { StyleSheet, withUnistyles } from "react-native-unistyles";
import { useTranslation } from "react-i18next";
import { Alert } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { LoadingSpinner } from "@/components/ui/loading-spinner";
import type { Theme } from "@/styles/theme";
import type { BrowserProxyPaneState } from "../proxy";

const ThemedLoadingSpinner = withUnistyles(LoadingSpinner);
const mutedIconMapping = (theme: Theme) => ({ color: theme.colors.foregroundMuted });

export function BrowserProxyStatusPanel({
  state,
  onBrowseLocally,
}: {
  state: Exclude<BrowserProxyPaneState, { kind: "ready" }>;
  onBrowseLocally: () => void;
}) {
  const { t } = useTranslation();

  if (state.kind === "connecting") {
    const label = state.isReconnecting
      ? t("workspace.browser.proxy.reconnecting", { hostName: state.hostLabel })
      : t("workspace.browser.proxy.connecting", { hostName: state.hostLabel });
    return (
      <View style={styles.proxyStatusContainer} testID="browser-proxy-status">
        <View style={styles.proxyConnectingCard}>
          <View style={styles.proxyConnectingRow}>
            <ThemedLoadingSpinner size={16} uniProps={mutedIconMapping} />
            <Text style={styles.proxyConnectingText}>{label}</Text>
          </View>
          <Button variant="outline" onPress={onBrowseLocally} testID="browser-proxy-browse-locally">
            {t("workspace.browser.proxy.browseLocally")}
          </Button>
        </View>
      </View>
    );
  }

  if (state.kind === "daemon_update_required") {
    return (
      <View style={styles.proxyStatusContainer} testID="browser-proxy-status">
        <View style={styles.proxyAlertFrame}>
          <Alert
            variant="warning"
            title={t("workspace.browser.proxy.updateTitle", { hostName: state.hostLabel })}
            description={t("workspace.browser.proxy.updateDescription")}
          >
            <Button
              variant="outline"
              onPress={onBrowseLocally}
              testID="browser-proxy-browse-locally"
            >
              {t("workspace.browser.proxy.browseLocally")}
            </Button>
          </Alert>
        </View>
      </View>
    );
  }

  if (state.kind === "host_offline") {
    return (
      <View style={styles.proxyStatusContainer} testID="browser-proxy-status">
        <View style={styles.proxyAlertFrame}>
          <Alert
            variant="warning"
            title={t("workspace.browser.proxy.offlineTitle", { hostName: state.hostLabel })}
            description={t("workspace.browser.proxy.offlineDescription")}
          >
            <Button
              variant="outline"
              onPress={onBrowseLocally}
              testID="browser-proxy-browse-locally"
            >
              {t("workspace.browser.proxy.browseLocally")}
            </Button>
          </Alert>
        </View>
      </View>
    );
  }

  return (
    <View style={styles.proxyStatusContainer} testID="browser-proxy-status">
      <View style={styles.proxyAlertFrame}>
        <Alert
          variant="error"
          title={t("workspace.browser.proxy.errorTitle")}
          description={state.message}
        >
          <Button variant="secondary" onPress={state.retry} testID="browser-proxy-retry">
            {t("common.actions.retry")}
          </Button>
          <Button variant="outline" onPress={onBrowseLocally} testID="browser-proxy-browse-locally">
            {t("workspace.browser.proxy.browseLocally")}
          </Button>
        </Alert>
      </View>
    </View>
  );
}

const styles = StyleSheet.create((theme) => ({
  proxyStatusContainer: {
    flex: 1,
    alignItems: "center",
    justifyContent: "center",
    padding: theme.spacing[6],
    backgroundColor: theme.colors.surface0,
  },
  proxyConnectingCard: {
    alignItems: "center",
    gap: theme.spacing[3],
  },
  proxyConnectingRow: {
    flexDirection: "row",
    alignItems: "center",
    gap: theme.spacing[2],
  },
  proxyConnectingText: {
    fontSize: theme.fontSize.base,
    color: theme.colors.foregroundMuted,
  },
  proxyAlertFrame: {
    width: "100%",
    maxWidth: 420,
  },
}));
