import { decodeEntities } from "./entities";
import {
  DomElement,
  HTML_NAMESPACE,
  MATHML_NAMESPACE,
  SVG_NAMESPACE,
  XLINK_NAMESPACE,
  type DomNode,
} from "./nodes";
import { RAW_TEXT_ELEMENTS, VOID_ELEMENTS } from "./serializer";

/** The SVG names that are not all in lower case, which is how markup may spell them. */
const SVG_NAMES = new Map(
  (
    "clipPath feBlend feColorMatrix feComponentTransfer feComposite feConvolveMatrix " +
    "feDiffuseLighting feDisplacementMap feDistantLight feDropShadow feFlood feFuncA feFuncB " +
    "feFuncG feFuncR feGaussianBlur feImage feMerge feMergeNode feMorphology feOffset " +
    "fePointLight feSpecularLighting feSpotLight feTile feTurbulence foreignObject " +
    "linearGradient radialGradient textPath attributeName baseFrequency clipPathUnits " +
    "diffuseConstant edgeMode filterUnits gradientTransform gradientUnits kernelMatrix " +
    "lengthAdjust markerHeight markerUnits markerWidth maskContentUnits maskUnits numOctaves " +
    "pathLength patternContentUnits patternTransform patternUnits preserveAspectRatio " +
    "primitiveUnits refX refY specularConstant specularExponent spreadMethod startOffset " +
    "stdDeviation surfaceScale tableValues targetX targetY textLength viewBox"
  )
    .split(" ")
    .map((name) => [name.toLowerCase(), name]),
);

/** What ends an open paragraph. */
const BLOCKS = new Set(
  (
    "address article aside blockquote div dl fieldset figure footer form h1 h2 h3 h4 h5 h6 " +
    "header hr li main nav ol p pre section table ul"
  ).split(" "),
);

const TAG = /^<(\/?)([a-z][^\s/>]*)((?:[^>"']|"[^"]*"|'[^']*')*)>/i;
const ATTRIBUTE = /([^\s=/>"']+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+)))?/g;

/** Reads markup as the content of `context`, as `innerHTML` does. */
export function parseMarkup(markup: string, context: DomElement): DomNode[] {
  return new MarkupParser(markup, context).parse();
}

class MarkupParser {
  private readonly root: DomElement;
  private readonly document;
  private open: DomElement[];
  private position = 0;

  constructor(
    private readonly markup: string,
    context: DomElement,
  ) {
    const document = context.ownerDocument;
    if (!document) throw new Error("The element has no document");
    this.document = document;
    this.root = document.createElementNS(context.namespaceURI, context.localName);
    this.open = [this.root];
  }

  parse(): DomNode[] {
    while (this.position < this.markup.length) {
      if (this.markup[this.position] !== "<" || !this.readMarkup()) this.readText();
    }
    return this.root.childNodes;
  }

  private get current(): DomElement {
    return this.open[this.open.length - 1];
  }

  private readMarkup(): boolean {
    const rest = this.markup.slice(this.position, this.position + 4);
    if (rest === "<!--") {
      const end = this.markup.indexOf("-->", this.position + 4);
      const stop = end < 0 ? this.markup.length : end;
      this.current.appendChild(
        this.document.createComment(this.markup.slice(this.position + 4, stop)),
      );
      this.position = stop + 3;
      return true;
    }
    if (rest[1] === "!" || rest[1] === "?") {
      const end = this.markup.indexOf(">", this.position);
      this.position = end < 0 ? this.markup.length : end + 1;
      return true;
    }
    if (!/^<\/?[a-z]/i.test(rest)) return false;
    const match = TAG.exec(this.markup.slice(this.position));
    if (!match) return false;
    this.position += match[0].length;
    if (match[1]) this.close(match[2]);
    else this.start(match[2], match[3]);
    return true;
  }

  private readText(): void {
    const next = this.markup.indexOf("<", this.position + 1);
    const end = next < 0 ? this.markup.length : next;
    this.addText(decodeEntities(this.markup.slice(this.position, end)));
    this.position = end;
  }

  private addText(text: string): void {
    const last = this.current.lastChild;
    if (last?.nodeType === 3) last.textContent += text;
    else if (text !== "") this.current.appendChild(this.document.createTextNode(text));
  }

  private start(rawName: string, rawAttributes: string): void {
    const lower = rawName.toLowerCase();
    const namespace = this.namespaceFor(lower);
    const localName = namespace === HTML_NAMESPACE ? lower : (SVG_NAMES.get(lower) ?? rawName);
    if (namespace === HTML_NAMESPACE && BLOCKS.has(lower)) this.closeParagraph();
    const element = this.document.createElementNS(namespace, localName);
    const selfClosing = rawAttributes.endsWith("/") && namespace !== HTML_NAMESPACE;
    setAttributes(element, rawAttributes);
    this.current.appendChild(element);
    if (selfClosing) return;
    if (namespace !== HTML_NAMESPACE) {
      this.open.push(element);
    } else if (RAW_TEXT_ELEMENTS.has(lower)) {
      this.readRawText(element);
    } else if (!VOID_ELEMENTS.has(lower)) {
      this.open.push(element);
    }
  }

  private readRawText(element: DomElement): void {
    const pattern = new RegExp(`</${element.localName}\\s*>`, "i");
    const rest = this.markup.slice(this.position);
    const end = pattern.exec(rest);
    element.textContent = end ? rest.slice(0, end.index) : rest;
    this.position += end ? end.index + end[0].length : rest.length;
  }

  private close(rawName: string): void {
    const name = rawName.toLowerCase();
    for (let index = this.open.length - 1; index > 0; index -= 1) {
      if (this.open[index].localName.toLowerCase() !== name) continue;
      this.open.length = index;
      return;
    }
  }

  private closeParagraph(): void {
    for (let index = this.open.length - 1; index > 0; index -= 1) {
      const element = this.open[index];
      if (element.namespaceURI !== HTML_NAMESPACE) return;
      if (element.localName !== "p") continue;
      this.open.length = index;
      return;
    }
  }

  private namespaceFor(name: string): string {
    if (name === "svg") return SVG_NAMESPACE;
    if (name === "math") return MATHML_NAMESPACE;
    const parent = this.current;
    return parent.localName === "foreignObject" ? HTML_NAMESPACE : parent.namespaceURI;
  }
}

function setAttributes(element: DomElement, text: string): void {
  const isHtml = element.namespaceURI === HTML_NAMESPACE;
  for (const [, rawName, double, single, bare] of text.matchAll(ATTRIBUTE)) {
    const lower = rawName.toLowerCase();
    const name = isHtml ? lower : (SVG_NAMES.get(lower) ?? rawName);
    if (element.hasAttribute(name)) continue;
    const value = decodeEntities(double ?? single ?? bare ?? "");
    element.setAttributeNS(name.startsWith("xlink:") ? XLINK_NAMESPACE : null, name, value);
  }
}
