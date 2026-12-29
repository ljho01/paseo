import { parseDeclarations, splitTopLevel, type Declaration } from "./declarations";
import type { DomElement } from "./nodes";
import { compileSelector, matchesComplex, type ComplexSelector } from "./selectors";

interface Rule {
  selector: ComplexSelector;
  declarations: Declaration[];
  order: number;
}

export interface MatchedRule {
  specificity: number;
  order: number;
  declarations: Declaration[];
}

/** The style rules of one sheet, by what the element itself has to have to match them. */
export class StyleSheet {
  private readonly rules = new Map<string, Rule[]>();

  constructor(text: string, firstOrder = 0) {
    let order = firstOrder;
    for (const { prelude, body } of styleRules(text)) {
      const declarations = expandShorthands(parseDeclarations(body));
      if (declarations.length === 0) continue;
      for (const part of splitTopLevel(prelude, ",")) {
        order += 1;
        this.add(part.trim(), declarations, order);
      }
    }
  }

  matching(element: DomElement): MatchedRule[] {
    const matched: MatchedRule[] = [];
    const id = element.getAttribute("id");
    const keys = ["*", element.localName.toLowerCase()];
    if (id) keys.push(`#${id}`);
    for (const name of element.classNames()) keys.push(`.${name}`);
    for (const key of keys) {
      for (const { selector, declarations, order } of this.rules.get(key) ?? []) {
        if (!matchesComplex(element, selector)) continue;
        matched.push({ specificity: selector.specificity, order, declarations });
      }
    }
    return matched;
  }

  private add(selector: string, declarations: Declaration[], order: number): void {
    let complex: ComplexSelector;
    try {
      [complex] = compileSelector(selector);
    } catch {
      // A browser drops a rule that it does not understand.
      return;
    }
    const { key } = complex.compounds[complex.compounds.length - 1];
    const rules = this.rules.get(key) ?? [];
    rules.push({ selector: complex, declarations, order });
    this.rules.set(key, rules);
  }
}

function* styleRules(source: string): Generator<{ prelude: string; body: string }> {
  const text = source.replace(/\/\*[\s\S]*?\*\//g, "");
  let position = 0;
  while (position < text.length) {
    const open = text.indexOf("{", position);
    if (open < 0) return;
    // A statement such as @import has no block.
    const statement = text.lastIndexOf(";", open);
    const prelude = text.slice(Math.max(position, statement + 1), open).trim();
    const close = blockEnd(text, open);
    if (!prelude.startsWith("@")) yield { prelude, body: text.slice(open + 1, close) };
    position = close + 1;
  }
}

function blockEnd(text: string, open: number): number {
  let depth = 0;
  for (let index = open; index < text.length; index += 1) {
    if (text[index] === "{") depth += 1;
    if (text[index] !== "}") continue;
    depth -= 1;
    if (depth === 0) return index;
  }
  return text.length;
}

const SIDES = ["top", "right", "bottom", "left"];

export function expandShorthands(declarations: readonly Declaration[]): Declaration[] {
  return declarations.flatMap((declaration) => {
    const { name, value, important } = declaration;
    const each = (names: string[], values: string[]) =>
      names.map((longhand, index) => ({ name: longhand, value: values[index], important }));
    if (name === "margin" || name === "padding") {
      const [top, right = top, bottom = top, left = right] = value.split(/\s+/);
      return each(
        SIDES.map((side) => `${name}-${side}`),
        [top, right, bottom, left],
      );
    }
    if (name === "marker") {
      return each(["marker-start", "marker-mid", "marker-end"], [value, value, value]);
    }
    if (name === "background") return each(["background-color"], [value]);
    if (name === "text-decoration") return each(["text-decoration-line"], [value]);
    return [declaration];
  });
}
