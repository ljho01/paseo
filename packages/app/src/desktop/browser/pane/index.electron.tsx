import { useCallback, useEffect, useMemo, useRef, type CSSProperties, createElement } from "react";
import { createPortal } from "react-dom";
import { Text, View } from "react-native";
import type { EditingTextInputHandle } from "@/components/ui/text-input";
import { StyleSheet, useUnistyles } from "react-native-unistyles";
import { useTranslation } from "react-i18next";
import { useRetainedPanelActive } from "@/components/retained-panel";
import { getOverlayRoot } from "@/lib/overlay-root";
import { useElementBounds } from "@/lib/use-element-bounds";
import {
  getDesktopHost,
  isElectronRuntime,
  type DesktopBrowserShortcutEvent,
} from "@/desktop/host";
import {
  normalizeWorkspaceBrowserUrl,
  RESPONSIVE_BROWSER_VIEWPORT,
  useBrowserStore,
} from "@/desktop/browser/store";
import {
  applyInactiveBrowserWebviewViewport,
  getResidentBrowserWebviewPartition,
  prepareBrowserWebview,
  presentBrowserWebview,
  rememberBrowserWebviewSize,
  releaseResidentBrowserWebview,
  removeResidentBrowserWebview,
  takeResidentBrowserWebview,
} from "../resident-webviews";
import { DEFAULT_BROWSER_PROFILE_SLUG } from "../profiles";
import { useHostBrowserProxy } from "../proxy";
import { isAgentInputMovingFocus } from "../automation/focus-guard";
import { AnnotationCard, useAnnotationDraft } from "./annotation-card";
import type { BrowserElementAnnotation } from "./element-attachment";
import type { BrowserElementSelection } from "./element-selector";
import { getUnsafeNavigationMessage, useBrowserErrorLabels } from "./navigation";
import { BrowserProxyStatusPanel } from "./proxy-status";
import { browserPaneStyles } from "./styles";
import { BrowserToolbar } from "./toolbar";
import { useElementSelection, type ElementSelection } from "./use-element-selection";

type ElectronWebview = HTMLElement & {
  canGoBack?: () => boolean;
  canGoForward?: () => boolean;
  goBack?: () => void;
  goForward?: () => void;
  reload?: () => void;
  stop?: () => void;
  getWebContentsId(): number;
  loadURL?: (url: string) => Promise<void>;
  getURL?: () => string;
  isLoading?: () => boolean;
  executeJavaScript?: (code: string) => Promise<unknown>;
  focus?: () => void;
  addEventListener: (type: string, listener: EventListenerOrEventListenerObject) => void;
  removeEventListener: (type: string, listener: EventListenerOrEventListenerObject) => void;
};

const ERR_ABORTED = -3;
function getWebviewLoadErrorMessage(event: Event, failedToLoadLabel: string): string | null {
  const details = event as Event & {
    errorCode?: unknown;
    errorDescription?: unknown;
    isMainFrame?: unknown;
    validatedURL?: unknown;
  };
  if (details.isMainFrame === false || details.errorCode === ERR_ABORTED) {
    return null;
  }

  const description =
    typeof details.errorDescription === "string" && details.errorDescription.trim()
      ? details.errorDescription.trim()
      : failedToLoadLabel;
  const url =
    typeof details.validatedURL === "string" && details.validatedURL.trim()
      ? details.validatedURL.trim()
      : null;

  return url ? `${description}: ${url}` : description;
}

function getLoadUrlRejectionMessage(error: unknown, failedToLoadLabel: string): string | null {
  if (error instanceof Error && error.message.trim()) {
    if (error.message.includes("ERR_ABORTED") || error.message.includes("ERR_BLOCKED_BY_CLIENT")) {
      return null;
    }
    return error.message.trim();
  }
  if (typeof error === "string" && error.trim()) {
    if (error.includes("ERR_ABORTED") || error.includes("ERR_BLOCKED_BY_CLIENT")) {
      return null;
    }
    return error.trim();
  }
  return failedToLoadLabel;
}

function getTextInputNativeElement(
  current: EditingTextInputHandle | null,
): HTMLInputElement | null {
  const native = current?.getNativeRef();
  return native instanceof HTMLInputElement ? native : null;
}

function isBrowserShortcutKey(event: KeyboardEvent, key: "l" | "r"): boolean {
  if (event.altKey || event.shiftKey) {
    return false;
  }
  if (!event.metaKey && !event.ctrlKey) {
    return false;
  }
  const eventKey = event.key.toLowerCase();
  return eventKey === key || event.code === `Key${key.toUpperCase()}`;
}

function isDesktopBrowserShortcutEvent(payload: unknown): payload is DesktopBrowserShortcutEvent {
  if (!payload || typeof payload !== "object") {
    return false;
  }
  const event = payload as Partial<DesktopBrowserShortcutEvent>;
  return event.action === "focus-url";
}

function acquirePartitionedWebview(input: {
  browserId: string;
  serverId: string;
  workspaceId: string;
  partition: string;
  initialUrl: string;
}): ElectronWebview {
  const existingResident = takeResidentBrowserWebview(input.browserId) as ElectronWebview | null;
  if (
    existingResident &&
    getResidentBrowserWebviewPartition(existingResident) === input.partition
  ) {
    return existingResident;
  }
  if (existingResident) {
    removeResidentBrowserWebview(input.browserId);
  }
  const webview = document.createElement("webview") as ElectronWebview;
  prepareBrowserWebview(webview, {
    browserId: input.browserId,
    serverId: input.serverId,
    workspaceId: input.workspaceId,
    initialUrl: input.initialUrl,
    partition: input.partition,
  });
  return webview;
}

function rememberResolvedBrowserWebviewSize(browserId: string, webview: HTMLElement): void {
  const bounds = webview.getBoundingClientRect();
  rememberBrowserWebviewSize({ browserId, width: bounds.width, height: bounds.height });
}

// eslint-disable-next-line complexity
export function BrowserPane({
  browserId,
  serverId,
  workspaceId,
  cwd,
  isInteractive,
  onFocusPane,
}: {
  browserId: string;
  serverId: string;
  workspaceId: string;
  cwd: string | null;
  isInteractive?: boolean;
  onFocusPane?: () => void;
}) {
  const { theme } = useUnistyles();
  const { t } = useTranslation();
  const browser = useBrowserStore((state) => state.browsersById[browserId] ?? null);
  const profileSlug = browser?.profileSlug ?? DEFAULT_BROWSER_PROFILE_SLUG;
  const updateBrowser = useBrowserStore((state) => state.updateBrowser);
  const setBrowserRoutingMode = useBrowserStore((state) => state.setBrowserRoutingMode);
  const proxyState = useHostBrowserProxy({
    serverId,
    routingMode: browser?.routingMode,
    profileSlug,
  });
  const activePartition = proxyState.kind === "ready" ? proxyState.partition : null;
  const browserViewport = browser?.viewport ?? RESPONSIVE_BROWSER_VIEWPORT;
  const browserViewportRef = useRef(browserViewport);
  browserViewportRef.current = browserViewport;
  const isPresented = useRetainedPanelActive();
  const isPresentedRef = useRef(isPresented);
  isPresentedRef.current = isPresented;
  const webviewRef = useRef<ElectronWebview | null>(null);
  const webviewHostRef = useRef<HTMLDivElement | null>(null);
  const webviewClipRef = useRef<HTMLElement | null>(null);
  const urlInputRef = useRef<EditingTextInputHandle | null>(null);
  const initialUrlRef = useRef(browser?.url ?? "about:blank");
  initialUrlRef.current = browser?.url ?? "about:blank";
  const browserIdRef = useRef(browserId);
  browserIdRef.current = browserId;
  const browserRef = useRef(browser);
  browserRef.current = browser;
  const pendingNavigationUrlRef = useRef<string | null>(null);
  const queuedNavigationUrlRef = useRef<string | null>(null);
  const navigateRef = useRef<(nextUrl: string) => void>(() => {});
  const selectionRef = useRef<ElementSelection | null>(null);
  const titleStyle = useMemo(
    () => [styles.unavailableTitle, { color: theme.colors.foreground }],
    [theme.colors.foreground],
  );
  const subtitleStyle = useMemo(
    () => [styles.unavailableSubtitle, { color: theme.colors.foregroundMuted }],
    [theme.colors.foregroundMuted],
  );
  const browserErrorLabels = useBrowserErrorLabels();
  const browserErrorLabelsRef = useRef(browserErrorLabels);
  browserErrorLabelsRef.current = browserErrorLabels;

  const updateBrowserRef = useRef(updateBrowser);
  updateBrowserRef.current = updateBrowser;

  const selectUrlBar = useCallback(() => {
    window.setTimeout(() => {
      getTextInputNativeElement(urlInputRef.current)?.select();
    }, 0);
  }, []);

  const focusUrlBar = useCallback(() => {
    urlInputRef.current?.focus();
    selectUrlBar();
  }, [selectUrlBar]);

  const syncNavigationState = useCallback((input?: { syncUrl?: boolean }) => {
    const webview = webviewRef.current;
    if (!webview) {
      return;
    }

    try {
      const currentUrl = webview.getURL?.() ?? webview.getAttribute("src") ?? "";
      const patch = {
        canGoBack: webview.canGoBack?.() ?? false,
        canGoForward: webview.canGoForward?.() ?? false,
        ...(input?.syncUrl === false || !currentUrl
          ? {}
          : { url: normalizeWorkspaceBrowserUrl(pendingNavigationUrlRef.current ?? currentUrl) }),
      };
      updateBrowserRef.current(browserIdRef.current, patch);
    } catch {
      // webview not yet attached
    }
  }, []);

  useEffect(() => {
    if (!isElectronRuntime()) {
      return;
    }

    const host = webviewHostRef.current;
    const clip = webviewClipRef.current;
    if (!activePartition) {
      host?.replaceChildren();
      removeResidentBrowserWebview(browserId);
      webviewRef.current = null;
      return;
    }

    if (!host || !clip) {
      return;
    }

    host.replaceChildren();

    const currentUrl = browserRef.current?.url ?? initialUrlRef.current;
    const initialUnsafeNavigationMessage = getUnsafeNavigationMessage(
      currentUrl,
      browserErrorLabelsRef.current,
    );
    const webview = acquirePartitionedWebview({
      browserId,
      serverId,
      workspaceId,
      partition: activePartition,
      initialUrl: initialUnsafeNavigationMessage ? "about:blank" : currentUrl,
    });
    webviewRef.current = webview;
    const onRegistered = () => {
      if (webview.dataset.registeredPartition && queuedNavigationUrlRef.current) {
        const queuedUrl = queuedNavigationUrlRef.current;
        queuedNavigationUrlRef.current = null;
        navigateRef.current(queuedUrl);
      }
    };
    onRegistered();
    webview.addEventListener("paseo-profile-registered", onRegistered);
    releaseResidentBrowserWebview(browserId, webview);
    if (isPresentedRef.current) {
      presentBrowserWebview(browserId, webview, host, clip, browserViewportRef.current);
    } else {
      applyInactiveBrowserWebviewViewport(browserId, webview, browserViewportRef.current);
    }
    const sizeObserver =
      typeof ResizeObserver === "undefined"
        ? null
        : new ResizeObserver(() => {
            if (!isPresentedRef.current) {
              return;
            }
            presentBrowserWebview(
              browserIdRef.current,
              webview,
              host,
              clip,
              browserViewportRef.current,
            );
            rememberResolvedBrowserWebviewSize(browserIdRef.current, webview);
          });

    const handleStartLoading = () => {
      selectionRef.current?.stop(webview);
      updateBrowser(browserId, { isLoading: true, lastError: null });
      syncNavigationState({ syncUrl: false });
    };
    const handleStopLoading = () => {
      updateBrowser(browserId, { isLoading: false });
      syncNavigationState();
    };
    const handleNavigate = (event: Event) => {
      if (
        !webview.isConnected ||
        (event as Event & { isMainFrame?: boolean }).isMainFrame === false
      )
        return;
      const nextUrl =
        typeof (event as Event & { url?: unknown }).url === "string"
          ? ((event as Event & { url?: string }).url ?? "")
          : (webview.getURL?.() ?? webview.getAttribute("src") ?? "");
      const normalized = normalizeWorkspaceBrowserUrl(nextUrl);
      const previousUrl = browserRef.current?.url ?? initialUrlRef.current;
      pendingNavigationUrlRef.current = null;
      updateBrowser(browserIdRef.current, {
        url: normalized,
        ...(normalized !== previousUrl ? { faviconUrl: null } : {}),
        lastError: null,
      });
      syncNavigationState();
    };
    const handleWillNavigate = (event: Event) => {
      const nextUrl =
        typeof (event as Event & { url?: unknown }).url === "string"
          ? ((event as Event & { url?: string }).url ?? "")
          : "";
      if (!nextUrl) {
        return;
      }
      const normalized = normalizeWorkspaceBrowserUrl(nextUrl);
      pendingNavigationUrlRef.current = normalized;
      updateBrowserRef.current(browserIdRef.current, {
        url: normalized,
        ...(normalized !== browserRef.current?.url ? { faviconUrl: null } : {}),
        lastError: null,
      });
    };
    const handleTitleUpdated = (event: Event) => {
      const title =
        typeof (event as Event & { title?: unknown }).title === "string"
          ? ((event as Event & { title?: string }).title ?? "")
          : "";
      updateBrowserRef.current(browserIdRef.current, { title });
    };
    const handleFaviconUpdated = (event: Event) => {
      const favicons = Array.isArray((event as Event & { favicons?: unknown[] }).favicons)
        ? ((event as Event & { favicons?: string[] }).favicons ?? [])
        : [];
      updateBrowserRef.current(browserIdRef.current, { faviconUrl: favicons[0] ?? null });
    };
    const handleLoadFailed = (event: Event) => {
      const message = getWebviewLoadErrorMessage(event, browserErrorLabelsRef.current.failedToLoad);
      if (!message) {
        return;
      }
      updateBrowserRef.current(browserIdRef.current, {
        isLoading: false,
        lastError: message,
      });
    };
    const handleDomReady = () => {
      syncNavigationState();
      // The previous page's overlay is gone after a load; re-apply markers for
      // the freshly loaded document.
      selectionRef.current?.restoreMarkers(webview);
    };
    const handleWebviewFocus = () => {
      if (!isPresentedRef.current || isAgentInputMovingFocus(browserIdRef.current)) {
        return;
      }
      onFocusPane?.();
      webview.focus?.();
      const focusBrowser = getDesktopHost()?.browser?.focus;
      if (typeof focusBrowser === "function") {
        void focusBrowser(browserIdRef.current).catch((error) => {
          console.error("[browser-webview] focus failed", error);
        });
      }
    };

    webview.addEventListener("did-start-loading", handleStartLoading);
    webview.addEventListener("did-stop-loading", handleStopLoading);
    webview.addEventListener("will-navigate", handleWillNavigate);
    webview.addEventListener("did-navigate", handleNavigate);
    webview.addEventListener("did-navigate-in-page", handleNavigate);
    webview.addEventListener("page-title-updated", handleTitleUpdated);
    webview.addEventListener("page-favicon-updated", handleFaviconUpdated);
    webview.addEventListener("did-fail-load", handleLoadFailed);
    webview.addEventListener("dom-ready", handleDomReady);
    webview.addEventListener("focus", handleWebviewFocus);
    webview.addEventListener("mousedown", handleWebviewFocus);

    if (isPresentedRef.current) {
      rememberResolvedBrowserWebviewSize(browserId, webview);
    }
    sizeObserver?.observe(host);
    sizeObserver?.observe(clip);
    if (initialUnsafeNavigationMessage) {
      updateBrowserRef.current(browserIdRef.current, {
        isLoading: false,
        lastError: initialUnsafeNavigationMessage,
      });
    }

    return () => {
      webview.removeEventListener("paseo-profile-registered", onRegistered);
      sizeObserver?.disconnect();
      webview.removeEventListener("did-start-loading", handleStartLoading);
      webview.removeEventListener("did-stop-loading", handleStopLoading);
      webview.removeEventListener("will-navigate", handleWillNavigate);
      webview.removeEventListener("did-navigate", handleNavigate);
      webview.removeEventListener("did-navigate-in-page", handleNavigate);
      webview.removeEventListener("page-title-updated", handleTitleUpdated);
      webview.removeEventListener("page-favicon-updated", handleFaviconUpdated);
      webview.removeEventListener("did-fail-load", handleLoadFailed);
      webview.removeEventListener("dom-ready", handleDomReady);
      webview.removeEventListener("focus", handleWebviewFocus);
      webview.removeEventListener("mousedown", handleWebviewFocus);
      const browserStillExists = Boolean(
        useBrowserStore.getState().browsersById[browserIdRef.current],
      );
      if (browserStillExists && webview.isConnected) {
        releaseResidentBrowserWebview(browserIdRef.current, webview);
      } else if (!browserStillExists) {
        removeResidentBrowserWebview(browserIdRef.current);
      }
      selectionRef.current?.stop(webview);
      if (webviewRef.current === webview) {
        webviewRef.current = null;
      }
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activePartition, browserId, onFocusPane, workspaceId]);

  useEffect(() => {
    const webview = webviewRef.current;
    if (!webview) {
      return;
    }
    if (!isPresented) {
      releaseResidentBrowserWebview(browserId, webview);
      return;
    }
    const host = webviewHostRef.current;
    const clip = webviewClipRef.current;
    if (host && clip) {
      presentBrowserWebview(browserId, webview, host, clip, browserViewport);
    }
    if (browserViewport.mode === "fixed") {
      rememberBrowserWebviewSize({
        browserId,
        width: browserViewport.width,
        height: browserViewport.height,
      });
    } else {
      rememberResolvedBrowserWebviewSize(browserId, webview);
    }
  }, [browserId, browserViewport, isPresented]);

  const selection = useElementSelection({
    browserId,
    serverId,
    workspaceId,
    cwd,
    pageRef: webviewRef,
  });
  selectionRef.current = selection;

  const navigate = useCallback(
    (nextUrl: string) => {
      if (!nextUrl.trim()) {
        return;
      }
      const normalizedUrl = normalizeWorkspaceBrowserUrl(nextUrl);
      const unsafeNavigationMessage = getUnsafeNavigationMessage(normalizedUrl, browserErrorLabels);
      const previousUrl = browserRef.current?.url ?? initialUrlRef.current;
      if (unsafeNavigationMessage) {
        updateBrowserRef.current(browserIdRef.current, {
          isLoading: false,
          lastError: unsafeNavigationMessage,
        });
        return;
      }
      const webview = webviewRef.current;
      if (!webview?.isConnected || !webview.dataset.registeredPartition) {
        // Queue navigation submitted before did-attach finishes registering the guest.
        queuedNavigationUrlRef.current = normalizedUrl;
        updateBrowserRef.current(browserIdRef.current, {
          url: normalizedUrl,
          isLoading: true,
          lastError: null,
        });
        return;
      }
      queuedNavigationUrlRef.current = null;
      pendingNavigationUrlRef.current = normalizedUrl;
      updateBrowserRef.current(browserIdRef.current, {
        url: normalizedUrl,
        isLoading: true,
        ...(normalizedUrl !== previousUrl ? { faviconUrl: null } : {}),
        lastError: null,
      });
      if (webview?.loadURL) {
        void webview.loadURL(normalizedUrl).catch((error: unknown) => {
          const message = getLoadUrlRejectionMessage(error, browserErrorLabels.failedToLoad);
          if (!message) {
            return;
          }
          updateBrowserRef.current(browserIdRef.current, {
            isLoading: false,
            lastError: message,
          });
        });
        return;
      }
      if (webview) {
        webview.setAttribute("src", normalizedUrl);
      }
    },
    [browserErrorLabels],
  );
  navigateRef.current = navigate;

  const handleBack = useCallback(() => {
    webviewRef.current?.goBack?.();
    syncNavigationState();
  }, [syncNavigationState]);

  const handleForward = useCallback(() => {
    webviewRef.current?.goForward?.();
    syncNavigationState();
  }, [syncNavigationState]);

  const handleRefresh = useCallback(() => {
    if (browser?.isLoading) {
      webviewRef.current?.stop?.();
      updateBrowser(browserId, { isLoading: false });
      return;
    }
    webviewRef.current?.reload?.();
  }, [browser?.isLoading, browserId, updateBrowser]);

  useEffect(() => {
    if (!isElectronRuntime() || !isInteractive) {
      return;
    }

    const handleKeyDown = (event: KeyboardEvent) => {
      if (isBrowserShortcutKey(event, "l")) {
        event.preventDefault();
        event.stopPropagation();
        event.stopImmediatePropagation();
        focusUrlBar();
        return;
      }
      if (isBrowserShortcutKey(event, "r")) {
        event.preventDefault();
        event.stopPropagation();
        event.stopImmediatePropagation();
        handleRefresh();
      }
    };

    window.addEventListener("keydown", handleKeyDown, true);
    return () => {
      window.removeEventListener("keydown", handleKeyDown, true);
    };
  }, [focusUrlBar, handleRefresh, isInteractive]);

  useEffect(() => {
    if (!isElectronRuntime()) {
      return;
    }
    const unsubscribe = getDesktopHost()?.events?.on?.("browser-shortcut", (payload) => {
      if (!isDesktopBrowserShortcutEvent(payload)) {
        return;
      }
      if (payload.browserId) {
        if (payload.browserId !== browserIdRef.current) {
          return;
        }
        focusUrlBar();
        return;
      }
      if (!isInteractive) {
        return;
      }
      focusUrlBar();
    });

    if (typeof unsubscribe === "function") {
      return unsubscribe;
    }
    return () => {
      void unsubscribe?.then((dispose) => dispose());
    };
  }, [focusUrlBar, isInteractive]);

  const handleSubmitUrlBar = useCallback(() => {
    navigate(urlInputRef.current?.getText() ?? "");
  }, [navigate]);

  const isResponsiveDevice = browserViewport.mode === "responsive";

  const webviewHostStyle = useMemo<CSSProperties>(
    () =>
      isResponsiveDevice
        ? {
            display: "flex",
            flex: 1,
            width: "100%",
            height: "100%",
            minHeight: 0,
            background: theme.colors.surface0,
          }
        : {
            // Fixed-size device frame, centered within webviewWrap (see styles).
            display: "flex",
            width: browserViewport.width,
            height: browserViewport.height,
            minHeight: 0,
            background: theme.colors.surface0,
            boxShadow: "0 2px 16px rgba(0,0,0,0.25)",
          },
    [browserViewport, isResponsiveDevice, theme.colors.surface0],
  );

  const webviewWrapStyle = useMemo(
    () => [browserPaneStyles.pageWrap, !isResponsiveDevice && browserPaneStyles.pageWrapDevice],
    [isResponsiveDevice],
  );

  const handleBrowseLocally = useCallback(() => {
    setBrowserRoutingMode(browserId, "local");
  }, [browserId, setBrowserRoutingMode]);

  const setWebviewHostNode = useCallback((node: HTMLDivElement | null) => {
    webviewHostRef.current = node;
  }, []);

  const setWebviewClipNode = useCallback((node: unknown) => {
    webviewClipRef.current = node instanceof HTMLElement ? node : null;
  }, []);

  if (!isElectronRuntime()) {
    return (
      <View style={styles.unavailableState}>
        <Text style={titleStyle}>{t("workspace.browser.unavailable.title")}</Text>
        <Text style={subtitleStyle}>{t("workspace.browser.unavailable.subtitle")}</Text>
      </View>
    );
  }

  return (
    <View style={browserPaneStyles.container}>
      <BrowserToolbar
        browserId={browserId}
        serverId={serverId}
        proxyState={proxyState}
        urlInputRef={urlInputRef}
        selectorMode={selection.mode}
        onFocusUrl={selectUrlBar}
        onSubmitUrl={handleSubmitUrlBar}
        onBack={handleBack}
        onForward={handleForward}
        onRefresh={handleRefresh}
        onToggleAnnotate={selection.toggleAnnotate}
        onToggleScreenshot={selection.toggleScreenshot}
      />
      <View
        ref={setWebviewClipNode}
        style={webviewWrapStyle}
        testID={`browser-webview-clip-${browserId}`}
      >
        {proxyState.kind === "ready" ? (
          <>
            {createElement("div", {
              ref: setWebviewHostNode,
              style: webviewHostStyle,
            })}
            {selection.pending ? (
              <BrowserElementAnnotationCard
                anchor={webviewClipRef.current}
                selection={selection.pending}
                onSubmit={selection.submit}
                onCancel={selection.cancel}
              />
            ) : null}
          </>
        ) : (
          <BrowserProxyStatusPanel state={proxyState} onBrowseLocally={handleBrowseLocally} />
        )}
      </View>
    </View>
  );
}

function BrowserElementAnnotationCard({
  anchor,
  selection,
  onSubmit,
  onCancel,
}: {
  anchor: HTMLElement | null;
  selection: BrowserElementSelection;
  onSubmit: (annotation: BrowserElementAnnotation) => void;
  onCancel: () => void;
}) {
  const bounds = useElementBounds(anchor);
  const draft = useAnnotationDraft(onSubmit);
  const { submit } = draft;

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        onCancel();
        return;
      }
      if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
        event.preventDefault();
        event.stopPropagation();
        submit();
      }
    };
    window.addEventListener("keydown", handleKeyDown, true);
    return () => {
      window.removeEventListener("keydown", handleKeyDown, true);
    };
  }, [onCancel, submit]);

  if (!bounds) {
    return null;
  }

  return createPortal(
    <View style={[styles.annotationOverlay, bounds]} pointerEvents="box-none">
      <AnnotationCard selection={selection} draft={draft} onCancel={onCancel} />
    </View>,
    getOverlayRoot(),
  );
}

const styles = StyleSheet.create((theme) => ({
  annotationOverlay: {
    position: "absolute",
    zIndex: 1,
    padding: theme.spacing[3],
    alignItems: "center",
    justifyContent: "flex-end",
  },
  unavailableState: {
    flex: 1,
    alignItems: "center",
    justifyContent: "center",
    padding: 24,
    gap: 8,
  },
  unavailableTitle: {
    fontSize: theme.fontSize.base,
    fontWeight: "600",
  },
  unavailableSubtitle: {
    fontSize: theme.fontSize.sm,
  },
}));
