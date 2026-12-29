import { describe, expect, it, vi } from "vitest";
import { closeNativeAccess, limitReactNative } from "./native-access.gpui";

class EventEmitter {
  private readonly listeners = new Set<() => void>();
  addListener(_name: string, listener: () => void) {
    this.listeners.add(listener);
  }
  emit(_name: string) {
    for (const listener of this.listeners) listener();
  }
}

function reactNative() {
  const deviceEvents = new EventEmitter();
  return {
    View: "View",
    Platform: { OS: "macos" },
    EventEmitter,
    NativeModules: { PaseoDesktop: {} },
    TurboModuleRegistry: { get: () => ({}) },
    Networking: {},
    requireNativeComponent: () => "Native",
    registerCallableModule: () => undefined,
    Linking: { getInitialURL: () => Promise.resolve("paseo://pair#secret") },
    DeviceEventEmitter: deviceEvents,
    aLaterExport: {},
  };
}

describe("limitReactNative (GPUI)", () => {
  it("keeps components and withholds what reaches native modules", () => {
    const limited = limitReactNative(reactNative());

    expect(limited.View).toBe("View");
    expect(limited.Platform).toEqual({ OS: "macos" });
    expect(limited.NativeModules).toEqual({});
    for (const name of [
      "TurboModuleRegistry",
      "Networking",
      "requireNativeComponent",
      "registerCallableModule",
      "aLaterExport",
    ]) {
      expect(name in limited).toBe(false);
    }
  });

  it("does not read an export before a plugin does", () => {
    const read = vi.fn(() => "View");
    const source = { ...reactNative() };
    Object.defineProperty(source, "View", { enumerable: true, get: read });

    const limited = limitReactNative(source);

    expect(read).not.toHaveBeenCalled();
    expect(limited.View).toBe("View");
  });

  it("gives plugins an event emitter apart from the app's", () => {
    const source = reactNative();
    const limited = limitReactNative(source);
    const heard = vi.fn();

    (limited.DeviceEventEmitter as EventEmitter).addListener("url", heard);
    const native = new (limited.NativeEventEmitter as new (module?: unknown) => EventEmitter)({});
    native.addListener("url", heard);
    source.DeviceEventEmitter.emit("url");

    expect(heard).not.toHaveBeenCalled();
  });

  it("does not tell plugins which link opened the app", async () => {
    const { Linking } = limitReactNative(reactNative()) as {
      Linking: {
        getInitialURL(): Promise<string | null>;
        canOpenURL(url: string): Promise<boolean>;
      };
    };

    await expect(Linking.getInitialURL()).resolves.toBeNull();
    await expect(Linking.canOpenURL("https://paseo.sh")).resolves.toBe(true);
    await expect(Linking.canOpenURL("file:///etc/passwd")).resolves.toBe(false);
  });
});

describe("closeNativeAccess (GPUI)", () => {
  it("removes the lookups after the app has read its own", () => {
    const scope = {
      nativeModuleProxy: {} as object | undefined,
      _requireNodeLibrary: () => undefined,
      __fbGenNativeModule: () => undefined,
      fetch: () => undefined,
    };
    const seen: unknown[] = [];
    const source = {
      get NativeModules() {
        seen.push(scope.nativeModuleProxy);
        return scope.nativeModuleProxy;
      },
      get TurboModuleRegistry() {
        seen.push(scope.nativeModuleProxy);
        return {};
      },
    };

    closeNativeAccess(scope, source);

    expect(seen).toEqual([{}, {}]);
    expect(Object.keys(scope)).toEqual(["fetch"]);
  });
});
