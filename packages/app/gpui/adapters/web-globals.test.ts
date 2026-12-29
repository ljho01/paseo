import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { decodeOfferFragmentPayload } from "@getpaseo/protocol/connection-offer";

const platform = {
  DOMException: globalThis.DOMException,
  structuredClone: globalThis.structuredClone,
  URL: globalThis.URL,
  URLSearchParams: globalThis.URLSearchParams,
};

beforeEach(async () => {
  vi.resetModules();
  Reflect.deleteProperty(globalThis, "DOMException");
  Reflect.deleteProperty(globalThis, "structuredClone");
  await import("./web-globals");
});

afterEach(() => {
  Object.assign(globalThis, platform);
});

test("pairing links decode with the installed globals", () => {
  const offer = {
    v: 2,
    serverId: "srv_1",
    daemonPublicKeyB64: "a2V5",
    relay: { endpoint: "relay.paseo.sh:443" },
  };
  const encoded = Buffer.from(JSON.stringify(offer)).toString("base64url");
  const link = new URL(`https://app.paseo.sh/#offer=${encoded}`);
  expect(URL).not.toBe(platform.URL);
  expect(link.hostname).toBe("app.paseo.sh");
  expect(decodeOfferFragmentPayload(link.hash.slice("#offer=".length))).toEqual(offer);
});

test("DOMException is installed with its name", () => {
  expect(DOMException).not.toBe(platform.DOMException);
  expect(new DOMException("bad", "InvalidCharacterError").name).toBe("InvalidCharacterError");
});

test("a structured clone shares nothing with the original", () => {
  const original = { at: new Date(0), tags: new Map([["a", { count: 1 }]]) };
  expect(structuredClone).not.toBe(platform.structuredClone);
  const clone = structuredClone(original);
  expect(clone).toEqual(original);
  expect(clone.tags.get("a")).not.toBe(original.tags.get("a"));
});

test("the system has the name that browsers give it", async () => {
  vi.resetModules();
  vi.doMock("react-native", () => ({ Platform: { OS: "macos" } }));
  vi.stubGlobal("navigator", {});
  await import("./web-globals");
  expect(navigator.platform).toBe("MacIntel");
  vi.unstubAllGlobals();
  vi.doUnmock("react-native");
});
