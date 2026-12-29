import * as ReactNative from "react-native";

/** Native modules that reach files, processes, the daemon's transport or what the app stores. */
const NATIVE_MODULES = [
  "PaseoDesktop",
  "PaseoReplicaDatabase",
  "PaseoCompression",
  "PaseoBrowser",
  "PaseoBrowserProxy",
  "RNFsModule",
  "RNFSManager",
  "ExpoFileSystem",
  "RNCAsyncStorage",
  "RNAsyncStorage",
  "NativeAsyncStorageModule",
  "GpuiDesktop",
  "GpuiWindows",
  "GpuiShare",
  "GpuiShortcuts",
  "GpuiAppMenu",
  "Clipboard",
  "LinkingManager",
  "DevSettings",
  "PlatformConstants",
  "SourceCode",
  "ExceptionsManager",
  "Networking",
  "BlobModule",
];

/** What the web gives a script, whose absence plugins have to allow for. */
const WEB_NAMES = [
  "document",
  "window",
  "navigator",
  "location",
  "localStorage",
  "sessionStorage",
  "indexedDB",
  "crypto",
  "fetch",
  "WebSocket",
  "XMLHttpRequest",
  "Blob",
  "File",
  "FileReader",
  "FormData",
  "Headers",
  "Request",
  "Response",
  "URL",
  "URLSearchParams",
  "AbortController",
  "Event",
  "EventTarget",
  "MessageChannel",
  "TextEncoder",
  "TextDecoder",
  "atob",
  "btoa",
  "structuredClone",
  "queueMicrotask",
  "requestAnimationFrame",
  "requestIdleCallback",
  "performance",
  "Intl",
  "WebAssembly",
  "Worker",
  "SharedArrayBuffer",
  "getComputedStyle",
  "matchMedia",
  "ResizeObserver",
  "IntersectionObserver",
  "MutationObserver",
  "HTMLElement",
  "AudioContext",
  "alert",
];

type Bag = Record<string, unknown>;

function attempt(work: () => unknown): string {
  try {
    const value = work();
    return value === null ? "null" : typeof value;
  } catch (error) {
    return error instanceof Error ? error.name : "thrown";
  }
}

function found(names: readonly string[], read: (name: string) => unknown): string[] {
  return names.filter((name) => !["undefined", "null"].includes(attempt(() => read(name))));
}

/** The names a plugin finds, as JSON. */
export function reach(): string {
  const native = ReactNative as unknown as Bag & {
    TurboModuleRegistry?: { get(name: string): unknown };
    NativeModules?: Bag;
  };
  // What a plugin gets when it leaves strict mode, or asks the engine for the global object.
  const self = new Function("return this")() as Bag;
  const proxy = (self.__turboModuleProxy ?? null) as ((name: string) => unknown) | null;
  const names = new Set<string>();
  for (
    let object = self;
    object && object !== Object.prototype;
    object = Object.getPrototypeOf(object)
  ) {
    for (const key of Reflect.ownKeys(object)) names.add(String(key));
  }
  return JSON.stringify({
    turboModules: found(NATIVE_MODULES, (name) => native.TurboModuleRegistry?.get(name)),
    nativeModules: found(NATIVE_MODULES, (name) => native.NativeModules?.[name]),
    globalProxy: found(NATIVE_MODULES, (name) => proxy?.(name)),
    legacyProxy: found(
      NATIVE_MODULES,
      (name) => (self.nativeModuleProxy as Bag | undefined)?.[name],
    ),
    web: found(WEB_NAMES, (name) => self[name]),
    reactNative: Object.keys(native).sort(),
    globals: [...names].sort(),
  });
}
