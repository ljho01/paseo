import { useCallback, useEffect, useMemo, useRef, type RefObject } from "react";
import { View } from "react-native";
import { StyleSheet } from "react-native-unistyles";
import { hasActiveOverlay, subscribeHardwareKeyboard } from "@/keyboard";
import type { ClaimedShortcut } from "@/keyboard/internal/sources/hardware";
import { captureGpuiKeys } from "@/keyboard/internal/sources/hardware.gpui";
import type { EditingTextInputHandle } from "@/components/ui/text-input";
import {
  normalizeWorkspaceBrowserUrl,
  RESPONSIVE_BROWSER_VIEWPORT,
  useBrowserHydrated,
  useBrowserStore,
} from "@/desktop/browser/store";
import {
  BrowserPageView,
  NativePaseoBrowser,
  type PageState,
} from "../../../../../paseo-browser/src";
import { DEFAULT_BROWSER_PROFILE_SLUG } from "../profiles";
import { useHostBrowserProxy } from "../proxy";
import { pageAutomation } from "../host.gpui";
import { AnnotationCard, useAnnotationDraft } from "./annotation-card";
import type { BrowserElementAnnotation } from "./element-attachment";
import type { BrowserElementSelection, ElementSelectorWebview } from "./element-selector";
import { getUnsafeNavigationMessage, useBrowserErrorLabels } from "./navigation";
import { BrowserProxyStatusPanel } from "./proxy-status";
import { browserPaneStyles } from "./styles";
import { BrowserToolbar } from "./toolbar";
import { browserOfPage, failTypedAddress, followPage, type TypedAddress } from "./typed-address";
import { useElementSelection, type ElementSelection } from "./use-element-selection";

interface BrowserPaneProps {
  browserId: string;
  serverId: string;
  workspaceId: string;
  cwd: string | null;
  isInteractive?: boolean;
  onFocusPane?: () => void;
}

interface KeyPress {
  key: string;
  metaKey: boolean;
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
}

function readBrowser(browserId: string) {
  return useBrowserStore.getState().browsersById[browserId] ?? null;
}

function scriptablePage(browserId: string): ElementSelectorWebview {
  return {
    get isConnected() {
      return readBrowser(browserId) !== null;
    },
    isLoading: () => readBrowser(browserId)?.isLoading ?? false,
    executeJavaScript: async (code) => {
      const value = await NativePaseoBrowser.evaluate(browserId, code);
      return value === null ? null : JSON.parse(value);
    },
  };
}

function storePageState(
  state: PageState,
  typed: TypedAddress | null,
  errorTitle: string | null,
): void {
  const { browserId } = state;
  const browser = browserOfPage(state, typed, errorTitle);
  useBrowserStore.getState().updateBrowser(browserId, {
    ...browser,
    ...(browser.url === readBrowser(browserId)?.url ? {} : { faviconUrl: null }),
  });
}

/** The browser's own shortcut that a press is, wherever the keyboard is in the pane. */
function browserShortcut(event: KeyPress): "focus-url" | "reload" | null {
  if (event.altKey || event.shiftKey || (!event.metaKey && !event.ctrlKey)) {
    return null;
  }
  switch (event.key.toLowerCase()) {
    case "l":
      return "focus-url";
    case "r":
      return "reload";
    default:
      return null;
  }
}

/** The page belongs to the native module. This opens it and follows it while the pane exists. */
function usePage({
  browserId,
  serverId,
  workspaceId,
  partition,
  selectionRef,
  typedRef,
  onFocusPane,
  onFocusUrl,
}: {
  browserId: string;
  serverId: string;
  workspaceId: string;
  partition: string | null;
  selectionRef: RefObject<ElementSelection | null>;
  typedRef: RefObject<TypedAddress | null>;
  onFocusPane: (() => void) | undefined;
  onFocusUrl: () => void;
}): RefObject<ElementSelectorWebview | null> {
  const pageRef = useRef<ElementSelectorWebview | null>(null);
  const browserErrorLabels = useBrowserErrorLabels();
  const browserErrorLabelsRef = useRef(browserErrorLabels);
  browserErrorLabelsRef.current = browserErrorLabels;

  useEffect(() => {
    if (!partition) {
      NativePaseoBrowser.closePage(browserId);
      return;
    }
    const page = scriptablePage(browserId);
    pageRef.current = page;
    const ifThisPage = (handler: () => void) => (event: { browserId: string }) => {
      if (event.browserId === browserId) handler();
    };
    let wasLoading = false;
    let errorTitle: string | null = null;
    const subscriptions = [
      NativePaseoBrowser.onPageState((state) => {
        if (state.browserId !== browserId) return;
        if (state.loading && !wasLoading) selectionRef.current?.stop(page);
        wasLoading = state.loading;
        if (state.error) errorTitle = state.title;
        if (typedRef.current) followPage(typedRef.current, state);
        storePageState(state, typedRef.current, errorTitle);
      }),
      NativePaseoBrowser.onPageIcon((icon) => {
        if (icon.browserId !== browserId) return;
        useBrowserStore.getState().updateBrowser(browserId, { faviconUrl: icon.url || null });
      }),
      NativePaseoBrowser.onPageReady(ifThisPage(() => selectionRef.current?.restoreMarkers(page))),
    ];

    const url = readBrowser(browserId)?.url ?? "about:blank";
    const unsafeUrlMessage = getUnsafeNavigationMessage(url, browserErrorLabelsRef.current);
    NativePaseoBrowser.openPage(browserId, partition, unsafeUrlMessage ? "about:blank" : url);
    pageAutomation.register(browserId, { serverId, workspaceId });
    if (unsafeUrlMessage) {
      useBrowserStore.getState().updateBrowser(browserId, { lastError: unsafeUrlMessage });
    }

    const selection = selectionRef;
    return () => {
      for (const subscription of subscriptions) subscription.remove();
      selection.current?.stop(page);
      pageRef.current = null;
    };
  }, [browserId, serverId, workspaceId, partition, selectionRef, typedRef]);

  useEffect(() => {
    const focus = NativePaseoBrowser.onPageFocus((event) => {
      if (event.browserId === browserId) onFocusPane?.();
    });
    const focusUrl = NativePaseoBrowser.onFocusUrlRequest((event) => {
      if (event.browserId === browserId) onFocusUrl();
    });
    return () => {
      focus.remove();
      focusUrl.remove();
    };
  }, [browserId, onFocusPane, onFocusUrl]);

  return pageRef;
}

export function BrowserPane({
  browserId,
  serverId,
  workspaceId,
  cwd,
  isInteractive,
  onFocusPane,
}: BrowserPaneProps) {
  const browser = useBrowserStore((state) => state.browsersById[browserId] ?? null);
  const updateBrowser = useBrowserStore((state) => state.updateBrowser);
  const setBrowserRoutingMode = useBrowserStore((state) => state.setBrowserRoutingMode);
  const proxyState = useHostBrowserProxy({
    serverId,
    routingMode: browser?.routingMode,
    profileSlug: browser?.profileSlug ?? DEFAULT_BROWSER_PROFILE_SLUG,
  });
  const viewport = browser?.viewport ?? RESPONSIVE_BROWSER_VIEWPORT;
  const isLoading = browser?.isLoading === true;
  const urlInputRef = useRef<EditingTextInputHandle | null>(null);
  const browserErrorLabels = useBrowserErrorLabels();

  const selectUrlBar = useCallback(() => {
    // The press that focuses the field puts the caret down after this.
    setTimeout(() => {
      const input = urlInputRef.current;
      input?.setSelection({ start: 0, end: input.getText().length });
    }, 0);
  }, []);
  const focusUrlBar = useCallback(() => {
    urlInputRef.current?.focus();
    selectUrlBar();
  }, [selectUrlBar]);

  const selectionRef = useRef<ElementSelection | null>(null);
  const typedRef = useRef<TypedAddress | null>(null);
  // Until the store is read, the tab has neither its address nor its profile.
  const isHydrated = useBrowserHydrated();
  const partition = isHydrated && proxyState.kind === "ready" ? proxyState.partition : null;
  const pageRef = usePage({
    browserId,
    serverId,
    workspaceId,
    partition,
    selectionRef,
    typedRef,
    onFocusPane,
    onFocusUrl: focusUrlBar,
  });
  const selection = useElementSelection({ browserId, serverId, workspaceId, cwd, pageRef });
  selectionRef.current = selection;

  const submitUrl = useCallback(() => {
    const text = urlInputRef.current?.getText() ?? "";
    if (!text.trim()) {
      return;
    }
    const url = normalizeWorkspaceBrowserUrl(text);
    const unsafeUrlMessage = getUnsafeNavigationMessage(url, browserErrorLabels);
    if (unsafeUrlMessage) {
      updateBrowser(browserId, { isLoading: false, lastError: unsafeUrlMessage });
      return;
    }
    updateBrowser(browserId, {
      url,
      isLoading: true,
      ...(url === readBrowser(browserId)?.url ? {} : { faviconUrl: null }),
      lastError: null,
    });
    const typed: TypedAddress = { url, href: new URL(url).href, failure: null };
    typedRef.current = typed;
    NativePaseoBrowser.navigate(browserId, typed.href).catch((error: Error) => {
      if (typedRef.current !== typed) return;
      failTypedAddress(typed, error.message);
      if (typed.failure) {
        updateBrowser(browserId, { url, isLoading: false, lastError: typed.failure.error });
      }
    });
  }, [browserErrorLabels, browserId, updateBrowser]);

  const goBack = useCallback(() => NativePaseoBrowser.goBack(browserId), [browserId]);
  const goForward = useCallback(() => NativePaseoBrowser.goForward(browserId), [browserId]);
  const refresh = useCallback(() => {
    if (isLoading) {
      NativePaseoBrowser.stop(browserId);
      updateBrowser(browserId, { isLoading: false });
    } else {
      NativePaseoBrowser.reload(browserId, false);
    }
  }, [browserId, isLoading, updateBrowser]);
  const browseLocally = useCallback(
    () => setBrowserRoutingMode(browserId, "local"),
    [browserId, setBrowserRoutingMode],
  );

  useEffect(() => {
    if (!isInteractive) {
      return;
    }
    return subscribeHardwareKeyboard((event) => {
      const shortcut = event.phase === "up" ? null : browserShortcut(event);
      if (shortcut === "focus-url") focusUrlBar();
      if (shortcut === "reload") refresh();
    });
  }, [focusUrlBar, isInteractive, refresh]);

  // The frame around the page can have less room than the page is to have.
  useEffect(() => {
    if (viewport.mode === "fixed") {
      NativePaseoBrowser.resizePage(browserId, viewport.width, viewport.height);
    } else {
      NativePaseoBrowser.resizePage(browserId, 0, 0);
    }
  }, [browserId, viewport, partition]);

  const pageWrapStyle = useMemo(
    () => [
      browserPaneStyles.pageWrap,
      viewport.mode === "fixed" && browserPaneStyles.pageWrapDevice,
    ],
    [viewport.mode],
  );
  const pageStyle = useMemo(
    () =>
      viewport.mode === "fixed"
        ? [styles.device, { width: viewport.width, height: viewport.height }]
        : styles.page,
    [viewport],
  );

  return (
    <View style={browserPaneStyles.container}>
      <BrowserToolbar
        browserId={browserId}
        serverId={serverId}
        proxyState={proxyState}
        urlInputRef={urlInputRef}
        selectorMode={selection.mode}
        onFocusUrl={selectUrlBar}
        onSubmitUrl={submitUrl}
        onBack={goBack}
        onForward={goForward}
        onRefresh={refresh}
        onToggleAnnotate={selection.toggleAnnotate}
        onToggleScreenshot={selection.toggleScreenshot}
      />
      <View style={pageWrapStyle} testID={`browser-webview-clip-${browserId}`}>
        {proxyState.kind === "ready" ? (
          <>
            <BrowserPageView browserId={browserId} style={pageStyle} />
            {selection.pending ? (
              <AnnotationOverlay
                selection={selection.pending}
                onSubmit={selection.submit}
                onCancel={selection.cancel}
              />
            ) : null}
          </>
        ) : (
          <BrowserProxyStatusPanel state={proxyState} onBrowseLocally={browseLocally} />
        )}
      </View>
    </View>
  );
}

const ANNOTATION_KEYS: readonly ClaimedShortcut[] = [
  { code: "Escape", shift: false, alt: false },
  { code: "Enter", shift: false, alt: false, meta: true },
  { code: "Enter", shift: false, alt: false, ctrl: true },
];

function AnnotationOverlay({
  selection,
  onSubmit,
  onCancel,
}: {
  selection: BrowserElementSelection;
  onSubmit: (annotation: BrowserElementAnnotation) => void;
  onCancel: () => void;
}) {
  const draft = useAnnotationDraft(onSubmit);
  const { submit } = draft;
  // Wherever the keyboard is in the app. A page has it to itself.
  useEffect(
    () =>
      captureGpuiKeys((event) => {
        if (event.isComposing || hasActiveOverlay()) return false;
        if (event.key === "Escape") onCancel();
        else if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) submit();
        else return false;
        return true;
      }, ANNOTATION_KEYS),
    [onCancel, submit],
  );
  return (
    <View style={styles.annotationOverlay} pointerEvents="box-none">
      <AnnotationCard selection={selection} draft={draft} onCancel={onCancel} />
    </View>
  );
}

const styles = StyleSheet.create((theme) => ({
  page: {
    flex: 1,
    minHeight: 0,
    backgroundColor: theme.colors.surface0,
  },
  device: {
    flexShrink: 1,
    minHeight: 0,
    backgroundColor: theme.colors.surface0,
    boxShadow: "0 2px 16px rgba(0,0,0,0.25)",
  },
  annotationOverlay: {
    position: "absolute",
    inset: 0,
    padding: theme.spacing[3],
    alignItems: "center",
    justifyContent: "flex-end",
  },
}));
