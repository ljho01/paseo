import { useCallback, useEffect, useMemo, useRef, useState, type RefObject } from "react";
import * as Clipboard from "expo-clipboard";
import { useTranslation } from "react-i18next";
import { persistAttachmentFromDataUrl } from "@/attachments/service";
import type { AttachmentMetadata } from "@/attachments/types";
import {
  useWorkspaceAttachments,
  useWorkspaceAttachmentsStore,
} from "@/attachments/workspace-attachments-store";
import { useToast } from "@/contexts/toast-context";
import { normalizeWorkspaceBrowserUrl, useBrowserStore } from "@/desktop/browser/store";
import { getBrowserHost } from "../host";
import {
  applyAnnotationMarkers,
  clearAnnotationMarkers,
  type BrowserAnnotationMarker,
} from "./annotation-markers";
import {
  buildBrowserAttachmentScopeKey,
  buildBrowserElementAttachment,
  formatElementAttachment,
  type BrowserElementAnnotation,
} from "./element-attachment";
import {
  createElementSelectorController,
  type BrowserElementSelection,
  type ElementSelectorMode,
  type ElementSelectorOutcome,
  type ElementSelectorWebview,
} from "./element-selector";

export interface ElementSelection {
  /** What the next click in the page is for, or null when it goes to the page. */
  mode: ElementSelectorMode | null;
  /** The element waiting for a comment. */
  pending: BrowserElementSelection | null;
  submit: (annotation: BrowserElementAnnotation) => void;
  cancel: () => void;
  toggleAnnotate: () => void;
  toggleScreenshot: () => void;
  /** Ends a selection in a page that is going away. */
  stop: (page: ElementSelectorWebview) => void;
  /** Draws the badges of the attached elements again, which a new document starts without. */
  restoreMarkers: (page: ElementSelectorWebview) => void;
}

/** Picks elements of the page, to attach them to the workspace with a comment or to copy them. */
export function useElementSelection({
  browserId,
  serverId,
  workspaceId,
  cwd,
  pageRef,
}: {
  browserId: string;
  serverId: string;
  workspaceId: string;
  cwd: string | null;
  pageRef: RefObject<ElementSelectorWebview | null>;
}): ElementSelection {
  const { t } = useTranslation();
  const currentPageUrl = useBrowserStore((state) => state.browsersById[browserId]?.url ?? null);
  const browserIdRef = useRef(browserId);
  browserIdRef.current = browserId;
  const annotationMarkersRef = useRef<BrowserAnnotationMarker[]>([]);
  const [selectorMode, setSelectorMode] = useState<ElementSelectorMode | null>(null);
  const selectorControllerRef = useRef<ReturnType<typeof createElementSelectorController> | null>(
    null,
  );
  if (!selectorControllerRef.current) {
    selectorControllerRef.current = createElementSelectorController();
  }
  const selectorActive = selectorMode !== null;
  const toast = useToast();
  const toastRef = useRef(toast);
  toastRef.current = toast;
  const [pendingSelection, setPendingSelection] = useState<BrowserElementSelection | null>(null);
  // Screenshot is captured at selection time (overlay already torn down, no
  // scroll drift) and reused when the annotation card is submitted.
  const pendingScreenshotRef = useRef<AttachmentMetadata | undefined>(undefined);
  const workspaceAttachmentScopeKey = useMemo(
    () => buildBrowserAttachmentScopeKey({ cwd, serverId, workspaceId }),
    [cwd, serverId, workspaceId],
  );
  const workspaceAttachments = useWorkspaceAttachments(workspaceAttachmentScopeKey ?? "");
  const setWorkspaceAttachments = useWorkspaceAttachmentsStore(
    (state) => state.setWorkspaceAttachments,
  );

  const addElementAttachment = useCallback(
    (
      selection: BrowserElementSelection,
      annotation: BrowserElementAnnotation,
      screenshot?: AttachmentMetadata,
    ) => {
      if (!workspaceAttachmentScopeKey) {
        return;
      }
      setWorkspaceAttachments({
        scopeKey: workspaceAttachmentScopeKey,
        attachments: [
          ...workspaceAttachments,
          {
            kind: "browser_element",
            attachment: buildBrowserElementAttachment(selection, annotation, screenshot),
          },
        ],
      });
    },
    [setWorkspaceAttachments, workspaceAttachmentScopeKey, workspaceAttachments],
  );

  const captureElementScreenshot = useCallback(
    async (selection: BrowserElementSelection): Promise<AttachmentMetadata | undefined> => {
      const captureElement = getBrowserHost()?.captureElement;
      if (typeof captureElement !== "function") {
        return undefined;
      }
      const { x, y, width, height } = selection.boundingRect;
      if (width <= 0 || height <= 0) {
        return undefined;
      }
      try {
        const dataUrl = await captureElement(browserIdRef.current, { x, y, width, height });
        if (!dataUrl) {
          return undefined;
        }
        return await persistAttachmentFromDataUrl({
          dataUrl,
          mimeType: "image/png",
          fileName: `element-${selection.tag}.png`,
        });
      } catch (error) {
        console.warn("[browser-pane] captureElement failed", error);
        return undefined;
      }
    },
    [],
  );

  const screenshotElementToClipboard = useCallback(
    async (selection: BrowserElementSelection) => {
      const text = formatElementAttachment(selection);
      const copyElement = getBrowserHost()?.copyElement;
      const captureElement = getBrowserHost()?.captureElement;
      const { x, y, width, height } = selection.boundingRect;

      let imageDataUrl: string | undefined;
      if (typeof captureElement === "function" && width > 0 && height > 0) {
        try {
          const dataUrl = await captureElement(browserIdRef.current, { x, y, width, height });
          imageDataUrl = dataUrl ?? undefined;
        } catch (error) {
          console.warn("[browser-pane] capture element for screenshot failed", error);
        }
      }

      const copiedMessage = imageDataUrl
        ? t("workspace.browser.controls.screenshotCopied")
        : t("workspace.browser.controls.elementCopied");

      // Copy via the main process; the renderer's navigator.clipboard rejects
      // with NotAllowedError because focus is inside the guest <webview>.
      if (typeof copyElement === "function") {
        try {
          const ok = await copyElement({ text, imageDataUrl });
          if (ok) {
            toastRef.current?.show(copiedMessage, { variant: "success" });
          } else {
            toastRef.current?.error(t("workspace.browser.controls.screenshotFailed"));
          }
          return;
        } catch (error) {
          console.warn("[browser-pane] copyElement bridge failed", error);
        }
      }

      // Fallback to expo-clipboard (text only) when the bridge is unavailable.
      try {
        await Clipboard.setStringAsync(text);
        toastRef.current?.show(t("workspace.browser.controls.elementCopied"), {
          variant: "success",
        });
      } catch (error) {
        console.warn("[browser-pane] clipboard fallback failed", error);
        toastRef.current?.error(t("workspace.browser.controls.screenshotFailed"));
      }
    },
    [t],
  );

  const handleSelectorResult = useCallback(
    (selection: BrowserElementSelection, mode: ElementSelectorMode) => {
      if (mode === "screenshot") {
        void screenshotElementToClipboard(selection);
        return;
      }
      pendingScreenshotRef.current = undefined;
      setPendingSelection(selection);
      void captureElementScreenshot(selection).then((screenshot) => {
        pendingScreenshotRef.current = screenshot;
        return undefined;
      });
    },
    [captureElementScreenshot, screenshotElementToClipboard],
  );

  const submitAnnotation = useCallback(
    (annotation: BrowserElementAnnotation) => {
      const selection = pendingSelection;
      const screenshot = pendingScreenshotRef.current;
      pendingScreenshotRef.current = undefined;
      setPendingSelection(null);
      if (!selection) {
        return;
      }
      addElementAttachment(selection, annotation, screenshot);
    },
    [addElementAttachment, pendingSelection],
  );

  const cancelAnnotation = useCallback(() => {
    pendingScreenshotRef.current = undefined;
    setPendingSelection(null);
  }, []);

  const showSelectorFailure = useCallback(
    (reason: "loading" | "timeout" | "unavailable") => {
      const message =
        reason === "loading"
          ? t("workspace.browser.controls.selectorLoading")
          : t("workspace.browser.controls.selectorFailed");
      toastRef.current?.error(message);
    },
    [t],
  );

  const handleElementSelectorOutcome = useCallback(
    (outcome: ElementSelectorOutcome) => {
      setSelectorMode(null);
      if (outcome.type === "selected") {
        handleSelectorResult(outcome.selection, outcome.mode);
      } else if (outcome.type === "failed") {
        showSelectorFailure(outcome.reason);
      }
    },
    [handleSelectorResult, showSelectorFailure],
  );

  const startElementSelector = useCallback(
    (mode: ElementSelectorMode) => {
      if (mode === "annotate" && !workspaceAttachmentScopeKey) {
        showSelectorFailure("unavailable");
        return;
      }
      const webview = pageRef.current;
      const controller = selectorControllerRef.current;
      if (!webview || !controller) {
        showSelectorFailure("unavailable");
        return;
      }

      const startResult = controller.start({
        webview,
        mode,
        onFinish: handleElementSelectorOutcome,
      });
      if (startResult !== "started") {
        showSelectorFailure(startResult);
        return;
      }

      pendingScreenshotRef.current = undefined;
      setPendingSelection(null);
      setSelectorMode(mode);
    },
    [handleElementSelectorOutcome, pageRef, showSelectorFailure, workspaceAttachmentScopeKey],
  );

  const cancelElementSelector = useCallback(() => {
    selectorControllerRef.current?.cancel();
    setSelectorMode(null);
  }, []);

  const annotationMarkers = useMemo<BrowserAnnotationMarker[]>(() => {
    if (!currentPageUrl) {
      return [];
    }
    const normalizedCurrent = normalizeWorkspaceBrowserUrl(currentPageUrl);
    const markers: BrowserAnnotationMarker[] = [];
    let index = 0;
    for (const attachment of workspaceAttachments) {
      if (attachment.kind !== "browser_element") {
        continue;
      }
      index += 1;
      if (normalizeWorkspaceBrowserUrl(attachment.attachment.url) !== normalizedCurrent) {
        continue;
      }
      markers.push({ index, selector: attachment.attachment.selector });
    }
    return markers;
  }, [currentPageUrl, workspaceAttachments]);

  const markersKey = useMemo(() => JSON.stringify(annotationMarkers), [annotationMarkers]);
  annotationMarkersRef.current = annotationMarkers;

  useEffect(() => {
    const page = pageRef.current;
    if (!page) {
      return;
    }
    if (annotationMarkers.length === 0) {
      clearAnnotationMarkers(page);
      return;
    }
    applyAnnotationMarkers(page, annotationMarkers);
    // markersKey captures the marker contents; re-run when they change.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [markersKey, currentPageUrl]);

  const toggle = useCallback(
    (mode: ElementSelectorMode) => {
      if (selectorActive) {
        cancelElementSelector();
        return;
      }
      startElementSelector(mode);
    },
    [cancelElementSelector, selectorActive, startElementSelector],
  );
  const toggleAnnotate = useCallback(() => toggle("annotate"), [toggle]);
  const toggleScreenshot = useCallback(() => toggle("screenshot"), [toggle]);

  const stop = useCallback((page: ElementSelectorWebview) => {
    selectorControllerRef.current?.stopForWebview(page);
  }, []);
  const restoreMarkers = useCallback((page: ElementSelectorWebview) => {
    const markers = annotationMarkersRef.current;
    if (markers.length > 0) {
      applyAnnotationMarkers(page, markers);
    }
  }, []);

  return {
    mode: selectorMode,
    pending: pendingSelection,
    submit: submitAnnotation,
    cancel: cancelAnnotation,
    toggleAnnotate,
    toggleScreenshot,
    stop,
    restoreMarkers,
  };
}
