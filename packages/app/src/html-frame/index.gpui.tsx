import {
  forwardRef,
  useCallback,
  useEffect,
  useId,
  useImperativeHandle,
  useMemo,
  useRef,
  useState,
} from "react";
import { Text, View } from "react-native";
import { StyleSheet } from "react-native-unistyles";
import { hasBrowserTabs } from "@/desktop/browser/host";
import { BrowserPageView, type FrameMessage, NativePaseoBrowser } from "../../../paseo-browser/src";
import { type Routed, routePageMessage } from "./messages";
import { PageOutbox } from "./outbox";
import type { HtmlFrameHandle, HtmlFrameProps } from "./types";
import { useHtmlFrameState } from "./use-html-frame-state";

// What a page that tried to leave its document is replaced with, as on web.
const BLANK_DOCUMENT = "<!doctype html><title></title>";

export const HtmlFrame = forwardRef<HtmlFrameHandle, HtmlFrameProps>(
  function HtmlFrame(props, ref) {
    return hasBrowserTabs() ? (
      <FramePage {...props} ref={ref} />
    ) : (
      <FrameUnavailable {...props} ref={ref} />
    );
  },
);

/**
 * The document in a sandboxed frame of a system web view, which is what it is in the Electron app.
 * So it meets the same there: `web` as its platform, an opaque origin, and a parent to post to.
 */
const FramePage = forwardRef<HtmlFrameHandle, HtmlFrameProps>(function FramePage(props, ref) {
  const pageId = `html-frame${useId()}`;
  const { document, token, sizing, handleRouted, callbacks } = useHtmlFrameState(props, "web");
  const [navigated, setNavigated] = useState<string | null>(null);
  const verified = useRef(false);
  const active = props.active !== false;
  const lastHeight = useRef(sizing.height);
  if (active && sizing.height !== null) lastHeight.current = sizing.height;

  const refused = navigated === document;
  const refusedRef = useRef(refused);
  refusedRef.current = refused;

  const outbox = useRef<PageOutbox | null>(null);
  if (outbox.current === null) {
    outbox.current = new PageOutbox(
      (text) => NativePaseoBrowser.postToFrame(pageId, text),
      (message) => callbacks.current.onError?.({ type: "message", direction: "outbound", message }),
    );
  }
  useImperativeHandle(
    ref,
    () => ({
      postMessage: (message) => {
        if (!refusedRef.current) outbox.current?.post(message);
      },
    }),
    [],
  );

  const handleReadyToken = useCallback(
    (receivedToken: string) => {
      if (verified.current || receivedToken !== token) return;
      verified.current = true;
      outbox.current?.loaded();
      callbacks.current.onLoad?.();
    },
    [token, callbacks],
  );

  useEffect(() => {
    if (!active || refused) return;
    // Messages of the document before this one are still on their way.
    let started = false;
    const isOurs = ({ browserId }: { browserId: string }) => browserId === pageId;
    const listeners = [
      NativePaseoBrowser.onFrameStart((event) => {
        if (!isOurs(event)) return;
        started = true;
        verified.current = false;
        outbox.current?.reset();
      }),
      NativePaseoBrowser.onFrameMessage((event) => {
        if (isOurs(event) && started && !refusedRef.current) {
          handleRouted(routeFrameMessage(event), handleReadyToken);
        }
      }),
      NativePaseoBrowser.onFrameNavigation((event) => {
        if (!isOurs(event) || !started || refusedRef.current) return;
        refusedRef.current = true;
        outbox.current?.reset(true);
        setNavigated(document);
        callbacks.current.onError?.({
          type: "navigation",
          message: "The page tried to navigate and was stopped",
        });
      }),
    ];
    return () => {
      for (const listener of listeners) listener.remove();
      outbox.current?.reset();
    };
  }, [active, refused, pageId, document, handleRouted, handleReadyToken, callbacks]);

  useEffect(() => {
    if (!active) return;
    const shown = refused ? BLANK_DOCUMENT : document;
    NativePaseoBrowser.openFrame(pageId, shown, sizing.scrollEnabled);
  }, [active, refused, pageId, document, sizing.scrollEnabled]);

  useEffect(() => {
    if (active) return () => NativePaseoBrowser.closePage(pageId);
    return undefined;
  }, [active, pageId]);

  const height = active ? sizing.height : lastHeight.current;
  const style = useMemo(
    () => (sizing.fill ? styles.fill : { height: height ?? 0 }),
    [sizing.fill, height],
  );
  return (
    <View testID={props.testID} style={style}>
      {active ? <BrowserPageView browserId={pageId} style={styles.page} /> : null}
    </View>
  );
});

function routeFrameMessage({ json, error }: FrameMessage): Routed {
  if (error) return { kind: "dropped", reason: `page ${error}` };
  return routePageMessage(JSON.parse(json));
}

/** Only macOS has a web view here. Messages to the page are dropped. */
const FrameUnavailable = forwardRef<HtmlFrameHandle, HtmlFrameProps>(
  function FrameUnavailable(props, ref) {
    useImperativeHandle(ref, () => ({ postMessage: () => {} }), []);
    return (
      <View testID={props.testID}>
        <Text style={styles.notice}>HTML rendering is not available here.</Text>
      </View>
    );
  },
);

const styles = StyleSheet.create((theme) => ({
  fill: {
    flex: 1,
    minHeight: 0,
  },
  page: {
    position: "absolute",
    top: 0,
    left: 0,
    right: 0,
    height: "100%",
    // A page without any height does not lay itself out, and could not say how high it is.
    minHeight: 1,
  },
  notice: {
    color: theme.colors.foregroundMuted,
    fontSize: theme.fontSize.sm,
  },
}));
