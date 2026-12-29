import { clientBox, objectBox, pathOf, runsIn, screenMatrix, svgSize, viewBoxOf } from "./geometry";
import type { Box, Matrix } from "./matrix";
import { DomElement, elementClasses, SVG_NAMESPACE, type DomDocumentFragment } from "./nodes";

/** `DOMRect`. */
class Rect {
  constructor(
    readonly x: number,
    readonly y: number,
    readonly width: number,
    readonly height: number,
  ) {}
  static of({ x, y, width, height }: Box): Rect {
    return new Rect(x, y, width, height);
  }
  get left(): number {
    return this.x;
  }
  get top(): number {
    return this.y;
  }
  get right(): number {
    return this.x + this.width;
  }
  get bottom(): number {
    return this.y + this.height;
  }
}

class SvgMatrix {
  constructor(private readonly values: Matrix) {}
  get a(): number {
    return this.values[0];
  }
  get b(): number {
    return this.values[1];
  }
  get c(): number {
    return this.values[2];
  }
  get d(): number {
    return this.values[3];
  }
  get e(): number {
    return this.values[4];
  }
  get f(): number {
    return this.values[5];
  }
}

export class SvgElement extends DomElement {
  get ownerSVGElement(): DomElement | null {
    return this.parentElement?.closest("svg") ?? null;
  }
  getBoundingClientRect(): Rect {
    return Rect.of(clientBox(this));
  }
  getBBox(): Rect {
    return Rect.of(objectBox(this));
  }
  getScreenCTM(): SvgMatrix {
    return new SvgMatrix(screenMatrix(this));
  }
  getCTM(): SvgMatrix {
    return this.getScreenCTM();
  }
}

export class SvgRootElement extends SvgElement {
  get viewBox(): { baseVal: Box } {
    return { baseVal: viewBoxOf(this) ?? { x: 0, y: 0, width: 0, height: 0 } };
  }
  get width(): { baseVal: { value: number } } {
    return { baseVal: { value: svgSize(this).width } };
  }
  get height(): { baseVal: { value: number } } {
    return { baseVal: { value: svgSize(this).height } };
  }
}

export class SvgTextElement extends SvgElement {
  getComputedTextLength(): number {
    return runsIn(this).reduce((sum, run) => sum + run.width, 0);
  }
  getNumberOfChars(): number {
    return runsIn(this).reduce((sum, run) => sum + run.text.length, 0);
  }
}

export class SvgGeometryElement extends SvgElement {
  getTotalLength(): number {
    return pathOf(this)?.totalLength() ?? 0;
  }
  getPointAtLength(distance: number): { x: number; y: number } {
    return pathOf(this)?.pointAt(distance) ?? { x: 0, y: 0 };
  }
}

export class HtmlElement extends DomElement {
  get className(): string {
    return this.getAttribute("class") ?? "";
  }
  set className(value: string) {
    this.setAttribute("class", value);
  }
  getBoundingClientRect(): Rect {
    return Rect.of(clientBox(this));
  }
  get offsetWidth(): number {
    return Math.round(clientBox(this).width);
  }
  get offsetHeight(): number {
    return Math.round(clientBox(this).height);
  }
  get clientWidth(): number {
    return this.offsetWidth;
  }
  get clientHeight(): number {
    return this.offsetHeight;
  }
  get scrollWidth(): number {
    return this.offsetWidth;
  }
  get scrollHeight(): number {
    return this.offsetHeight;
  }
  get innerText(): string {
    return this.textContent ?? "";
  }
  set innerText(value: string) {
    this.textContent = value;
  }
}

/** Cytoscape opens a canvas even when only its layout is asked for. Nothing is drawn on it. */
export class HtmlCanvasElement extends HtmlElement {
  width = 300;
  height = 150;

  getContext(): object {
    return new Proxy<Record<string | symbol, unknown>>(
      { canvas: this, font: "10px sans-serif" },
      {
        get: (target, name) => {
          if (name in target) return target[name];
          if (name === "measureText") return () => ({ width: 0 });
          return () => undefined;
        },
      },
    );
  }
}

/** Its markup is read into `content`, which DOMPurify walks. */
export class HtmlTemplateElement extends HtmlElement {
  readonly content: DomDocumentFragment = this.document().createDocumentFragment();
}

const SVG_CLASSES: Record<string, typeof SvgElement | undefined> = {
  svg: SvgRootElement,
  text: SvgTextElement,
  tspan: SvgTextElement,
  path: SvgGeometryElement,
  line: SvgGeometryElement,
  polygon: SvgGeometryElement,
  polyline: SvgGeometryElement,
  rect: SvgGeometryElement,
  circle: SvgGeometryElement,
  ellipse: SvgGeometryElement,
};

elementClasses.choose = (namespaceURI, localName) => {
  if (namespaceURI === SVG_NAMESPACE) return SVG_CLASSES[localName] ?? SvgElement;
  if (localName === "canvas") return HtmlCanvasElement;
  return localName === "template" ? HtmlTemplateElement : HtmlElement;
};
