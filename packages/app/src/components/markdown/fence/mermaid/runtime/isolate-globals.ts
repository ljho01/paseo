// What a browser gives a script besides a document, for the engine that has only JavaScript. The
// host calls `advanceTimers`; nothing here runs by itself.
interface Timer {
  id: number;
  callback: () => void;
}

const timers: Timer[] = [];
let lastTimer = 0;

function setTimer(callback: () => void): number {
  lastTimer += 1;
  timers.push({ id: lastTimer, callback });
  return lastTimer;
}

function clearTimer(id: number): void {
  const index = timers.findIndex((timer) => timer.id === id);
  if (index >= 0) timers.splice(index, 1);
}

/** Runs the oldest timer. Nobody waits for a delay here, so its order is all that counts. */
export function advanceTimers(): boolean {
  const timer = timers.shift();
  timer?.callback();
  return timer !== undefined;
}

function randomValues<T extends ArrayBufferView>(view: T): T {
  const bytes = new Uint8Array(view.buffer, view.byteOffset, view.byteLength);
  for (let index = 0; index < bytes.length; index += 1) bytes[index] = Math.random() * 256;
  return view;
}

const BASE64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

function btoa(text: string): string {
  let encoded = "";
  for (let index = 0; index < text.length; index += 3) {
    const codes = [0, 1, 2].map((offset) => text.charCodeAt(index + offset));
    if (codes.some((code) => code > 255)) throw new Error("The text has characters above U+00FF");
    const [first, second, third] = codes;
    const bits = (first << 16) | ((second || 0) << 8) | (third || 0);
    encoded += BASE64[bits >> 18] + BASE64[(bits >> 12) & 63];
    encoded += Number.isNaN(second) ? "=" : BASE64[(bits >> 6) & 63];
    encoded += Number.isNaN(third) ? "=" : BASE64[bits & 63];
  }
  return encoded;
}

function atob(encoded: string): string {
  let text = "";
  let bits = 0;
  let count = 0;
  for (const char of encoded.replace(/[\s=]/g, "")) {
    bits = ((bits << 6) | BASE64.indexOf(char)) & 0xffffff;
    count += 6;
    if (count < 8) continue;
    count -= 8;
    text += String.fromCharCode((bits >> count) & 255);
  }
  return text;
}

class Utf8Encoder {
  encode(text = ""): Uint8Array {
    const binary = unescape(encodeURIComponent(text));
    return Uint8Array.from(binary, (char) => char.charCodeAt(0));
  }
}

class Utf8Decoder {
  decode(bytes: Uint8Array = new Uint8Array()): string {
    return decodeURIComponent(escape(Array.from(bytes, (b) => String.fromCharCode(b)).join("")));
  }
}

/** Mermaid parses the addresses of links, to see that they are ones. */
class Address {
  readonly href: string;
  readonly protocol: string;

  constructor(text: string) {
    const parts = /^([a-z][a-z\d+.-]*:)(\/\/[^\s/?#]+)?([^\s]*)$/i.exec(text.trim());
    if (!parts || (/^https?:$/i.test(parts[1]) && !parts[2])) throw new TypeError("Invalid URL");
    const [, protocol, authority = "", rest] = parts;
    this.protocol = protocol.toLowerCase();
    this.href = this.protocol + authority.toLowerCase() + (authority && !rest ? "/" : rest);
  }

  static canParse(text: string): boolean {
    try {
      return Boolean(new Address(text));
    } catch {
      return false;
    }
  }

  toString(): string {
    return this.href;
  }
}

const silent = () => {};

Object.assign(globalThis, {
  setTimeout: setTimer,
  clearTimeout: clearTimer,
  requestAnimationFrame: setTimer,
  cancelAnimationFrame: clearTimer,
  // Mermaid copies plain configuration objects.
  structuredClone: (value: unknown) =>
    value === undefined ? value : JSON.parse(JSON.stringify(value)),
  performance: { now: () => Date.now(), mark: silent, measure: silent },
  btoa,
  atob,
  URL: Address,
  // Mermaid looks for a segmenter in it and splits labels by code point without one.
  Intl: {},
  TextEncoder: Utf8Encoder,
  TextDecoder: Utf8Decoder,
  // Only element ids are made of these.
  crypto: { getRandomValues: randomValues },
  navigator: { userAgent: "", platform: "", language: "en" },
  console: { log: silent, info: silent, warn: silent, error: silent, debug: silent, trace: silent },
});
