import { computedStyle, type ComputedStyle } from "./computed-style";
import { roundToUnit, SizedFont, type FontMetrics } from "./fonts";
import { parseLength } from "./lengths";
import type { Box } from "./matrix";
import { DomElement, DomText, mutations, type DomNode } from "./nodes";

/** Text of one style on one baseline, in the coordinates of its text element. */
export interface TextRun {
  text: string;
  element: DomElement;
  style: ComputedStyle;
  font: SizedFont;
  x: number;
  width: number;
  /** The box of the line, and the baseline in it. */
  top: number;
  height: number;
  baseline: number;
}

interface Position {
  x?: number;
  y?: number;
  dx?: number;
  dy?: number;
}

interface Character {
  text: string;
  /** Text of one node is shaped as one. */
  node: DomNode;
  element: DomElement;
  position: Position;
}

interface Viewport {
  width: number;
  height: number;
}

let cached = { mutation: -1, runs: new Map<DomElement, TextRun[]>() };

/** Lays out a text element, `scale` device pixels to a unit. */
export function layoutText(text: DomElement, scale: number, viewport: Viewport): TextRun[] {
  if (cached.mutation !== mutations.count) cached = { mutation: mutations.count, runs: new Map() };
  let runs = cached.runs.get(text);
  if (!runs) {
    runs = new TextLayout(text, scale, viewport).run();
    cached.runs.set(text, runs);
  }
  return runs;
}

export const runBox = ({ x, top, width, height }: TextRun): Box => ({ x, y: top, width, height });

class TextLayout {
  private readonly characters: Character[] = [];
  private endsWithSpace = true;

  constructor(
    private readonly root: DomElement,
    private readonly scale: number,
    private readonly viewport: Viewport,
  ) {}

  run(): TextRun[] {
    this.collect(this.root);
    // Collapsible space at the end is dropped.
    if (this.characters.length > 0 && this.endsWithSpace) this.characters.pop();
    return this.place();
  }

  private collect(element: DomElement): void {
    if (computedStyle(element).get("display") === "none") return;
    const first = this.characters.length;
    for (const child of element.childNodes) {
      if (child instanceof DomText) this.addText(child, element);
      else if (child instanceof DomElement && TEXT_CONTENT.has(child.localName)) {
        this.collect(child);
      }
    }
    this.assignPositions(element, first);
  }

  private addText(node: DomText, element: DomElement): void {
    const keep = preservesSpace(element);
    for (const text of node.data) {
      const isSpace = /[ \t\n\r\f]/.test(text);
      if (isSpace && !keep && this.endsWithSpace) continue;
      this.endsWithSpace = isSpace && !keep;
      this.characters.push({ text: isSpace ? " " : text, node, element, position: {} });
    }
  }

  /** The innermost element that has a position for a character wins. */
  private assignPositions(element: DomElement, first: number): void {
    const { fontSize } = computedStyle(element);
    for (const name of ["x", "y", "dx", "dy"] as const) {
      const list = element.getAttribute(name);
      if (!list) continue;
      const whole = name.endsWith("x") ? this.viewport.width : this.viewport.height;
      for (const [index, value] of list
        .trim()
        .split(/[\s,]+/)
        .entries()) {
        const character = this.characters[first + index];
        const length = parseLength(value, fontSize, whole);
        if (character && length !== null) character.position[name] ??= length;
      }
    }
  }

  private place(): TextRun[] {
    const runs: TextRun[] = [];
    const pen = { x: 0, y: 0 };
    let chunk: TextRun[] = [];
    let start = 0;
    while (start < this.characters.length) {
      const { position, element, node } = this.characters[start];
      if (start === 0 || position.x !== undefined || position.y !== undefined) {
        anchorChunk(chunk);
        chunk = [];
      }
      pen.x = (position.x ?? pen.x) + (position.dx ?? 0);
      pen.y = (position.y ?? pen.y) + (position.dy ?? 0);
      let end = start + 1;
      while (this.characters[end]?.node === node && !isPlaced(this.characters[end])) end += 1;
      const text = this.characters.slice(start, end).map((character) => character.text);
      const placed = this.placeRun(text.join(""), element, pen);
      runs.push(placed);
      chunk.push(placed);
      pen.x += placed.width;
      start = end;
    }
    anchorChunk(chunk);
    return this.fitLength(runs);
  }

  private placeRun(text: string, element: DomElement, pen: { x: number; y: number }): TextRun {
    const style = computedStyle(element);
    const font = new SizedFont(style, this.scale);
    const { ascent, descent } = font.metrics;
    // Chrome rounds what is above the dominant baseline and what is below it one by one.
    const above = ascentOf(font.metrics, baselineOf(style));
    const below = roundToUnit(ascent + descent - above, this.scale);
    const top = pen.y + this.baselineShift(element) - roundToUnit(above, this.scale);
    return {
      text,
      element,
      style,
      font,
      x: pen.x,
      width: font.width(text),
      top,
      height: roundToUnit(above, this.scale) + below,
      baseline: top + ascent,
    };
  }

  /** How far `alignment-baseline` and `baseline-shift` move the nested elements down. */
  private baselineShift(element: DomElement): number {
    let shift = 0;
    for (let inner = element; inner !== this.root; inner = inner.parentElement!) {
      const style = computedStyle(inner);
      const { metrics } = new SizedFont(style, this.scale);
      shift += ascentOf(metrics, baselineOf(style)) - ascentOf(metrics, alignmentOf(style));
      shift -= parseLength(style.get("baseline-shift") || "0", style.fontSize, style.fontSize) ?? 0;
    }
    return shift;
  }

  /** `textLength`: what is missing goes between the characters. */
  private fitLength(runs: TextRun[]): TextRun[] {
    const wanted = Number.parseFloat(this.root.getAttribute("textLength") ?? "");
    if (!(wanted > 0) || runs.length !== 1) return runs;
    const [run] = runs;
    const characters = Array.from(run.text);
    if (characters.length < 2) return runs;
    const extra = (wanted - run.width) / (characters.length - 1);
    const offsets = run.font.offsets(run.text);
    const anchor = { start: 0, middle: 0.5, end: 1 }[run.style.get("text-anchor")] ?? 0;
    const left = run.x + (run.width - wanted) * anchor;
    let index = 0;
    return characters.map((text, position) => {
      const x = left + offsets[index] + extra * position;
      const width = offsets[index + text.length] - offsets[index];
      index += text.length;
      return Object.assign({}, run, { text, x, width });
    });
  }
}

const TEXT_CONTENT = new Set(["tspan", "a", "textPath"]);

const isPlaced = ({ position }: Character) =>
  position.x !== undefined ||
  position.y !== undefined ||
  position.dx !== undefined ||
  position.dy !== undefined;

function preservesSpace(element: DomElement): boolean {
  if (/^(?:pre|break-spaces)/.test(computedStyle(element).get("white-space"))) return true;
  let holder: DomElement | null = element;
  while (holder && !holder.hasAttribute("xml:space")) holder = holder.parentElement;
  return holder?.getAttribute("xml:space") === "preserve";
}

function anchorChunk(runs: TextRun[]): void {
  if (runs.length === 0) return;
  const anchor = runs[0].style.get("text-anchor");
  if (anchor !== "middle" && anchor !== "end") return;
  const left = Math.min(...runs.map((run) => run.x));
  const right = Math.max(...runs.map((run) => run.x + run.width));
  const shift = runs[0].x - (anchor === "middle" ? (left + right) / 2 : right);
  for (const run of runs) run.x += shift;
}

type Baseline = "alphabetic" | "central" | "middle" | "hanging" | "top" | "bottom" | "mathematical";

const BASELINES: Record<string, Baseline> = {
  central: "central",
  middle: "middle",
  hanging: "hanging",
  mathematical: "mathematical",
  "text-before-edge": "top",
  "before-edge": "top",
  "text-top": "top",
  "text-after-edge": "bottom",
  "after-edge": "bottom",
  "text-bottom": "bottom",
  ideographic: "bottom",
};

const baselineOf = (style: ComputedStyle): Baseline =>
  BASELINES[style.get("dominant-baseline")] ?? "alphabetic";

function alignmentOf(style: ComputedStyle): Baseline {
  const alignment = style.get("alignment-baseline");
  if (alignment === "alphabetic") return "alphabetic";
  return BASELINES[alignment] ?? baselineOf(style);
}

/** How far the top of the text is above a baseline. */
function ascentOf({ ascent, descent, xHeight }: FontMetrics, baseline: Baseline): number {
  switch (baseline) {
    case "alphabetic":
      return ascent;
    case "central":
      return (ascent + descent) / 2;
    case "middle":
      return ascent - xHeight / 2;
    case "hanging":
      return ascent * 0.2;
    case "mathematical":
      return ascent * 0.5;
    case "top":
      return 0;
    case "bottom":
      return ascent + descent;
  }
}
