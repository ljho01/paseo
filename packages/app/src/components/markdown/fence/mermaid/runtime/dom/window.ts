import { ComputedStyle, computedStyle } from "./computed-style";
import {
  HtmlCanvasElement,
  HtmlElement,
  HtmlTemplateElement,
  SvgElement,
  SvgRootElement,
} from "./elements";
import {
  createHtmlDocument,
  DomComment,
  DomDocument,
  DomDocumentFragment,
  DomElement,
  DomNode,
  DomText,
} from "./nodes";
import { parseMarkup } from "./markup-parser";
import { serializeNode } from "./serializer";

class DomParser {
  parseFromString(markup: string): DomDocument {
    const parsed = createHtmlDocument();
    parsed.body!.append(...parseMarkup(markup, parsed.body!));
    return parsed;
  }
}

class DomXmlSerializer {
  serializeToString(node: DomNode): string {
    return serializeNode(node);
  }
}

const NODE_FILTER = {
  FILTER_ACCEPT: 1,
  FILTER_REJECT: 2,
  FILTER_SKIP: 3,
  SHOW_ALL: 0xffffffff,
  SHOW_ELEMENT: 1,
  SHOW_TEXT: 4,
  SHOW_CDATA_SECTION: 8,
  SHOW_PROCESSING_INSTRUCTION: 64,
  SHOW_COMMENT: 128,
};

/** Mermaid writes the classes of a diagram through one of these, and reads its text back. */
class CssStyleSheet {
  readonly cssRules: { cssText: string }[] = [];

  insertRule(cssText: string, index = 0): number {
    this.cssRules.splice(index, 0, { cssText });
    return index;
  }
}

/** Never told of anything, because nothing here changes size by itself. */
class IdleObserver {
  observe(): void {}
  unobserve(): void {}
  disconnect(): void {}
}

/** Makes the global object a window with an empty page. */
export function installWindow(document: DomDocument): void {
  document.defaultView = globalThis;
  Object.assign(globalThis, {
    window: globalThis,
    self: globalThis,
    parent: globalThis,
    document,
    Node: DomNode,
    Element: DomElement,
    HTMLElement: HtmlElement,
    HTMLCanvasElement: HtmlCanvasElement,
    HTMLTemplateElement: HtmlTemplateElement,
    HTMLFormElement: class extends HtmlElement {},
    SVGElement: SvgElement,
    SVGSVGElement: SvgRootElement,
    Text: DomText,
    Comment: DomComment,
    Document: DomDocument,
    DocumentFragment: DomDocumentFragment,
    // What `attributes` is.
    NamedNodeMap: Array,
    NodeFilter: NODE_FILTER,
    CSSStyleDeclaration: ComputedStyle,
    CSSStyleSheet: CssStyleSheet,
    DOMParser: DomParser,
    XMLSerializer: DomXmlSerializer,
    MutationObserver: IdleObserver,
    ResizeObserver: IdleObserver,
    getComputedStyle: computedStyle,
    addEventListener: () => {},
    removeEventListener: () => {},
    location: { href: "about:blank", protocol: "about:", host: "", pathname: "blank", search: "" },
  });
}
