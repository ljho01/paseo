import { computedStyle, INHERITED, type ComputedStyle } from "./dom/computed-style";
import {
  attribute,
  deviceScale,
  foreignLayout,
  isOuterSvg,
  localMatrix,
  objectBox,
  pathOf,
  screenMatrix,
  svgSize,
  textRuns,
  UNRENDERED,
  viewBoxMatrix,
  viewBoxOf,
} from "./dom/geometry";
import { SizedFont } from "./dom/fonts";
import type { HtmlTextRun } from "./dom/html-layout";
import { multiply, transformBox, translation, type Box, type Matrix } from "./dom/matrix";
import { DomElement, SVG_NAMESPACE } from "./dom/nodes";
import { runBox, type TextRun } from "./dom/svg-text";

/** One run of text, where it is drawn in the diagram's own pixels. */
export interface DrawingText {
  text: string;
  x: number;
  /** The baseline. */
  y: number;
  width: number;
  size: number;
  families: string;
  weight: number;
  italic: boolean;
  color: string;
  opacity: number;
  /** What a `filter: brightness()` around the text multiplies its color with. */
  brightness?: number;
  clip?: [x: number, y: number, width: number, height: number];
}

/** Shapes, and the text over them. The host draws the shapes as one picture. */
export interface DrawingLayer {
  svg: string;
  /** Whether the shapes are drawn in whole pixels, as `shape-rendering: crispEdges` asks for. */
  crisp: boolean;
  /** Turned or stroked text, which is drawn over the shapes as outlines. */
  outlines: string;
  texts: DrawingText[];
}

/**
 * A finished diagram without anything the host would have to look up: every style is an attribute
 * of the shape it applies to, and every line of text is at its place in its own font.
 */
export function drawDiagram(svg: DomElement, width: number, height: number): DrawingLayer[] {
  return new DiagramWriter(width, height).write(svg);
}

/**
 * Where the view box of a diagram is among its pixels. It is seldom as large as the whole pixels
 * around it, and a browser fits the view box into a frame, not those.
 */
export function viewOf(svg: DomElement): [number, number, number, number] {
  const size = svgSize(svg);
  const viewBox = viewBoxOf(svg) ?? { x: 0, y: 0, ...size };
  const { x, y, width, height } = transformBox(viewBoxMatrix(svg, size), viewBox);
  return [x, y, width, height];
}

/** Every further layer is a picture of its own to rasterize. */
const MAX_LAYERS = 6;

const SHAPES = new Set("path rect circle ellipse line polygon polyline image use".split(" "));

const GEOMETRY = (
  "x y width height rx ry cx cy r x1 y1 x2 y2 d points viewBox preserveAspectRatio href " +
  "xlink:href gradientUnits gradientTransform spreadMethod offset fx fy markerWidth markerHeight " +
  "markerUnits refX refY orient clipPathUnits maskUnits maskContentUnits filterUnits " +
  "primitiveUnits patternUnits patternContentUnits patternTransform dx dy stdDeviation in in2 " +
  "result mode operator values type k1 k2 k3 k4 radius pathLength"
).split(" ");

const PAINT = (
  "clip-path clip-rule color display fill fill-opacity fill-rule filter flood-color " +
  "flood-opacity marker-end marker-mid marker-start mask opacity overflow " +
  "paint-order stop-color stop-opacity stroke stroke-dasharray stroke-dashoffset " +
  "stroke-linecap stroke-linejoin stroke-miterlimit stroke-opacity stroke-width visibility"
).split(" ");

/** Geometry that a style can set too. */
const STYLED_GEOMETRY = new Set("x y width height rx ry cx cy r".split(" "));

const escapeAttribute = (value: string) =>
  value.replace(/&/g, "&amp;").replace(/"/g, "&quot;").replace(/</g, "&lt;");

const isSvg = (element: DomElement) => element.namespaceURI === SVG_NAMESPACE;
const isShown = (style: ComputedStyle) => style.get("visibility") === "visible";

class DiagramWriter {
  private readonly layers: DrawingLayer[] = [];
  private readonly definitions: string[] = [];
  /** The groups around the element that is being written, outermost first. */
  private readonly open: { tag: string; name: string }[] = [];
  private layer: DrawingLayer = { svg: "", crisp: false, outlines: "", texts: [] };
  private covered: Box[] = [];
  /** The last shape that mixes its color with what is under it. */
  private lastBlended: DomElement | null = null;

  constructor(
    private readonly width: number,
    private readonly height: number,
  ) {}

  write(svg: DomElement): DrawingLayer[] {
    this.collectDefinitions(svg);
    const shapes = svg.getElementsByTagName("*");
    this.lastBlended = shapes.findLast(isBlended) ?? null;
    this.group(svg, () => this.children(svg));
    this.layers.push(this.layer);
    return this.layers
      .map((layer) => ({
        ...layer,
        svg: this.document(layer.svg),
        outlines: this.document(layer.outlines),
      }))
      .filter((layer) => layer.svg || layer.outlines || layer.texts.length > 0);
  }

  private document(shapes: string): string {
    if (!/<(?!\/?(?:g|svg)\b)/.test(shapes)) return "";
    const size = `width="${this.width}" height="${this.height}"`;
    const definitions = /url\(#|href="#/.test(shapes)
      ? `<defs>${this.definitions.join("")}</defs>`
      : "";
    return (
      `<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" ` +
      `${size}>${definitions}${shapes}</svg>`
    );
  }

  /** Definitions may be inside of a `defs`, or between the shapes that use them. */
  private collectDefinitions(element: DomElement): void {
    for (const child of element.children) {
      if (!isSvg(child)) continue;
      if (child.localName === "defs") this.collectDefinitions(child);
      else if (child.hasAttribute("id") && this.isDefinition(child)) {
        this.definitions.push(this.markup(child, true));
      } else this.collectDefinitions(child);
    }
  }

  private isDefinition(element: DomElement): boolean {
    return UNRENDERED.has(element.localName) || element.parentElement?.localName === "defs";
  }

  /** An element with everything in it, for a definition, which leaves the groups it was in. */
  private markup(element: DomElement, isOutermost = false): string {
    if (element.localName === "style" || !isSvg(element)) return "";
    const id = element.getAttribute("id");
    const name = element.localName;
    const idAttribute = id ? ` id="${escapeAttribute(id)}"` : "";
    const children = element.children.map((child) => this.markup(child)).join("");
    const attributes = this.attributes(element, isOutermost);
    return `<${name}${idAttribute}${attributes}>${children}</${name}>`;
  }

  private attributes(element: DomElement, withInherited = false): string {
    const style = computedStyle(element);
    let text = "";
    const add = (name: string, value: string) => {
      text += ` ${name}="${escapeAttribute(value)}"`;
    };
    for (const name of GEOMETRY) {
      const value = element.getAttribute(name);
      const isStyled = STYLED_GEOMETRY.has(name);
      if (isStyled && (style.own(name) !== null || /[a-z]$/.test(value ?? ""))) {
        add(name, String(attribute(element, name)));
      } else if (value !== null) add(name, value);
    }
    for (const name of PAINT) {
      const value = withInherited && INHERITED.has(name) ? style.get(name) : style.own(name);
      if (value) add(name, paintValue(name, value, style));
    }
    if (isBlended(element)) add("style", `mix-blend-mode:${style.get("mix-blend-mode")}`);
    const matrix = this.matrixOf(element);
    if (matrix) add("transform", matrix);
    return text;
  }

  private matrixOf(element: DomElement): string | null {
    const isNested = element.localName === "svg" && !isOuterSvg(element);
    // The renderer places what a nested viewport or a `use` shows itself.
    if (isNested || element.localName === "use") return element.getAttribute("transform");
    const matrix = localMatrix(element);
    return matrix.join() === "1,0,0,1,0,0" ? null : `matrix(${matrix.join(" ")})`;
  }

  // --- The picture -------------------------------------------------------------------------

  private children(element: DomElement): void {
    for (const child of element.children) {
      if (!isSvg(child) || UNRENDERED.has(child.localName)) continue;
      const style = computedStyle(child);
      if (style.get("display") === "none") continue;
      this.element(child, style);
      if (element.localName === "switch") return;
    }
  }

  private element(element: DomElement, style: ComputedStyle): void {
    if (element === this.lastBlended) this.lastBlended = null;
    if (element.localName === "text") this.text(element);
    else if (element.localName === "foreignObject") this.html(element, style);
    else if (SHAPES.has(element.localName)) this.shape(element);
    else this.group(element, () => this.children(element));
  }

  private group(element: DomElement, write: () => void): void {
    const attributes = this.attributes(element);
    if (attributes === "") {
      write();
      return;
    }
    // The outermost element's own size and view box are in its matrix.
    const name = element.localName === "svg" && !isOuterSvg(element) ? "svg" : "g";
    const tag = `<${name}${attributes}>`;
    this.open.push({ tag, name });
    this.layer.svg += tag;
    write();
    this.layer.svg += `</${name}>`;
    this.open.pop();
  }

  private shape(element: DomElement): void {
    const crisp = computedStyle(element).get("shape-rendering") === "crispEdges";
    if (this.covers(element) || crisp !== this.layer.crisp) this.startLayer(crisp);
    this.layer.svg += `<${element.localName}${this.attributes(element)}/>`;
  }

  private startLayer(crisp = this.layer.crisp): void {
    if (this.layers.length + 1 >= MAX_LAYERS) return;
    const closing = this.open.map(({ name }) => `</${name}>`).toReversed();
    this.layer.svg += closing.join("");
    this.layers.push(this.layer);
    const svg = this.open.map(({ tag }) => tag).join("");
    this.layer = { svg, crisp, outlines: "", texts: [] };
    this.covered = [];
  }

  /** Whether a shape is over text that is drawn after the shapes of this layer. */
  private covers(element: DomElement): boolean {
    if (this.covered.length === 0) return false;
    const style = computedStyle(element);
    const matrix = screenMatrix(element);
    const spread = (style.length("stroke-width") ?? 1) / 2;
    const box = transformBox(matrix, grow(objectBox(element), spread));
    const under = this.covered.filter((text) => overlaps(box, text));
    if (under.length === 0) return false;
    const isFilled = !/^(?:none|transparent)$/.test(style.get("fill"));
    if (isFilled) return true;
    const path = pathOf(element);
    if (!path) return true;
    // A line only covers what it goes through, not its whole box.
    const length = path.totalLength();
    for (let distance = 0; distance <= length; distance += 4) {
      const { x, y } = path.pointAt(distance);
      const point = transformBox(matrix, grow({ x, y, width: 0, height: 0 }, spread));
      if (under.some((text) => overlaps(point, text))) return true;
    }
    return false;
  }

  // --- Text --------------------------------------------------------------------------------

  private text(element: DomElement): void {
    const matrix = screenMatrix(element);
    for (const run of textRuns(element)) {
      if (!isShown(run.style) || run.text.trim() === "") continue;
      if (this.lastBlended) {
        this.textUnderShapes(element, run);
        continue;
      }
      const paint = run.style.get("fill");
      const strokeWidth = run.style.length("stroke-width") ?? 1;
      const hasStroke = run.style.get("stroke") !== "none" && strokeWidth > 0;
      if (hasStroke || paint.startsWith("url(") || !isUpright(matrix)) {
        this.outlinedText(element, run);
        continue;
      }
      if (paint === "none") continue;
      const opacity = Number(run.style.get("fill-opacity") || 1);
      this.addText(element, matrix, runBox(run), { ...run, color: paint, opacity });
    }
  }

  private outlinedText(element: DomElement, run: TextRun): void {
    const matrix = screenMatrix(element);
    this.covered.push(transformBox(matrix, runBox(run)));
    this.layer.outlines += outlinedRun(run, matrix, opacityOf(element));
  }

  /** Text can only mix with a shape over it as one of the shapes. */
  private textUnderShapes(element: DomElement, run: TextRun): void {
    if (this.layer.crisp) this.startLayer(false);
    const opacity = Number(run.style.get("opacity") || 1);
    this.layer.svg += outlinedRun(run, localMatrix(element), opacity);
  }

  private html(element: DomElement, style: ComputedStyle): void {
    if (!isShown(style)) return;
    const layout = foreignLayout(element);
    const corner = translation(attribute(element, "x"), attribute(element, "y"));
    const matrix = multiply(screenMatrix(element), corner);
    const local = `matrix(${multiply(localMatrix(element), corner).join(" ")})`;
    for (const { box, color } of layout.backgrounds) {
      if (this.covered.some((text) => overlaps(transformBox(matrix, box), text))) this.startLayer();
      this.layer.svg += `<rect transform="${local}" ${rectangle(box)} fill="${color}" stroke="none"/>`;
    }
    for (const run of layout.runs) {
      if (!isShown(run.style) || run.text.trim() === "") continue;
      this.decorations(run, local, deviceScale(element));
      const box = { x: run.x, y: run.baseline - run.style.fontSize, width: run.width, height: 0 };
      box.height = run.style.fontSize * 1.25;
      const font = {
        families: run.style.get("font-family"),
        size: run.style.fontSize,
        weight: run.style.fontWeight,
        italic: run.style.get("font-style") !== "normal",
      };
      const color = run.style.get("color");
      this.addText(element, matrix, box, { ...run, font, color, opacity: 1 });
    }
  }

  /** The lines through a text, which leave gaps for its descenders. */
  private decorations(run: HtmlTextRun, matrix: string, scale: number): void {
    const { x, baseline, width, text } = run;
    const size = run.style.fontSize;
    const thickness = Math.max(1 / scale, size / 10);
    for (const { line, color } of decorationsOf(run.style)) {
      const isUnder = line === "underline";
      const gap = Math.max(1, Math.ceil((thickness * scale) / 2)) / scale;
      const drop = isUnder ? gap : -size * 0.3;
      const y = Math.round((baseline + drop) * scale) / scale;
      const ink = isUnder
        ? new SizedFont(run.style, scale).inkBetween(text, drop, drop + thickness)
        : [];
      const add = (left: number, right: number) => {
        if (right <= left) return;
        const box = rectangle({ x: x + left, y, width: right - left, height: thickness });
        this.layer.svg += `<rect transform="${matrix}" ${box} fill="${color}" stroke="none"/>`;
      };
      let from = 0;
      for (const [left, right] of ink.toSorted(([a], [b]) => a - b)) {
        add(from, left - thickness);
        from = Math.max(from, right + thickness);
      }
      add(from, width);
    }
  }

  private addText(
    element: DomElement,
    matrix: Matrix,
    box: Box,
    run: {
      text: string;
      x: number;
      baseline: number;
      width: number;
      font: { families: string; size: number; weight: number; italic: boolean };
      color: string;
      opacity: number;
    },
  ): void {
    const [scale, , , , left, top] = matrix;
    const { families, size, weight, italic } = run.font;
    const area = transformBox(matrix, box);
    const clip = clipOf(element);
    const brightness = brightnessOf(element);
    this.covered.push(area);
    this.layer.texts.push({
      text: run.text,
      x: run.x * scale + left,
      y: run.baseline * scale + top,
      width: run.width * scale,
      size: size * scale,
      families,
      weight,
      italic,
      color: run.color,
      opacity: run.opacity * opacityOf(element),
      ...(brightness === 1 ? null : { brightness }),
      ...(clip && !contains(clip, area)
        ? { clip: [clip.x, clip.y, clip.width, clip.height] }
        : null),
    });
  }
}

const isBlended = (element: DomElement) =>
  isSvg(element) && (computedStyle(element).own("mix-blend-mode") ?? "normal") !== "normal";

/** How much wider font smoothing makes the strokes of the glyphs, which outlines do not get. */
const SMOOTHING = 0.012;

function outlinedRun(run: TextRun, matrix: Matrix, opacity: number): string {
  const { style, font } = run;
  const position = `x="${run.x}" y="${run.baseline}" textLength="${run.width}"`;
  const face =
    `font-family="${escapeAttribute(font.families)}" font-size="${font.size}" ` +
    `font-weight="${font.weight}" font-style="${font.italic ? "italic" : "normal"}"`;
  const fill = style.get("fill");
  const hasStroke = style.get("stroke") !== "none";
  const paint = ["fill", "fill-opacity", "stroke", "stroke-opacity", "paint-order"]
    .map((name) => [name, !hasStroke && name === "stroke" ? fill : style.get(name)])
    .filter(([, value]) => value !== "")
    .map(([name, value]) => `${name}="${escapeAttribute(paintValue(name, value, style))}"`);
  const strokeWidth = hasStroke ? (style.length("stroke-width") ?? 1) : font.size * SMOOTHING;
  const stroke = `stroke-width="${strokeWidth}"`;
  const markup = run.text.replace(/&/g, "&amp;").replace(/</g, "&lt;");
  return (
    `<text xml:space="preserve" transform="matrix(${matrix.join(" ")})" ${position} ${face} ` +
    `${stroke} ${paint.join(" ")} opacity="${opacity}">${markup}</text>`
  );
}

function paintValue(name: string, value: string, style: ComputedStyle): string {
  if (name === "stroke-width" || name === "stroke-dashoffset") {
    return String(style.length(name) ?? value);
  }
  return value.replace(/url\(\s*["']?([^"')]+)["']?\s*\)/g, "url($1)");
}

const rectangle = ({ x, y, width, height }: Box) =>
  `x="${x}" y="${y}" width="${width}" height="${height}"`;

const isUpright = ([a, b, c, d]: Matrix) =>
  a > 0 && Math.abs(b) < 1e-6 && Math.abs(c) < 1e-6 && Math.abs(a - d) < 1e-6;

const grow = ({ x, y, width, height }: Box, by: number): Box => ({
  x: x - by,
  y: y - by,
  width: width + 2 * by,
  height: height + 2 * by,
});

const overlaps = (a: Box, b: Box) =>
  a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height;

const contains = (outer: Box, inner: Box) =>
  inner.x >= outer.x &&
  inner.y >= outer.y &&
  inner.x + inner.width <= outer.x + outer.width &&
  inner.y + inner.height <= outer.y + outer.height;

function opacityOf(element: DomElement): number {
  let opacity = 1;
  for (let node: DomElement | null = element; node && isSvg(node); node = node.parentElement) {
    opacity *= Number(computedStyle(node).get("opacity") || 1);
  }
  return opacity;
}

function brightnessOf(element: DomElement): number {
  let brightness = 1;
  for (let node: DomElement | null = element; node && isSvg(node); node = node.parentElement) {
    const [, amount, unit] =
      /brightness\(\s*([\d.]+)(%?)/.exec(computedStyle(node).get("filter")) ?? [];
    if (amount) brightness *= Number(amount) / (unit ? 100 : 1);
  }
  return brightness;
}

/** The rectangle that the clip paths around some text leave of it. */
function clipOf(element: DomElement): Box | null {
  let clip: Box | null = null;
  for (let node: DomElement | null = element; node && isSvg(node); node = node.parentElement) {
    const id = /url\(\s*["']?#([^"')]+)/.exec(computedStyle(node).get("clip-path"))?.[1];
    const path = id ? node.ownerDocument?.getElementById(id) : null;
    if (!path) continue;
    const box = transformBox(screenMatrix(node), objectBox(path));
    clip = clip ? intersect(clip, box) : box;
  }
  return clip;
}

function intersect(a: Box, b: Box): Box {
  const x = Math.max(a.x, b.x);
  const y = Math.max(a.y, b.y);
  return {
    x,
    y,
    width: Math.max(0, Math.min(a.x + a.width, b.x + b.width) - x),
    height: Math.max(0, Math.min(a.y + a.height, b.y + b.height) - y),
  };
}

/** Lines of the elements around a text go through it too, in the color of their own element. */
function decorationsOf(style: ComputedStyle): { line: string; color: string }[] {
  const decorations: { line: string; color: string }[] = [];
  for (let around: ComputedStyle | null = style; around; around = around.parent) {
    for (const line of around.get("text-decoration-line").split(/\s+/)) {
      if (line !== "underline" && line !== "line-through") continue;
      decorations.push({ line, color: around.get("color") });
    }
    if (around.get("display").startsWith("inline-")) break;
  }
  return decorations;
}
