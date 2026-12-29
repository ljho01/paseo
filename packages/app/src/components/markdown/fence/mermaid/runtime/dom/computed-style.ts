import { SizedFont } from "./fonts";
import { parseLength } from "./lengths";
import { DomDocument, DomElement, HTML_NAMESPACE, mutations } from "./nodes";
import { expandShorthands, StyleSheet, type MatchedRule } from "./stylesheet";
import type { Declaration } from "./declarations";

export const INHERITED = new Set(
  (
    "clip-rule color cursor direction dominant-baseline fill fill-opacity fill-rule font-family " +
    "font-size font-style font-weight letter-spacing line-height list-style-type marker-end " +
    "marker-mid marker-start overflow-wrap paint-order pointer-events shape-rendering stroke " +
    "stroke-dasharray stroke-dashoffset stroke-linecap stroke-linejoin stroke-miterlimit " +
    "stroke-opacity stroke-width text-align text-anchor text-rendering visibility white-space " +
    "text-transform word-break word-spacing"
  ).split(" "),
);

const PRESENTATION = new Set(
  (
    "alignment-baseline baseline-shift clip-path clip-rule color cursor direction display " +
    "dominant-baseline fill fill-opacity fill-rule filter flood-color flood-opacity font-family " +
    "font-size font-style font-weight letter-spacing marker-end marker-mid marker-start mask " +
    "mix-blend-mode opacity overflow paint-order pointer-events shape-rendering stop-color " +
    "stop-opacity stroke stroke-dasharray stroke-dashoffset stroke-linecap stroke-linejoin " +
    "stroke-miterlimit stroke-opacity stroke-width text-anchor text-decoration text-rendering " +
    "transform-origin visibility word-spacing"
  ).split(" "),
);

const COLORS = new Set("background-color color fill flood-color stop-color stroke".split(" "));
/** What comes of a theme that lacks a value. A browser ignores such a declaration. */
const NO_COLOR = /\b(?:NaN|undefined|null)\b/;

const INITIAL: Record<string, string> = {
  "alignment-baseline": "auto",
  "background-color": "transparent",
  color: "rgb(0, 0, 0)",
  display: "inline",
  "dominant-baseline": "auto",
  fill: "rgb(0, 0, 0)",
  "font-family": "Times",
  "font-size": "16px",
  "font-style": "normal",
  "font-weight": "400",
  "line-height": "normal",
  opacity: "1",
  overflow: "visible",
  position: "static",
  stroke: "none",
  "stroke-width": "1px",
  "text-align": "start",
  "text-anchor": "start",
  "text-decoration-line": "none",
  transform: "none",
  "transform-origin": "",
  "vertical-align": "baseline",
  visibility: "visible",
  "white-space": "normal",
};

/** The parts of the browser's own sheets that a label can come to. */
const BROWSER_SHEET = new StyleSheet(`
  div, p, h1, h2, h3, h4, h5, h6, ul, ol, pre, blockquote, body, html, section { display: block }
  head, style, script, title, template { display: none }
  body { margin: 8px }
  p { margin: 1em 0 }
  h1 { font-size: 2em; margin: 0.67em 0; font-weight: bold }
  h2 { font-size: 1.5em; margin: 0.83em 0; font-weight: bold }
  h3 { font-size: 1.17em; margin: 1em 0; font-weight: bold }
  h4 { margin: 1.33em 0; font-weight: bold }
  h5 { font-size: 0.83em; margin: 1.67em 0; font-weight: bold }
  h6 { font-size: 0.67em; margin: 2.33em 0; font-weight: bold }
  ul, ol { margin: 1em 0; padding-left: 40px }
  li { display: list-item }
  pre { margin: 1em 0; white-space: pre; font-family: monospace; font-size: 0.8125em }
  code, kbd, samp, tt { font-family: monospace; font-size: 0.8125em }
  b, strong { font-weight: bold }
  i, em, cite, var, dfn { font-style: italic }
  u, ins { text-decoration: underline }
  s, strike, del { text-decoration: line-through }
  a { color: rgb(0, 0, 238); text-decoration: underline }
  small { font-size: 0.8333em }
  big { font-size: 1.2em }
  sub { vertical-align: sub; font-size: 0.8333em }
  sup { vertical-align: super; font-size: 0.8333em }
  mark { background-color: rgb(255, 255, 0); color: rgb(0, 0, 0) }
  center { display: block; text-align: center }
  table { display: table }
  td, th { display: table-cell; padding: 1px }
  text { white-space: nowrap }
`);

const enum Origin {
  Browser,
  Attribute,
  Author,
  Inline,
  AuthorImportant,
  InlineImportant,
}

interface Declared {
  value: string;
  origin: Origin;
  specificity: number;
  order: number;
}

const sheets = new Map<string, StyleSheet>();
let cached = { mutation: -1, styles: new WeakMap<DomElement, ComputedStyle>() };
let documentSheets: { mutation: number; sheets: StyleSheet[] } = { mutation: -1, sheets: [] };

export function computedStyle(element: DomElement): ComputedStyle {
  if (cached.mutation !== mutations.count) {
    cached = { mutation: mutations.count, styles: new WeakMap() };
  }
  let style = cached.styles.get(element);
  if (!style) {
    style = new ComputedStyle(element);
    cached.styles.set(element, style);
  }
  return style;
}

/** What `getComputedStyle` answers. Values are resolved as they are asked for. */
export class ComputedStyle {
  readonly parent: ComputedStyle | null;
  private readonly declared: Map<string, Declared>;
  private readonly values = new Map<string, string>();
  private size = 0;

  constructor(private readonly element: DomElement) {
    this.parent = element.parentElement ? computedStyle(element.parentElement) : null;
    this.declared = declarationsOf(element);
  }

  get(name: string): string {
    let value = this.values.get(name);
    if (value === undefined) {
      value = this.resolve(name);
      this.values.set(name, value);
    }
    return value;
  }

  getPropertyValue(name: string): string {
    return name === "font-size" ? `${this.fontSize}px` : this.get(name);
  }

  /** In CSS pixels. */
  get fontSize(): number {
    if (this.size === 0) this.size = this.resolveFontSize();
    return this.size;
  }

  get fontWeight(): number {
    const parent = this.parent?.fontWeight ?? 400;
    const value = this.own("font-weight");
    if (value === null) return parent;
    if (value === "bold") return 700;
    if (value === "bolder") return parent >= 600 ? 900 : 700;
    if (value === "lighter") return parent >= 800 ? 700 : 400;
    const weight = Number(value);
    return weight > 0 ? weight : 400;
  }

  /** A length in CSS pixels, where a percentage is of `whole`. */
  length(name: string, whole = 0): number | null {
    return parseLength(this.get(name), this.fontSize, whole);
  }

  /** What this element says about the property, or null when it says nothing. */
  own(name: string): string | null {
    return this.declared.has(name) ? this.get(name) : null;
  }

  private resolve(name: string): string {
    const declared = this.declared.get(name);
    const inherited = () =>
      INHERITED.has(name) || name.startsWith("--") ? this.fromParent(name) : initialValue(name);
    if (!declared) return inherited();
    const value = this.substitute(declared.value);
    if (value === null || value === "unset") return inherited();
    if (value === "inherit") return this.fromParent(name);
    if (value === "initial") return initialValue(name);
    if (value === "revert") return this.reverted(name) ?? inherited();
    if (/^currentcolor$/i.test(value)) {
      return name === "color" ? this.fromParent("color") : this.get("color");
    }
    return value;
  }

  private reverted(name: string): string | null {
    const value = browserDeclarations(this.element).get(name)?.value;
    return value ?? null;
  }

  private fromParent(name: string): string {
    return this.parent?.get(name) ?? initialValue(name);
  }

  private substitute(value: string): string | null {
    if (!value.includes("var(")) return value;
    let missing = false;
    const text = value.replace(
      /var\(\s*(--[\w-]+)\s*(?:,((?:[^()]|\([^()]*\))*))?\)/g,
      (_, name: string, fallback: string | undefined) => {
        const found = this.get(name) || fallback?.trim();
        missing ||= !found;
        return found ?? "";
      },
    );
    return missing ? null : text;
  }

  private resolveFontSize(): number {
    const parent = this.parent?.fontSize ?? 16;
    const declared = this.declared.get("font-size");
    if (!declared) return parent;
    const value = this.substitute(declared.value)?.trim().toLowerCase() ?? "";
    if (value === "smaller") return parent / 1.2;
    if (value === "larger") return parent * 1.2;
    const keyword = FONT_SIZES[value];
    if (keyword) return keyword;
    const ex =
      value.endsWith("ex") && this.parent ? new SizedFont(this.parent, 1).metrics.xHeight : 0;
    return parseLength(value, parent, parent, ex) ?? parent;
  }
}

const FONT_SIZES: Record<string, number> = {
  "xx-small": 9,
  "x-small": 10,
  small: 13,
  medium: 16,
  large: 18,
  "x-large": 24,
  "xx-large": 32,
};

const initialValue = (name: string) =>
  INITIAL[name] ?? (/^(?:padding|margin|border)-/.test(name) ? "0px" : "");

function declarationsOf(element: DomElement): Map<string, Declared> {
  const winners = browserDeclarations(element);
  if (element.namespaceURI !== HTML_NAMESPACE) {
    for (const { name, value } of element.attributes) {
      if (PRESENTATION.has(name) && value !== "") {
        declare(winners, { name, value, important: false }, Origin.Attribute, 0, 0);
      }
    }
  }
  for (const sheet of authorSheets(element)) declareRules(winners, sheet.matching(element));
  if (element.hasAttribute("style")) {
    for (const declaration of expandShorthands(element.style.declarations)) {
      const origin = declaration.important ? Origin.InlineImportant : Origin.Inline;
      declare(winners, declaration, origin, 0, 0);
    }
  }
  return winners;
}

function browserDeclarations(element: DomElement): Map<string, Declared> {
  const winners = new Map<string, Declared>();
  for (const { declarations, specificity, order } of BROWSER_SHEET.matching(element)) {
    for (const declaration of declarations) {
      declare(winners, declaration, Origin.Browser, specificity, order);
    }
  }
  return winners;
}

function declareRules(winners: Map<string, Declared>, rules: MatchedRule[]): void {
  for (const { declarations, specificity, order } of rules) {
    for (const declaration of declarations) {
      const origin = declaration.important ? Origin.AuthorImportant : Origin.Author;
      declare(winners, declaration, origin, specificity, order);
    }
  }
}

function declare(
  winners: Map<string, Declared>,
  { name, value }: Declaration,
  origin: Origin,
  specificity: number,
  order: number,
): void {
  if (COLORS.has(name) && NO_COLOR.test(value)) return;
  const winner = winners.get(name);
  if (winner) {
    const rank = origin - winner.origin || specificity - winner.specificity || order - winner.order;
    if (rank < 0) return;
  }
  winners.set(name, { value, origin, specificity, order });
}

/** Every style element of the document applies to all of it, wherever it is. */
function authorSheets(element: DomElement): StyleSheet[] {
  const root = element.getRootNode();
  if (!(root instanceof DomDocument)) return [];
  if (documentSheets.mutation === mutations.count) return documentSheets.sheets;
  const elements = root.getElementsByTagName("style");
  const found = elements.map((style, index) => {
    const text = style.textContent ?? "";
    const key = `${index}:${text}`;
    let sheet = sheets.get(key);
    if (!sheet) {
      if (sheets.size > 32) sheets.clear();
      sheet = new StyleSheet(text, index * 1_000_000);
      sheets.set(key, sheet);
    }
    return sheet;
  });
  documentSheets = { mutation: mutations.count, sheets: found };
  return found;
}
