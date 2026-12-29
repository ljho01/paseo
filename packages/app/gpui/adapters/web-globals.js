// Web-platform globals that Paseo's shared code reads (pairing links, relay
// endpoints) and the GPUI V8 runtime lacks or stubs. Hermes apps get the same
// URL from Expo's winter runtime, which GPUI does not load; take its
// self-contained modules directly rather than its fetch and native-module
// installers. TextEncoder, TextDecoder, atob and btoa are the runtime's own.
import structuredClone from "@ungap/structured-clone";
import { installAbortSignalPatch } from "expo/src/winter/AbortSignal";
import { DOMException } from "expo/src/winter/DOMException";
import { URL, URLSearchParams } from "expo/src/winter/url";
import { Platform } from "react-native";

// Browsers name the system here. CodeMirror and its Vim package take from it which keys to bind,
// when they load.
if (Platform.OS === "macos") {
  globalThis.navigator ??= {};
  globalThis.navigator.platform = "MacIntel";
}

if (typeof globalThis.DOMException === "undefined") globalThis.DOMException = DOMException;
if (typeof globalThis.structuredClone === "undefined") globalThis.structuredClone = structuredClone;
installAbortSignalPatch(AbortSignal);
// React Native's own URL is a stub (empty `hostname`, unimplemented
// `searchParams`), so it is replaced rather than kept.
globalThis.URL = URL;
globalThis.URLSearchParams = URLSearchParams;
