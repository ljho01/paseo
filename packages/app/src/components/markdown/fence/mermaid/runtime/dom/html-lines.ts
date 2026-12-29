import { computedStyle, type ComputedStyle } from "./computed-style";
import { SizedFont, textHost } from "./fonts";
import { DomElement, DomText, SVG_NAMESPACE, type DomNode } from "./nodes";

/** Text, a forced break, or an element that stands in the line as it is. */
export type InlineItem =
  | { kind: "text"; element: DomElement; text: string }
  | { kind: "break"; element: DomElement }
  | { kind: "box"; element: DomElement; width: number; height: number };

export interface LinePiece {
  item: InlineItem;
  text: string;
  width: number;
}

export const isRendered = (element: DomElement) => computedStyle(element).get("display") !== "none";

/** Whether an element is drawn by itself instead of by its content. */
export const isReplaced = (element: DomElement) =>
  element.namespaceURI === SVG_NAMESPACE || element.localName === "img";

const spaceOf = (element: DomElement) => computedStyle(element).get("white-space");
const keepsSpace = (element: DomElement) =>
  /^(?:pre$|pre-wrap|break-spaces)/.test(spaceOf(element));
const wraps = (element: DomElement) => !/^(?:nowrap|pre)$/.test(spaceOf(element));

/** The text of inline content with its white space collapsed as its style says. */
export function inlineItems(nodes: DomNode[], block: DomElement): InlineItem[] {
  const collector = new InlineCollector();
  for (const node of nodes) collector.visit(node, block);
  return collector.finish();
}

class InlineCollector {
  private readonly items: InlineItem[] = [];
  /** Collapsible space after collapsible space, or at the start of a line, is dropped. */
  private afterSpace = true;

  visit(node: DomNode, parent: DomElement): void {
    if (node instanceof DomText) {
      this.addText(node.data, parent);
      return;
    }
    if (!(node instanceof DomElement) || !isRendered(node)) return;
    const style = computedStyle(node);
    if (node.localName === "br") {
      this.addBreak(parent);
    } else if (style.get("display") === "inline-block" || isReplaced(node)) {
      this.items.push({ kind: "box", element: node, ...replacedSize(node, style) });
      this.afterSpace = false;
    } else {
      for (const child of node.childNodes) this.visit(child, node);
    }
  }

  finish(): InlineItem[] {
    this.trimEnd();
    return this.items;
  }

  private addText(data: string, element: DomElement): void {
    const keeps = keepsSpace(element);
    const parts = keeps || spaceOf(element) === "pre-line" ? data.split(/\r?\n/) : [data];
    for (const [index, part] of parts.entries()) {
      if (index > 0) this.addBreak(element);
      const cased = inCase(part, computedStyle(element).get("text-transform"));
      const text = keeps ? cased.replace(/\t/g, "        ") : this.collapse(cased);
      if (text === "") continue;
      this.items.push({ kind: "text", element, text });
      this.afterSpace = !keeps && text.endsWith(" ");
    }
  }

  private collapse(part: string): string {
    const text = part.replace(/[ \t\n\r\f]+/g, " ");
    return this.afterSpace ? text.replace(/^ /, "") : text;
  }

  private addBreak(element: DomElement): void {
    this.trimEnd();
    this.items.push({ kind: "break", element });
    this.afterSpace = true;
  }

  private trimEnd(): void {
    const last = this.items.at(-1);
    if (last?.kind !== "text" || keepsSpace(last.element)) return;
    last.text = last.text.replace(/ $/, "");
    if (last.text === "") this.items.pop();
  }
}

function inCase(text: string, transform: string): string {
  if (transform === "uppercase") return text.toUpperCase();
  if (transform === "lowercase") return text.toLowerCase();
  if (transform !== "capitalize") return text;
  return text.replace(/(^|[\s(-])(\p{L})/gu, (_, before, letter) => before + letter.toUpperCase());
}

/** An empty icon takes the size its style gives it. */
function replacedSize(
  element: DomElement,
  style: ComputedStyle,
): { width: number; height: number } {
  const size = (name: string) =>
    style.length(name) ?? Number.parseFloat(element.getAttribute(name) ?? "0");
  return { width: size("width") || 0, height: size("height") || 0 };
}

export const lineWidth = (line: LinePiece[]) => line.reduce((sum, piece) => sum + piece.width, 0);

export function breakLines(items: InlineItem[], available: number, scale: number): LinePiece[][] {
  const lines: LinePiece[][] = [];
  let paragraph: InlineItem[] = [];
  const breaker = new LineBreaker(available, scale);
  for (const item of items) {
    if (item.kind !== "break") {
      paragraph.push(item);
      continue;
    }
    // A break on a line of its own makes an empty line.
    if (paragraph.length === 0) lines.push([{ item, text: "", width: 0 }]);
    else lines.push(...breaker.wrap(paragraph));
    paragraph = [];
  }
  if (paragraph.length > 0) lines.push(...breaker.wrap(paragraph));
  return lines;
}

class LineBreaker {
  constructor(
    private readonly available: number,
    private readonly scale: number,
  ) {}

  wrap(items: InlineItem[]): LinePiece[][] {
    const starts: number[] = [];
    let text = "";
    for (const item of items) {
      starts.push(text.length);
      text += item.kind === "text" ? item.text : "\ufffc";
    }
    const cut = (from: number, to: number) => this.cut(items, starts, from, to);
    if (this.available === Infinity) return [cut(0, text.length)];
    const itemBefore = (offset: number) => items[starts.findLastIndex((start) => start < offset)];
    const breaks = Array.from(textHost().lineBreaks(text)).filter(
      (offset) => offset > 0 && offset < text.length && wraps(itemBefore(offset).element),
    );
    const lines: LinePiece[][] = [];
    let from = 0;
    let fitting = 0;
    for (const to of [...breaks, text.length]) {
      if (fitting > from && lineWidth(cut(from, to)) > this.available + 1e-6) {
        lines.push(cut(from, fitting));
        from = fitting;
      }
      fitting = to;
    }
    lines.push(cut(from, text.length));
    return lines;
  }

  /** The pieces of a part of the text. Collapsible space at its end hangs, and has no width. */
  private cut(items: InlineItem[], starts: number[], from: number, to: number): LinePiece[] {
    const pieces: LinePiece[] = [];
    for (const [index, item] of items.entries()) {
      if (item.kind !== "text") {
        const isInside = starts[index] >= from && starts[index] < to;
        if (isInside && item.kind === "box") pieces.push({ item, text: "", width: item.width });
        continue;
      }
      const first = Math.max(from - starts[index], 0);
      let text = item.text.slice(first, Math.max(to - starts[index], 0));
      const isLast = to <= starts[index] + item.text.length;
      if (isLast && !keepsSpace(item.element)) text = text.replace(/ +$/, "");
      if (text === "") continue;
      const width = new SizedFont(computedStyle(item.element), this.scale).width(text);
      pieces.push({ item, text, width });
    }
    return pieces;
  }
}
