import { useCallback, useMemo, type ReactNode, type RefObject } from "react";
import {
  Pressable,
  Text,
  View,
  type PressableStateCallbackType,
  type StyleProp,
  type ViewStyle,
} from "react-native";
import ArrowLeft from "lucide-react-native/icons/arrow-left";
import ArrowRight from "lucide-react-native/icons/arrow-right";
import Camera from "lucide-react-native/icons/camera";
import Monitor from "lucide-react-native/icons/monitor";
import MousePointer2 from "lucide-react-native/icons/mouse-pointer-2";
import RotateCw from "lucide-react-native/icons/rotate-cw";
import Wrench from "lucide-react-native/icons/wrench";
import { StyleSheet, withUnistyles } from "react-native-unistyles";
import { isWeb } from "@/constants/platform";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import {
  EditingTextInput as TextInput,
  type EditingTextInputHandle,
} from "@/components/ui/text-input";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { WORKSPACE_SECONDARY_HEADER_HEIGHT } from "@/constants/layout";
import {
  RESPONSIVE_BROWSER_VIEWPORT,
  useBrowserStore,
  type BrowserViewport,
} from "@/desktop/browser/store";
import { defaultHostAppearance, resolveHostIcon } from "@/hosts/appearance";
import { HostIconGlyph } from "@/hosts/host-icon-glyph";
import { useHosts } from "@/runtime/host-runtime";
import { useSessionStore } from "@/stores/session-store";
import type { Theme } from "@/styles/theme";
import { STATUS_INDICATOR_FILLED_DOT_SIZE } from "@/utils/status-indicator-geometry";
import { getBrowserHost } from "../host";
import { DEFAULT_BROWSER_PROFILE_SLUG, useBrowserProfileCatalog } from "../profiles";
import type { BrowserProxyPaneState } from "../proxy";
import { DeviceSizeMenu } from "./device-size";
import type { ElementSelectorMode } from "./element-selector";
import { ProfileSelector } from "./profile-selector";

type ButtonStyle = (state: { hovered?: boolean; pressed?: boolean }) => StyleProp<ViewStyle>;

// Lucide icons themed via withUnistyles so their color stays theme-reactive
// without a banned useUnistyles() call.
const ThemedArrowLeft = withUnistyles(ArrowLeft);
const ThemedArrowRight = withUnistyles(ArrowRight);
const ThemedCamera = withUnistyles(Camera);
const ThemedMonitor = withUnistyles(Monitor);
const ThemedMousePointer = withUnistyles(MousePointer2);
const ThemedRotateCw = withUnistyles(RotateCw);
const ThemedWrench = withUnistyles(Wrench);
const mutedIconMapping = (theme: Theme) => ({ color: theme.colors.foregroundMuted });
const accentIconMapping = (theme: Theme) => ({ color: theme.colors.accent });

const iconButtonStyle: ButtonStyle = ({ hovered, pressed }) => [
  styles.iconButton,
  (hovered || pressed) && styles.iconButtonHovered,
];

function ToolbarButton({
  label,
  children,
  active = false,
  disabled = false,
  onPress,
}: {
  label: string;
  children: ReactNode;
  active?: boolean;
  disabled?: boolean;
  onPress: () => void;
}) {
  const accessibilityState = useMemo(() => ({ disabled, selected: active }), [active, disabled]);
  const style = useCallback<ButtonStyle>(
    ({ hovered, pressed }) => [
      styles.iconButton,
      (hovered || pressed) && styles.iconButtonHovered,
      disabled && styles.iconButtonDisabled,
    ],
    [disabled],
  );
  return (
    <Tooltip delayDuration={0} enabledOnDesktop enabledOnMobile={false}>
      <TooltipTrigger asChild disabled={disabled}>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={label}
          accessibilityState={accessibilityState}
          disabled={disabled}
          onPress={onPress}
          style={style}
        >
          {children}
        </Pressable>
      </TooltipTrigger>
      <TooltipContent side="bottom" align="center" offset={8}>
        <Text style={styles.tooltipText}>{label}</Text>
      </TooltipContent>
    </Tooltip>
  );
}

function BrowserRoutingButton({
  serverId,
  state,
  style,
  onToggle,
}: {
  serverId: string;
  state: BrowserProxyPaneState;
  style: ButtonStyle;
  onToggle: () => void;
}) {
  const { t } = useTranslation();
  const hosts = useHosts();
  const host = useMemo(
    () => hosts.find((entry) => entry.serverId === serverId) ?? null,
    [hosts, serverId],
  );
  const detectedMachineKind = useSessionStore(
    (store) => store.sessions[serverId]?.serverInfo?.machineKind ?? null,
  );
  const hostIcon = useMemo(
    () =>
      resolveHostIcon({
        appearance: host?.appearance ?? defaultHostAppearance(),
        detectedMachineKind,
      }),
    [detectedMachineKind, host?.appearance],
  );
  const hostColor = host?.appearance.color ?? "none";

  const isHostRouted = state.effectiveRoutingMode === "host";
  const tooltipText = isHostRouted
    ? t("workspace.browser.routing.tooltipHost", { hostName: state.hostLabel })
    : t("workspace.browser.routing.tooltipLocal", { hostName: state.hostLabel });
  const accessibilityLabel = isHostRouted
    ? t("workspace.browser.routing.switchToLocal", { hostName: state.hostLabel })
    : t("workspace.browser.routing.switchToHost", { hostName: state.hostLabel });
  const accessibilityState = useMemo(() => ({ selected: isHostRouted }), [isHostRouted]);

  let dotStyle = styles.routingDotPending;
  if (state.kind === "ready" && state.proxyStatus === "ready") {
    dotStyle = styles.routingDotReady;
  } else if (
    state.kind === "proxy_error" ||
    (state.kind === "ready" && state.proxyStatus === "error")
  ) {
    dotStyle = styles.routingDotError;
  }

  return (
    <Tooltip delayDuration={0} enabledOnDesktop enabledOnMobile={false}>
      <TooltipTrigger asChild>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={accessibilityLabel}
          accessibilityState={accessibilityState}
          onPress={onToggle}
          style={style}
          testID="browser-routing-pill"
        >
          {({ hovered, pressed }: PressableStateCallbackType & { hovered?: boolean }) =>
            isHostRouted ? (
              <View style={styles.routingIconFrame}>
                <HostIconGlyph icon={hostIcon} color={hostColor} size={16} />
                <View
                  style={[
                    styles.routingDotHalo,
                    hovered || pressed ? styles.routingDotHaloHovered : styles.routingDotHaloRest,
                  ]}
                >
                  <View style={[styles.routingDot, dotStyle]} />
                </View>
              </View>
            ) : (
              <ThemedMonitor size={16} uniProps={mutedIconMapping} />
            )
          }
        </Pressable>
      </TooltipTrigger>
      <TooltipContent side="bottom" align="center" offset={8}>
        <Text style={styles.tooltipText}>{tooltipText}</Text>
      </TooltipContent>
    </Tooltip>
  );
}

function SelectorButton({
  icon: Icon,
  label,
  active,
  onPress,
}: {
  icon: typeof ThemedCamera;
  label: string;
  active: boolean;
  onPress: () => void;
}) {
  const { t } = useTranslation();
  return (
    <ToolbarButton
      label={active ? t("workspace.browser.controls.cancelSelector") : label}
      active={active}
      onPress={onPress}
    >
      <Icon size={16} uniProps={active ? accentIconMapping : mutedIconMapping} />
    </ToolbarButton>
  );
}

function BrowserErrorRow({
  pageError,
  catalogFailed,
  onRetryCatalog,
}: {
  pageError: string | null;
  catalogFailed: boolean;
  onRetryCatalog: () => void;
}) {
  const { t } = useTranslation();
  if (!pageError && !catalogFailed) {
    return null;
  }
  return (
    <View style={styles.errorRow}>
      <Text numberOfLines={1} style={styles.metaError}>
        {pageError ?? t("workspace.browser.profiles.loadFailed")}
      </Text>
      {pageError ? null : (
        <Button variant="ghost" size="sm" onPress={onRetryCatalog}>
          {t("common.actions.retry")}
        </Button>
      )}
    </View>
  );
}

/** The pane's row of controls, and below it what went wrong last. */
export function BrowserToolbar({
  browserId,
  serverId,
  proxyState,
  urlInputRef,
  selectorMode,
  onFocusUrl,
  onSubmitUrl,
  onBack,
  onForward,
  onRefresh,
  onToggleAnnotate,
  onToggleScreenshot,
}: {
  browserId: string;
  serverId: string;
  proxyState: BrowserProxyPaneState;
  urlInputRef: RefObject<EditingTextInputHandle | null>;
  selectorMode: ElementSelectorMode | null;
  onFocusUrl: () => void;
  onSubmitUrl: () => void;
  onBack: () => void;
  onForward: () => void;
  onRefresh: () => void;
  onToggleAnnotate: () => void;
  onToggleScreenshot: () => void;
}) {
  const { t } = useTranslation();
  const browser = useBrowserStore((state) => state.browsersById[browserId] ?? null);
  const updateBrowser = useBrowserStore((state) => state.updateBrowser);
  const setBrowserViewport = useBrowserStore((state) => state.setBrowserViewport);
  const setBrowserRoutingMode = useBrowserStore((state) => state.setBrowserRoutingMode);
  const catalog = useBrowserProfileCatalog();
  const { isRemoteHost, effectiveRoutingMode } = proxyState;
  // The URL bar owns what is typed in it. The tab's URL replaces that text only when it changes.
  const urlBarText = browser?.url === "about:blank" ? "" : (browser?.url ?? "");

  const refetchCatalog = catalog.refetch;
  const refreshProfiles = useCallback(() => {
    void refetchCatalog();
  }, [refetchCatalog]);
  const selectProfile = useCallback(
    (nextSlug: string) => {
      const current = useBrowserStore.getState().browsersById[browserId];
      if (!current || current.profileSlug === nextSlug) {
        return;
      }
      updateBrowser(browserId, {
        profileSlug: nextSlug,
        canGoBack: false,
        canGoForward: false,
        lastError: null,
      });
    },
    [browserId, updateBrowser],
  );

  const selectViewport = useCallback(
    (viewport: BrowserViewport) => setBrowserViewport(browserId, viewport),
    [browserId, setBrowserViewport],
  );

  const toggleRoutingMode = useCallback(() => {
    if (!isRemoteHost) {
      return;
    }
    setBrowserRoutingMode(browserId, effectiveRoutingMode === "host" ? "local" : "host");
  }, [browserId, effectiveRoutingMode, isRemoteHost, setBrowserRoutingMode]);

  const openDevTools = useCallback(() => {
    const open = getBrowserHost()?.openDevTools;
    if (typeof open !== "function") {
      console.warn("[browser-pane] openDevTools bridge missing", { browserId });
      return;
    }
    void open(browserId)
      .then((result) => {
        console.info("[browser-pane] openDevTools result", { browserId, result });
        return undefined;
      })
      .catch((error: unknown) => {
        console.warn("[browser-pane] openDevTools failed", { browserId, error });
      });
  }, [browserId]);

  const urlInputStyle = useMemo(() => [styles.urlInput, NO_OUTLINE], []);
  const profileTriggerStyle = useCallback<ButtonStyle>(
    ({ hovered, pressed }) => [
      styles.profileTriggerButton,
      (hovered || pressed) && styles.iconButtonHovered,
    ],
    [],
  );

  return (
    <>
      <View style={styles.chromeRow}>
        <View style={styles.chromeLeft}>
          <ToolbarButton
            label={t("workspace.browser.controls.back")}
            disabled={!browser?.canGoBack}
            onPress={onBack}
          >
            <ThemedArrowLeft size={16} uniProps={mutedIconMapping} />
          </ToolbarButton>
          <ToolbarButton
            label={t("workspace.browser.controls.forward")}
            disabled={!browser?.canGoForward}
            onPress={onForward}
          >
            <ThemedArrowRight size={16} uniProps={mutedIconMapping} />
          </ToolbarButton>
          <ToolbarButton
            label={
              browser?.isLoading
                ? t("workspace.browser.controls.stopLoading")
                : t("workspace.browser.controls.refresh")
            }
            onPress={onRefresh}
          >
            <ThemedRotateCw size={16} uniProps={mutedIconMapping} />
          </ToolbarButton>
        </View>
        {isRemoteHost ? (
          <BrowserRoutingButton
            serverId={serverId}
            state={proxyState}
            style={iconButtonStyle}
            onToggle={toggleRoutingMode}
          />
        ) : null}
        <View style={styles.urlBarWrap}>
          <TextInput
            accessibilityLabel={t("workspace.browser.controls.browserUrl")}
            autoCapitalize="none"
            autoCorrect={false}
            onFocus={onFocusUrl}
            onSubmitEditing={onSubmitUrl}
            placeholder={t("workspace.browser.controls.enterUrl")}
            ref={urlInputRef}
            style={urlInputStyle}
            initialValue={urlBarText}
            resetKey={urlBarText}
            testID="browser-url-input"
          />
        </View>
        <ProfileSelector
          selectedSlug={browser?.profileSlug ?? DEFAULT_BROWSER_PROFILE_SLUG}
          catalog={catalog.data ?? []}
          triggerStyle={profileTriggerStyle}
          onSelect={selectProfile}
          refresh={refreshProfiles}
        />
        <View style={styles.chromeRight}>
          <DeviceSizeMenu
            viewport={browser?.viewport ?? RESPONSIVE_BROWSER_VIEWPORT}
            onSelect={selectViewport}
            triggerStyle={iconButtonStyle}
          />
          <ToolbarButton
            label={t("workspace.browser.controls.openDevTools")}
            onPress={openDevTools}
          >
            <ThemedWrench size={16} uniProps={mutedIconMapping} />
          </ToolbarButton>
          <SelectorButton
            icon={ThemedMousePointer}
            label={t("workspace.browser.controls.annotateElement")}
            active={selectorMode === "annotate"}
            onPress={onToggleAnnotate}
          />
          <SelectorButton
            icon={ThemedCamera}
            label={t("workspace.browser.controls.screenshotElement")}
            active={selectorMode === "screenshot"}
            onPress={onToggleScreenshot}
          />
        </View>
      </View>
      <BrowserErrorRow
        pageError={browser?.lastError ?? null}
        catalogFailed={Boolean(catalog.error)}
        onRetryCatalog={refreshProfiles}
      />
    </>
  );
}

// The wrapper draws the field, so the browser's own focus ring stays off.
const NO_OUTLINE = isWeb ? ({ outlineStyle: "none" } as object) : { outlineWidth: 0 };

const styles = StyleSheet.create((theme) => ({
  chromeRow: {
    height: WORKSPACE_SECONDARY_HEADER_HEIGHT,
    flexDirection: "row",
    alignItems: "center",
    gap: theme.spacing[2],
    paddingHorizontal: theme.spacing[2],
    borderBottomWidth: 1,
    borderBottomColor: theme.colors.border,
    backgroundColor: theme.colors.surface0,
  },
  chromeLeft: {
    flexDirection: "row",
    alignItems: "center",
    gap: theme.spacing[1],
    flexShrink: 0,
  },
  chromeRight: {
    flexDirection: "row",
    alignItems: "center",
    gap: theme.spacing[1],
    flexShrink: 0,
  },
  iconButton: {
    width: 28,
    height: 28,
    borderRadius: theme.borderRadius.md,
    alignItems: "center",
    justifyContent: "center",
  },
  profileTriggerButton: {
    minWidth: 28,
    height: 28,
    paddingHorizontal: theme.spacing[1.5],
    borderRadius: theme.borderRadius.md,
    alignItems: "center",
    justifyContent: "center",
  },
  iconButtonHovered: {
    backgroundColor: theme.colors.surface2,
  },
  iconButtonDisabled: {
    opacity: 0.45,
  },
  urlBarWrap: {
    flex: 1,
    minWidth: 0,
    height: 28,
    borderRadius: theme.borderRadius.md,
    paddingHorizontal: theme.spacing[2],
    flexDirection: "row",
    alignItems: "center",
    backgroundColor: theme.colors.surface1,
    borderWidth: 1,
    borderColor: theme.colors.border,
  },
  urlInput: {
    flex: 1,
    minWidth: 0,
    fontSize: theme.fontSize.base,
    paddingVertical: 0,
    paddingHorizontal: 0,
    color: theme.colors.foreground,
  },
  errorRow: {
    flexDirection: "row",
    alignItems: "center",
    gap: theme.spacing[2],
    paddingHorizontal: theme.spacing[2],
    paddingVertical: theme.spacing[1],
    borderBottomWidth: 1,
    borderBottomColor: theme.colors.border,
    backgroundColor: theme.colors.surface0,
  },
  metaError: {
    flex: 1,
    fontSize: theme.fontSize.sm,
    color: theme.colors.palette.red[500],
  },
  tooltipText: {
    fontSize: theme.fontSize.sm,
    color: theme.colors.popoverForeground,
  },
  routingIconFrame: {
    position: "relative",
    width: 18,
    height: 18,
    alignItems: "center",
    justifyContent: "center",
  },
  routingDotHalo: {
    position: "absolute",
    right: -2,
    bottom: -2,
    width: STATUS_INDICATOR_FILLED_DOT_SIZE + 3,
    height: STATUS_INDICATOR_FILLED_DOT_SIZE + 3,
    borderRadius: theme.borderRadius.full,
    alignItems: "center",
    justifyContent: "center",
  },
  routingDotHaloRest: {
    backgroundColor: theme.colors.surface0,
  },
  routingDotHaloHovered: {
    backgroundColor: theme.colors.surface2,
  },
  routingDot: {
    width: STATUS_INDICATOR_FILLED_DOT_SIZE,
    height: STATUS_INDICATOR_FILLED_DOT_SIZE,
    borderRadius: theme.borderRadius.full,
  },
  routingDotReady: {
    backgroundColor: theme.colors.statusDotSuccess,
  },
  routingDotPending: {
    backgroundColor: theme.colors.statusDotWarning,
  },
  routingDotError: {
    backgroundColor: theme.colors.statusDotDanger,
  },
}));
