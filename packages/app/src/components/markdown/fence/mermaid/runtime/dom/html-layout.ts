import { computedStyle, type ComputedStyle } from "./computed-style";
import { floorToUnit, SizedFont } from "./fonts";
import {
  breakLines,
  inlineItems,
  isRendered,
  isReplaced,
  lineWidth,
  type InlineItem,
  type LinePiece,
} from "./html-lines";
import type { Box } from "./matrix";
import { DomElement, type DomNode } from "./nodes";

/** Text of one style on one line. */
export interface HtmlTextRun {
  text: string;
  style: ComputedStyle;
  x: number;
  baseline: number;
  width: number;
}

export interface HtmlLayout {
  width: number;
  height: number;
  boxes: { element: DomElement; box: Box }[];
  /** In paint order. */
  backgrounds: { box: Box; color: string }[];
  runs: HtmlTextRun[];
}

interface Available {
  width: number;
  /** What a percentage is of. Null when the content decides. */
  height: number | null;
}

/**
 * The boxes and lines of a label: blocks, a table around its only cell, a row of flex items, and
 * inline text. Positions are relative to the content box of `root`.
 */
export function layoutHtml(root: DomElement, available: Available, scale: number): HtmlLayout {
  return new LabelLayout(scale).content(root, available);
}

class LabelLayout {
  constructor(private readonly scale: number) {}

  content(element: DomElement, available: Available): HtmlLayout {
    const style = computedStyle(element);
    if (style.get("display").endsWith("flex")) return this.flexRow(element, style, available);
    const layout = emptyLayout();
    let margin = 0;
    for (const group of blockGroups(element)) {
      if (group instanceof DomElement) {
        const outside = sides(computedStyle(group), "margin", available.width);
        layout.height += Math.max(outside.top - margin, 0);
        const child = this.block(group, available);
        merge(layout, child, outside.left, layout.height);
        layout.width = Math.max(layout.width, child.width + outside.left + outside.right);
        layout.height += child.height + outside.bottom;
        margin = outside.bottom;
      } else {
        const lines = this.lines(group, element, style, available.width);
        merge(layout, lines, 0, layout.height);
        layout.width = Math.max(layout.width, lines.width);
        layout.height += lines.height;
        margin = 0;
      }
    }
    return layout;
  }

  private block(element: DomElement, available: Available, fixedWidth?: number): HtmlLayout {
    const style = computedStyle(element);
    const padding = sides(style, "padding", available.width);
    const horizontal = padding.left + padding.right;
    const width = fixedWidth ?? this.usedWidth(element, style, available.width, horizontal);
    const isCell = style.get("display") === "table-cell";
    // A cell is as high as its row, which is as high as a table with a height of its own.
    const row = isInTable(element) ? available.height : null;
    const height = isCell ? row : lengthOf(style, "height", available.height);
    const content = this.content(element, { width: width - horizontal, height });
    const natural = content.height + padding.top + padding.bottom;
    const used = Math.max(natural, height ?? 0);
    const drop = isCell && style.get("vertical-align") === "middle" ? (used - natural) / 2 : 0;
    const layout = { ...emptyLayout(), width, height: used };
    const box = { x: 0, y: 0, width, height: used };
    layout.boxes.push({ element, box });
    const color = style.get("background-color");
    const isInline = style.get("display") === "inline";
    if (!isInline && isVisibleColor(color)) layout.backgrounds.push({ box: { ...box }, color });
    merge(layout, content, padding.left, padding.top + drop);
    return layout;
  }

  private usedWidth(
    element: DomElement,
    style: ComputedStyle,
    available: number,
    horizontal: number,
  ): number {
    const limit = lengthOf(style, "max-width", available) ?? Infinity;
    const wanted = lengthOf(style, "width", available);
    const display = style.get("display");
    const isLoneCell = display === "table-cell" && !isInTable(element);
    if (display === "table" || isLoneCell) {
      const { min, max } = this.contentWidths(element);
      if (isLoneCell) return Math.min(wanted ?? max + horizontal, limit, available);
      const width = wanted ?? Math.min(max + horizontal, available);
      return Math.max(Math.min(width, limit), min + horizontal);
    }
    return Math.min(wanted === null ? available : wanted + horizontal, limit);
  }

  /** The widths with a break at every opportunity, and with none. */
  private contentWidths(element: DomElement): { min: number; max: number } {
    let min = 0;
    let max = 0;
    const include = (least: number, most: number) => {
      min = Math.max(min, least);
      max = Math.max(max, most);
    };
    for (const group of blockGroups(element)) {
      if (group instanceof DomElement) {
        const { least, most } = this.outerWidths(group);
        include(least, most);
      } else {
        const items = inlineItems(group, element);
        const widest = (available: number) =>
          Math.max(0, ...breakLines(items, available, this.scale).map(lineWidth));
        include(widest(0), widest(Infinity));
      }
    }
    return { min, max };
  }

  private outerWidths(element: DomElement): { least: number; most: number } {
    const style = computedStyle(element);
    const padding = sides(style, "padding", 0);
    const margin = sides(style, "margin", 0);
    const around = padding.left + padding.right + margin.left + margin.right;
    const fixed = lengthOf(style, "width", null);
    const { min, max } = fixed === null ? this.contentWidths(element) : { min: fixed, max: fixed };
    return { least: min + around, most: max + around };
  }

  private flexRow(element: DomElement, style: ComputedStyle, available: Available): HtmlLayout {
    const items = element.children.filter(isRendered).map((child) => {
      const wanted = lengthOf(computedStyle(child), "width", available.width);
      const width = Math.min(wanted ?? this.outerWidths(child).most, available.width);
      return this.block(child, { width: available.width, height: null }, width);
    });
    const total = items.reduce((sum, item) => sum + item.width, 0);
    const height = available.height ?? Math.max(0, ...items.map((item) => item.height));
    const layout = { ...emptyLayout(), width: Math.max(total, available.width), height };
    let x = (available.width - total) * shareBefore(style.get("justify-content"));
    for (const item of items) {
      merge(layout, item, x, (height - item.height) * shareBefore(style.get("align-items")));
      x += item.width;
    }
    return layout;
  }

  private lines(
    nodes: DomNode[],
    block: DomElement,
    style: ComputedStyle,
    available: number,
  ): HtmlLayout {
    const layout = emptyLayout();
    const share = shareBefore(style.get("text-align"));
    for (const line of breakLines(inlineItems(nodes, block), available, this.scale)) {
      const width = lineWidth(line);
      const spare = Number.isFinite(available) ? Math.max(0, available - width) : 0;
      this.placeLine(layout, line, block, floorToUnit(spare * share, this.scale));
      layout.width = Math.max(layout.width, width);
    }
    return layout;
  }

  private placeLine(layout: HtmlLayout, line: LinePiece[], block: DomElement, left: number): void {
    const extents = line.map(({ item }) => this.extent(item, block));
    // The block's own font takes part in every line, as if the line had some empty text in it.
    const strut = this.lineExtent(computedStyle(block));
    const ascent = Math.max(strut.ascent, ...extents.map((extent) => extent.ascent));
    const descent = Math.max(strut.descent, ...extents.map((extent) => extent.descent));
    let x = left;
    for (const [index, { item, text, width }] of line.entries()) {
      const baseline = layout.height + ascent - extents[index].raise;
      if (item.kind === "box") {
        const box = { x, y: baseline - item.height, width, height: item.height };
        layout.boxes.push({ element: item.element, box });
      } else if (text !== "") {
        const style = computedStyle(item.element);
        const { metrics } = new SizedFont(style, this.scale);
        const height = metrics.ascent + metrics.descent;
        addInlineBoxes(layout, item.element, block, {
          x,
          y: baseline - metrics.ascent,
          width,
          height,
        });
        layout.runs.push({ text, style, x, baseline, width });
      }
      x += width;
    }
    layout.height += ascent + descent;
  }

  private extent(item: InlineItem, block: DomElement): LineExtent & { raise: number } {
    const style = computedStyle(item.element);
    if (item.kind === "box") {
      const raise = style.length("vertical-align", style.fontSize) ?? 0;
      return { ascent: item.height + raise, descent: -raise, raise };
    }
    const { ascent, descent } = this.lineExtent(style);
    const raise = raiseOf(item.element, block);
    return { ascent: ascent + raise, descent: descent - raise, raise };
  }

  private lineExtent(style: ComputedStyle): LineExtent {
    const { ascent, descent } = new SizedFont(style, this.scale).metrics;
    const lineHeight = style.get("line-height");
    const factor = /^[\d.]+$/.test(lineHeight) ? Number(lineHeight) * style.fontSize : null;
    const height = factor ?? lengthOf(style, "line-height", style.fontSize) ?? ascent + descent;
    // Chrome rounds the half above the text down to a device pixel.
    const above = Math.floor(((height - ascent - descent) / 2) * this.scale) / this.scale;
    return { ascent: ascent + above, descent: height - ascent - above };
  }
}

interface LineExtent {
  ascent: number;
  descent: number;
}

const emptyLayout = (): HtmlLayout => ({
  width: 0,
  height: 0,
  boxes: [],
  backgrounds: [],
  runs: [],
});

function merge(into: HtmlLayout, layout: HtmlLayout, x: number, y: number): void {
  const moved = (box: Box): Box => ({ ...box, x: box.x + x, y: box.y + y });
  for (const { element, box } of layout.boxes) into.boxes.push({ element, box: moved(box) });
  for (const { box, color } of layout.backgrounds)
    into.backgrounds.push({ box: moved(box), color });
  for (const run of layout.runs) {
    into.runs.push({ ...run, x: run.x + x, baseline: run.baseline + y });
  }
}

/** The inline elements around a piece of text are at least as large as it. */
function addInlineBoxes(
  layout: HtmlLayout,
  element: DomElement,
  block: DomElement,
  box: Box,
): void {
  const around: DomElement[] = [];
  for (let current = element; current !== block; current = current.parentElement!) {
    around.unshift(current);
  }
  for (const current of around) {
    layout.boxes.push({ element: current, box: { ...box } });
    const color = computedStyle(current).get("background-color");
    if (isVisibleColor(color)) layout.backgrounds.push({ box: { ...box }, color });
  }
}

/** How far `sub`, `super` or a length lifts text off the baseline of its line. */
function raiseOf(element: DomElement, block: DomElement): number {
  let raise = 0;
  for (let current = element; current !== block; current = current.parentElement!) {
    const style = computedStyle(current);
    const outerSize = computedStyle(current.parentElement!).fontSize;
    const align = style.get("vertical-align");
    if (align === "sub") raise -= outerSize / 5 + 1;
    else if (align === "super") raise += outerSize / 3 + 1;
    else raise += style.length("vertical-align", style.fontSize) ?? 0;
  }
  return raise;
}

const isInTable = (element: DomElement) => {
  const parent = element.parentElement;
  return parent !== null && computedStyle(parent).get("display") === "table";
};

const INLINE = new Set(["inline", "inline-block", "none", ""]);

/** Whether an element, or something inside of it, takes a line of its own. */
function isBlock(node: DomNode): node is DomElement {
  if (!(node instanceof DomElement) || isReplaced(node)) return false;
  const display = computedStyle(node).get("display");
  if (display === "none") return false;
  return !INLINE.has(display) || (display === "inline" && node.childNodes.some(isBlock));
}

/** The children of a block: its block-level children, and what is inline between them. */
function blockGroups(element: DomElement): (DomElement | DomNode[])[] {
  const groups: (DomElement | DomNode[])[] = [];
  let inline: DomNode[] = [];
  const flush = () => {
    if (inline.length > 0 && inlineItems(inline, element).length > 0) groups.push(inline);
    inline = [];
  };
  for (const child of element.childNodes) {
    if (isBlock(child)) {
      flush();
      groups.push(child);
    } else {
      inline.push(child);
    }
  }
  flush();
  return groups;
}

function lengthOf(style: ComputedStyle, name: string, whole: number | null): number | null {
  const value = style.get(name);
  if (value.endsWith("%") && whole === null) return null;
  return style.length(name, whole ?? 0);
}

function sides(style: ComputedStyle, name: "margin" | "padding", whole: number) {
  const side = (edge: string) => style.length(`${name}-${edge}`, whole) ?? 0;
  return { top: side("top"), right: side("right"), bottom: side("bottom"), left: side("left") };
}

/** Which part of the free space comes before the content. */
function shareBefore(alignment: string): number {
  if (alignment === "center") return 0.5;
  return /^(?:right|end|flex-end)$/.test(alignment) ? 1 : 0;
}

const isVisibleColor = (color: string) =>
  color !== "" && color !== "none" && !/^transparent$|^rgba\([^)]*,\s*0\)$/i.test(color);
