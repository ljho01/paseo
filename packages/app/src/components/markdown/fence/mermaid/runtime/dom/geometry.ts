import { computedStyle } from "./computed-style";
import { textHost } from "./fonts";
import { layoutHtml, type HtmlLayout } from "./html-layout";
import { parseLength } from "./lengths";
import {
  IDENTITY,
  multiply,
  parseTransform,
  scaleOf,
  transformBox,
  translation,
  uniteBoxes,
  type Box,
  type Matrix,
} from "./matrix";
import { DomElement, HTML_NAMESPACE, mutations, SVG_NAMESPACE } from "./nodes";
import { PathGeometry } from "./path-geometry";
import { layoutText, runBox, type TextRun } from "./svg-text";

/** Elements that are only drawn where something refers to them. */
export const UNRENDERED = new Set(
  (
    "defs marker symbol clipPath mask pattern linearGradient radialGradient filter style script " +
    "title desc metadata"
  ).split(" "),
);

const isSvg = (element: DomElement) => element.namespaceURI === SVG_NAMESPACE;
export const isOuterSvg = (element: DomElement) =>
  element.localName === "svg" && element.parentElement?.namespaceURI !== SVG_NAMESPACE;

let cached = {
  mutation: -1,
  layouts: new Map<DomElement, HtmlLayout>(),
  matrices: new Map<DomElement, Matrix>(),
  boxes: new Map<DomElement, Box | null>(),
};

function derived(): typeof cached {
  if (cached.mutation !== mutations.count) {
    cached = {
      mutation: mutations.count,
      layouts: new Map(),
      matrices: new Map(),
      boxes: new Map(),
    };
  }
  return cached;
}

// --- Sizes -----------------------------------------------------------------------------------

interface Size {
  width: number;
  height: number;
}

/** The size that percentages in an SVG element are of. */
export function viewportOf(element: DomElement): Size {
  const svg = element.parentElement?.closest("svg");
  return svg ? contentSize(svg) : containerSize(element);
}

function contentSize(svg: DomElement): Size {
  return viewBoxOf(svg) ?? svgSize(svg);
}

export function viewBoxOf(element: DomElement): Box | null {
  const values = element
    .getAttribute("viewBox")
    ?.trim()
    .split(/[\s,]+/)
    .map(Number);
  if (values?.length !== 4 || values.some(Number.isNaN)) return null;
  const [x, y, width, height] = values;
  return width > 0 && height > 0 ? { x, y, width, height } : null;
}

/** The box an `svg` element draws in, before its own `viewBox`. */
export function svgSize(svg: DomElement): Size {
  const around = isOuterSvg(svg) ? containerSize(svg) : viewportOf(svg);
  const style = computedStyle(svg);
  const size = (name: "width" | "height") => {
    const value = style.own(name) ?? svg.getAttribute(name) ?? "auto";
    return parseLength(value, style.fontSize, around[name]);
  };
  const limited = (value: number, name: "width" | "height") =>
    Math.min(value, style.length(`max-${name}`, around[name]) ?? Infinity);
  const width = limited(size("width") ?? around.width, "width");
  const viewBox = viewBoxOf(svg);
  const natural = viewBox ? (width * viewBox.height) / viewBox.width : around.height;
  return { width, height: limited(size("height") ?? natural, "height") };
}

function containerSize(element: DomElement): Size {
  const parent = element.parentElement;
  const box = parent && parent.namespaceURI === HTML_NAMESPACE ? htmlBox(parent) : null;
  return { width: box?.width ?? 300, height: box?.height ?? 150 };
}

// --- Transforms ------------------------------------------------------------------------------

/** From the coordinates of an element's content to those of its parent's content. */
export function localMatrix(element: DomElement): Matrix {
  let matrix = ownTransform(element);
  if (element.localName === "svg") {
    if (!isOuterSvg(element)) {
      matrix = multiply(matrix, translation(attribute(element, "x"), attribute(element, "y")));
    }
    matrix = multiply(matrix, viewBoxMatrix(element, svgSize(element)));
  } else if (element.localName === "use") {
    matrix = multiply(matrix, translation(attribute(element, "x"), attribute(element, "y")));
  }
  return matrix;
}

function ownTransform(element: DomElement): Matrix {
  const style = computedStyle(element);
  const text = style.own("transform") ?? element.getAttribute("transform");
  if (!text || text === "none") return IDENTITY;
  const matrix = parseTransform(text);
  const origin = style.get("transform-origin");
  if (origin === "") return matrix;
  const { width, height } = viewportOf(element);
  const [x = "0", y = "0"] = origin.split(/\s+/);
  const left = parseLength(x, style.fontSize, width) ?? 0;
  const top = parseLength(y, style.fontSize, height) ?? 0;
  return multiply(multiply(translation(left, top), matrix), translation(-left, -top));
}

export function viewBoxMatrix(element: DomElement, { width, height }: Size): Matrix {
  const viewBox = viewBoxOf(element);
  if (!viewBox) return IDENTITY;
  const fit = (element.getAttribute("preserveAspectRatio") ?? "xMidYMid meet").trim();
  let scaleX = width / viewBox.width;
  let scaleY = height / viewBox.height;
  const isNone = fit.startsWith("none");
  if (!isNone) {
    scaleX = fit.endsWith("slice") ? Math.max(scaleX, scaleY) : Math.min(scaleX, scaleY);
    scaleY = scaleX;
  }
  const share = (axis: string) => {
    if (isNone || fit.includes(`${axis}Min`)) return 0;
    return fit.includes(`${axis}Max`) ? 1 : 0.5;
  };
  const left = (width - viewBox.width * scaleX) * share("x");
  const top = (height - viewBox.height * scaleY) * share("Y");
  return [scaleX, 0, 0, scaleY, left - viewBox.x * scaleX, top - viewBox.y * scaleY];
}

/** From the coordinates of an element's content to CSS pixels of its outermost `svg`. */
export function screenMatrix(element: DomElement): Matrix {
  const { matrices } = derived();
  let matrix = matrices.get(element);
  if (!matrix) {
    const parent = element.parentElement;
    const isInside = parent && isSvg(parent) && !isOuterSvg(element);
    const outer = isInside ? screenMatrix(parent) : IDENTITY;
    matrix = multiply(outer, localMatrix(element));
    matrices.set(element, matrix);
  }
  return matrix;
}

// --- Text and HTML ---------------------------------------------------------------------------

export const deviceScale = (element: DomElement) =>
  scaleOf(screenMatrix(element)) * textHost().pixelRatio || textHost().pixelRatio;

export function textRuns(element: DomElement): TextRun[] {
  const root = element.closest("text");
  return root ? layoutText(root, deviceScale(root), viewportOf(root)) : [];
}

/** The runs of a text element, or of one of its spans. */
export const runsIn = (element: DomElement) =>
  textRuns(element).filter((run) => element.contains(run.element));

/** The layout of the HTML in a `foreignObject`. */
export function foreignLayout(element: DomElement): HtmlLayout {
  const { layouts } = derived();
  let layout = layouts.get(element);
  if (!layout) {
    const { width, height } = shapeSize(element);
    layout = layoutHtml(element, { width, height }, deviceScale(element));
    layouts.set(element, layout);
  }
  return layout;
}

let page: Size = { width: 0, height: 0 };

/** Sizes the page, which the body fills. */
export function setPageSize(width: number, height: number): void {
  page = { width, height };
  mutations.count += 1;
}

/** The border box of an HTML element, relative to the page or to its `foreignObject`. */
function htmlBox(element: DomElement): Box | null {
  const root = layoutRoot(element);
  if (element === root) return { x: 0, y: 0, ...page };
  const { layouts } = derived();
  let layout = layouts.get(root);
  if (!layout) {
    layout = isSvg(root) ? foreignLayout(root) : layoutHtml(root, page, textHost().pixelRatio);
    layouts.set(root, layout);
  }
  return uniteBoxes(
    layout.boxes.filter((entry) => entry.element === element).map(({ box }) => box),
  );
}

function layoutRoot(element: DomElement): DomElement {
  let root = element;
  while (!isSvg(root) && root.localName !== "body" && root.parentElement) root = root.parentElement;
  return root;
}

// --- Boxes -----------------------------------------------------------------------------------

const EMPTY: Box = { x: 0, y: 0, width: 0, height: 0 };

/** `getBBox`: what the element's geometry covers, in its own coordinates. */
export function objectBox(element: DomElement): Box {
  return boxOf(element) ?? EMPTY;
}

function boxOf(element: DomElement): Box | null {
  const { boxes } = derived();
  let box = boxes.get(element);
  if (box === undefined) {
    box = computeBox(element);
    boxes.set(element, box);
  }
  return box;
}

function computeBox(element: DomElement): Box | null {
  if (computedStyle(element).get("display") === "none") return null;
  switch (element.localName) {
    case "text":
    case "tspan":
    case "textPath":
      return uniteBoxes(runsIn(element).map(runBox));
    case "foreignObject":
      return rectangle(element);
    case "use": {
      const target = referenced(element);
      const box = target ? boxOf(target) : null;
      return box && target ? transformBox(ownTransform(target), box) : null;
    }
    default:
      return SHAPES[element.localName]?.(element) ?? containerBox(element);
  }
}

function containerBox(element: DomElement): Box | null {
  const boxes: Box[] = [];
  for (const child of element.children) {
    if (!isSvg(child) || UNRENDERED.has(child.localName)) continue;
    const box = boxOf(child);
    if (!box) continue;
    boxes.push(transformBox(localMatrix(child), box));
    if (element.localName === "switch") break;
  }
  return uniteBoxes(boxes);
}

export function referenced(element: DomElement): DomElement | null {
  const href = element.getAttribute("href") ?? element.getAttribute("xlink:href") ?? "";
  return href.startsWith("#")
    ? (element.ownerDocument?.getElementById(href.slice(1)) ?? null)
    : null;
}

/** A number of the element's geometry, which a style can set too. */
export function attribute(element: DomElement, name: string): number {
  const style = computedStyle(element);
  const value = style.own(name) ?? element.getAttribute(name);
  if (!value) return 0;
  const { width, height } = value.includes("%") ? viewportOf(element) : EMPTY;
  const wholes: Record<string, number> = {
    x: width,
    x1: width,
    x2: width,
    cx: width,
    rx: width,
    width,
    r: Math.sqrt((width * width + height * height) / 2),
  };
  return parseLength(value, style.fontSize, wholes[name] ?? height) ?? 0;
}

const shapeSize = (element: DomElement): Size => ({
  width: attribute(element, "width"),
  height: attribute(element, "height"),
});

const around = (cx: number, cy: number, rx: number, ry: number): Box | null =>
  rx > 0 && ry > 0 ? { x: cx - rx, y: cy - ry, width: 2 * rx, height: 2 * ry } : null;

function rectangle(element: DomElement): Box | null {
  const { width, height } = shapeSize(element);
  if (!(width > 0) || !(height > 0)) return null;
  return { x: attribute(element, "x"), y: attribute(element, "y"), width, height };
}

const SHAPES: Record<string, ((element: DomElement) => Box | null) | undefined> = {
  rect: rectangle,
  image: rectangle,
  circle: (element) => {
    const radius = attribute(element, "r");
    return around(attribute(element, "cx"), attribute(element, "cy"), radius, radius);
  },
  ellipse: (element) =>
    around(
      attribute(element, "cx"),
      attribute(element, "cy"),
      attribute(element, "rx"),
      attribute(element, "ry"),
    ),
  line: (element) => pathOf(element)?.bounds() ?? null,
  path: (element) => pathOf(element)?.bounds() ?? null,
  polygon: (element) => pathOf(element)?.bounds() ?? null,
  polyline: (element) => pathOf(element)?.bounds() ?? null,
};

/** The outline of a shape as a path. */
export function pathOf(element: DomElement): PathGeometry | null {
  const value = (name: string) => attribute(element, name);
  switch (element.localName) {
    case "path":
      return new PathGeometry(element.getAttribute("d") ?? "");
    case "line":
      return new PathGeometry(`M${value("x1")} ${value("y1")}L${value("x2")} ${value("y2")}`);
    case "polygon":
    case "polyline": {
      const points = element
        .getAttribute("points")
        ?.match(/[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?/gi);
      if (!points || points.length < 4) return null;
      const close = element.localName === "polygon" ? "Z" : "";
      return new PathGeometry(`M${points.slice(0, points.length & ~1).join(" ")}${close}`);
    }
    case "rect": {
      const { x, y, width, height } = rectangle(element) ?? EMPTY;
      return new PathGeometry(`M${x} ${y}h${width}v${height}h${-width}Z`);
    }
    case "circle":
    case "ellipse": {
      const { x, y, width, height } = objectBox(element);
      const [rx, ry] = [width / 2, height / 2];
      const arc = `a${rx} ${ry} 0 0 1`;
      return new PathGeometry(`M${x + width} ${y + ry}${arc}${-width} 0${arc}${width} 0Z`);
    }
    default:
      return null;
  }
}

/** `getBoundingClientRect`, relative to the outermost `svg` or to the page. */
export function clientBox(element: DomElement): Box {
  if (isSvg(element)) {
    if (isOuterSvg(element)) return { x: 0, y: 0, ...svgSize(element) };
    return transformBox(screenMatrix(textRoot(element)), objectBox(element));
  }
  const box = htmlBox(element) ?? EMPTY;
  const foreign = layoutRoot(element);
  if (!isSvg(foreign)) return box;
  const corner = translation(attribute(foreign, "x"), attribute(foreign, "y"));
  return transformBox(multiply(screenMatrix(foreign), corner), box);
}

/** A span has the coordinates of its text element. */
const textRoot = (element: DomElement) => element.closest("text") ?? element;
