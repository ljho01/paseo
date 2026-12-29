import { splitTopLevel } from "./declarations";
import type { DomElement } from "./nodes";

type Test = (element: DomElement) => boolean;
type Combinator = " " | ">" | "+" | "~";

interface Compound {
  tests: Test[];
  combinator: Combinator;
  /** What an element has to have for this compound to match: a stylesheet looks rules up by it. */
  key: string;
}

export interface ComplexSelector {
  /** The compound that the element itself has to match is the last one. */
  compounds: Compound[];
  specificity: number;
}

export type CompiledSelector = ComplexSelector[];

const ID = 1_000_000;
const CLASS = 1_000;
const TYPE = 1;

const compiled = new Map<string, CompiledSelector>();

export function compileSelector(selector: string): CompiledSelector {
  const known = compiled.get(selector);
  if (known) return known;
  const parts = splitTopLevel(selector, ",").map((part) => new SelectorParser(part.trim()).parse());
  if (compiled.size > 5_000) compiled.clear();
  compiled.set(selector, parts);
  return parts;
}

export function matchesSelector(element: DomElement, selector: CompiledSelector): boolean {
  return selector.some((complex) => matchesComplex(element, complex));
}

export function matchesComplex(element: DomElement, { compounds }: ComplexSelector): boolean {
  return matchesFrom(element, compounds, compounds.length - 1);
}

function matchesFrom(element: DomElement, compounds: Compound[], index: number): boolean {
  const compound = compounds[index];
  if (!compound.tests.every((test) => test(element))) return false;
  if (index === 0) return true;
  const { combinator } = compound;
  const step = (from: DomElement) =>
    combinator === " " || combinator === ">" ? from.parentElement : from.previousElementSibling;
  let candidate = step(element);
  while (candidate) {
    if (matchesFrom(candidate, compounds, index - 1)) return true;
    if (combinator === ">" || combinator === "+") return false;
    candidate = step(candidate);
  }
  return false;
}

const NAME = /^-?(?:[\w-]|[\u0080-\uffff]|\\[0-9a-f]{1,6}\s?|\\.)+/i;
const ATTRIBUTE =
  /^\[\s*([\w:-]+)\s*(?:([~|^$*]?=)\s*(?:"([^"]*)"|'([^']*)'|([^\]\s]+))\s*i?\s*)?\]/;

const unescape = (name: string) =>
  name.replace(/\\(?:([0-9a-f]{1,6})\s?|(.))/gi, (_, hex: string | undefined, char: string) =>
    hex ? String.fromCodePoint(Number.parseInt(hex, 16)) : char,
  );

class SelectorParser {
  private rest: string;
  private specificity = 0;

  constructor(private readonly source: string) {
    this.rest = source;
  }

  parse(): ComplexSelector {
    const compounds: Compound[] = [];
    let combinator: Combinator = " ";
    // d3 and cytoscape select from a scope with a leading combinator.
    const leading = this.take(/^\s*([>+~])\s*/);
    if (leading) {
      compounds.push({ tests: [], combinator: " ", key: "*" });
      combinator = leading[1] as Combinator;
    }
    while (this.rest !== "") {
      compounds.push(this.compound(combinator));
      const next = this.take(/^\s*([>+~])\s*|^\s+/);
      if (!next) break;
      combinator = (next[1] ?? " ") as Combinator;
    }
    if (this.rest !== "" || compounds.length === 0) this.fail();
    return { compounds, specificity: this.specificity };
  }

  private compound(combinator: Combinator): Compound {
    const tests: Test[] = [];
    let key = "*";
    const start = this.rest;
    const universal = this.take(/^\*/);
    const type = universal ? null : this.take(NAME);
    if (type) {
      const name = unescape(type[0]).toLowerCase();
      tests.push((element) => element.localName.toLowerCase() === name);
      key = name;
      this.specificity += TYPE;
    }
    while (/^[#.[:]/.test(this.rest)) {
      const part = this.simple();
      tests.push(part.test);
      if (part.key) key = part.key;
    }
    if (this.rest === start) this.fail();
    return { tests, combinator, key };
  }

  private simple(): { test: Test; key?: string } {
    const sign = this.rest[0];
    if (sign === "[") return { test: this.attribute() };
    this.rest = this.rest.slice(1);
    if (sign === ":") return { test: this.pseudo() };
    const name = unescape(this.name());
    if (sign === "#") {
      this.specificity += ID;
      return { test: (element) => element.getAttribute("id") === name, key: `#${name}` };
    }
    this.specificity += CLASS;
    return { test: (element) => element.hasClass(name), key: `.${name}` };
  }

  private attribute(): Test {
    const match = this.take(ATTRIBUTE);
    if (!match) return this.fail();
    this.specificity += CLASS;
    const [, name, operator] = match;
    const wanted = match[3] ?? match[4] ?? match[5] ?? "";
    return (element) => {
      const value = element.getAttribute(name);
      return value !== null && (!operator || compareAttribute(operator, value, wanted));
    };
  }

  private pseudo(): Test {
    if (this.rest.startsWith(":")) {
      // A pseudo-element is no element of the tree.
      this.rest = "";
      return () => false;
    }
    const name = this.name().toLowerCase();
    const argument = this.take(/^\(((?:[^()]|\([^()]*\))*)\)/)?.[1].trim();
    if (name === "not" || name === "is" || name === "where") {
      const inner = compileSelector(argument ?? "");
      if (name !== "where") {
        this.specificity += Math.max(...inner.map((selector) => selector.specificity));
      }
      return (element) => matchesSelector(element, inner) === (name !== "not");
    }
    this.specificity += CLASS;
    return structuralTest(name, argument) ?? this.fail();
  }

  private name(): string {
    return this.take(NAME)?.[0] ?? this.fail();
  }

  private take(pattern: RegExp): RegExpExecArray | null {
    const match = pattern.exec(this.rest);
    if (match) this.rest = this.rest.slice(match[0].length);
    return match;
  }

  private fail(): never {
    throw new SyntaxError(`'${this.source}' is not a valid selector`);
  }
}

function compareAttribute(operator: string, value: string, wanted: string): boolean {
  switch (operator) {
    case "=":
      return value === wanted;
    case "~=":
      return value.split(/\s+/).includes(wanted);
    case "|=":
      return value === wanted || value.startsWith(`${wanted}-`);
    case "^=":
      return wanted !== "" && value.startsWith(wanted);
    case "$=":
      return wanted !== "" && value.endsWith(wanted);
    default:
      return wanted !== "" && value.includes(wanted);
  }
}

/** Nothing is hovered, focused or visited in a tree that nobody looks at. */
const INERT = new Set(["hover", "focus", "active", "visited", "focus-visible", "focus-within"]);

function structuralTest(name: string, argument: string | undefined): Test | null {
  if (INERT.has(name)) return () => false;
  switch (name) {
    case "root":
      return (element) => element.ownerDocument?.documentElement === element;
    case "empty":
      return (element) => element.firstChild === null;
    case "first-child":
      return (element) => element.previousElementSibling === null;
    case "last-child":
      return (element) => element.nextElementSibling === null;
    case "only-child":
      return (element) => !element.previousElementSibling && !element.nextElementSibling;
    case "first-of-type":
      return (element) => positionOf(element, true) === 1;
    case "nth-child":
      return nthTest(argument, (element) => positionOf(element, false));
    case "nth-of-type":
      return nthTest(argument, (element) => positionOf(element, true));
    default:
      return null;
  }
}

function positionOf(element: DomElement, sameType: boolean): number {
  let position = 1;
  let sibling = element.previousElementSibling;
  while (sibling) {
    if (!sameType || sibling.localName === element.localName) position += 1;
    sibling = sibling.previousElementSibling;
  }
  return position;
}

function nthTest(formula = "", position: (element: DomElement) => number): Test | null {
  const text = formula
    .replace(/^odd$/i, "2n+1")
    .replace(/^even$/i, "2n")
    .replace(/\s+/g, "");
  const match = /^(?:([+-]?\d*)n)?([+-]?\d+)?$/i.exec(text);
  if (!match || text === "") return null;
  const factors: Record<string, number> = { "": 1, "+": 1, "-": -1 };
  const step = match[1] === undefined ? 0 : (factors[match[1]] ?? Number(match[1]));
  const offset = Number(match[2] ?? 0);
  return (element) => {
    const distance = position(element) - offset;
    return step === 0 ? distance === 0 : distance % step === 0 && distance / step >= 0;
  };
}
