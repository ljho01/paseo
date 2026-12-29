/** What a key press is called by GPUI, by the DOM, and by CodeMirror's keymaps. */

/** A key by GPUI's name, without what Shift makes of it, and the modifiers held with it. */
export interface Chord {
  key: string;
  shift: boolean;
  ctrl: boolean;
  alt: boolean;
  meta: boolean;
}

interface KeyNames {
  /** GPUI's name. */
  name: string;
  /** `KeyboardEvent.key`, alone and with Shift. */
  key: string;
  shifted: string;
  code: string;
  keyCode: number;
}

const NAMED: Array<[name: string, key: string, keyCode: number]> = [
  ["backspace", "Backspace", 8],
  ["tab", "Tab", 9],
  ["enter", "Enter", 13],
  ["escape", "Escape", 27],
  ["space", " ", 32],
  ["pageup", "PageUp", 33],
  ["pagedown", "PageDown", 34],
  ["end", "End", 35],
  ["home", "Home", 36],
  ["left", "ArrowLeft", 37],
  ["up", "ArrowUp", 38],
  ["right", "ArrowRight", 39],
  ["down", "ArrowDown", 40],
  ["insert", "Insert", 45],
  ["delete", "Delete", 46],
];

const SYMBOLS: Array<[key: string, shifted: string, code: string, keyCode: number]> = [
  [";", ":", "Semicolon", 186],
  ["=", "+", "Equal", 187],
  [",", "<", "Comma", 188],
  ["-", "_", "Minus", 189],
  [".", ">", "Period", 190],
  ["/", "?", "Slash", 191],
  ["`", "~", "Backquote", 192],
  ["[", "{", "BracketLeft", 219],
  ["\\", "|", "Backslash", 220],
  ["]", "}", "BracketRight", 221],
  ["'", '"', "Quote", 222],
];

const KEYS: KeyNames[] = [
  ...NAMED.map(([name, key, keyCode]) => ({
    name,
    key,
    shifted: key,
    code: key === " " ? "Space" : key,
    keyCode,
  })),
  ...SYMBOLS.map(([key, shifted, code, keyCode]) => ({ name: key, key, shifted, code, keyCode })),
  ...Array.from("abcdefghijklmnopqrstuvwxyz", (key) => {
    const shifted = key.toUpperCase();
    return { name: key, key, shifted, code: `Key${shifted}`, keyCode: shifted.charCodeAt(0) };
  }),
  ...Array.from(")!@#$%^&*(", (shifted, digit) => ({
    name: `${digit}`,
    key: `${digit}`,
    shifted,
    code: `Digit${digit}`,
    keyCode: 48 + digit,
  })),
  ...Array.from({ length: 24 }, (_, index) => ({
    name: `f${index + 1}`,
    key: `F${index + 1}`,
    shifted: `F${index + 1}`,
    code: `F${index + 1}`,
    keyCode: 112 + index,
  })),
];

const byName = new Map(KEYS.map((key) => [key.name, key]));
const byShifted = new Map(KEYS.map((key) => [key.shifted, key]));
const byKey = new Map(KEYS.map((key) => [key.key, key]));
const byCode = new Map(KEYS.map((key) => [key.code, key]));

export interface KeyPress {
  type: "keydown" | "keyup";
  key: string;
  code: string;
  keyCode: number;
  repeat: boolean;
  shiftKey: boolean;
  ctrlKey: boolean;
  altKey: boolean;
  metaKey: boolean;
  bubbles: boolean;
  defaultPrevented: boolean;
  preventDefault(): void;
  stopPropagation(): void;
}

/** The `KeyboardEvent` of a press. `name` is GPUI's, which may be a symbol typed with Shift. */
export function keyPress(name: string, held: Omit<Chord, "key">, repeat = false): KeyPress {
  const plain = byName.get(name);
  const names = plain ?? byShifted.get(name);
  const shift = held.shift || (!plain && names !== undefined);
  return {
    type: "keydown",
    key: (shift ? names?.shifted : names?.key) ?? name,
    code: names?.code ?? "",
    keyCode: names?.keyCode ?? 0,
    repeat,
    shiftKey: shift,
    ctrlKey: held.ctrl,
    altKey: held.alt,
    metaKey: held.meta,
    bubbles: true,
    defaultPrevented: false,
    preventDefault() {
      this.defaultPrevented = true;
    },
    stopPropagation() {},
  };
}

/** What a React Native key event says, as the DOM does. */
export function panelKeyPress(
  type: "keydown" | "keyup",
  event: Pick<KeyPress, "key" | "code" | "shiftKey" | "ctrlKey" | "altKey" | "metaKey">,
): KeyPress {
  const { key, code, shiftKey, ctrlKey, altKey, metaKey } = event;
  const press = keyPress(key, { shift: shiftKey, ctrl: ctrlKey, alt: altKey, meta: metaKey });
  const keyCode = byCode.get(code)?.keyCode ?? 0;
  return Object.assign(press, { type, key, code, keyCode, shiftKey });
}

/** Whether a key types a character, unless something has another use for it. */
export function typesText({ key, ctrl, meta }: Chord): boolean {
  return !ctrl && !meta && (key.length === 1 || key === "space");
}

interface HeldCode {
  /** `KeyboardEvent.code`. */
  code: string;
  shift: boolean;
  alt: boolean;
  ctrl?: boolean;
  meta?: boolean;
}

/** The chord of a physical key, or none for one that no keyboard here has. */
export function chordOfCode({ code, shift, alt, ctrl = false, meta = false }: HeldCode): Chord[] {
  const names = byCode.get(code);
  return names ? [{ key: names.name, shift, ctrl, alt, meta }] : [];
}

/**
 * The chord that starts a binding of a CodeMirror keymap, such as `Mod-Alt-g`. On macOS
 * Option makes other characters of most keys, which CodeMirror leaves to be typed.
 */
export function chordOfBinding(binding: string, mac: boolean): Chord | null {
  const parts = binding.split(/ (?!$)/)[0].split(/-(?!$)/);
  const key = parts.pop() ?? "";
  const chord: Chord = { key: "", shift: false, ctrl: false, alt: false, meta: false };
  for (const part of parts) {
    if (/^(cmd|meta|m)$/i.test(part)) chord.meta = true;
    else if (/^a(lt)?$/i.test(part)) chord.alt = true;
    else if (/^(c|ctrl|control)$/i.test(part)) chord.ctrl = true;
    else if (/^s(hift)?$/i.test(part)) chord.shift = true;
    else if (/^mod$/i.test(part)) chord[mac ? "meta" : "ctrl"] = true;
  }
  const plain = byKey.get(key === "Space" ? " " : key);
  const names = plain ?? byShifted.get(key);
  if (!names) return null;
  if (mac && chord.alt && !chord.ctrl && !chord.meta && names.key.length === 1) return null;
  return { ...chord, key: names.name, shift: chord.shift || !plain };
}
