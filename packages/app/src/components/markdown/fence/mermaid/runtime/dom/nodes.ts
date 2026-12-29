// The part of the DOM that Mermaid, d3, dagre, cytoscape and DOMPurify use, for a JavaScript
// engine without a browser. Nodes are linked lists, because Mermaid mostly appends and measures.
import { parseMarkup } from "./markup-parser";
import { compileSelector, matchesSelector, type CompiledSelector } from "./selectors";
import { serializeChildren, serializeNode } from "./serializer";
import { InlineStyle } from "./inline-style";

export const HTML_NAMESPACE = "http://www.w3.org/1999/xhtml";
export const SVG_NAMESPACE = "http://www.w3.org/2000/svg";
export const MATHML_NAMESPACE = "http://www.w3.org/1998/Math/MathML";
export const XLINK_NAMESPACE = "http://www.w3.org/1999/xlink";

const ELEMENT_NODE = 1;
const TEXT_NODE = 3;
const COMMENT_NODE = 8;
const DOCUMENT_NODE = 9;
const FRAGMENT_NODE = 11;

/** Counts changes to any tree. Whatever is derived from a tree is valid for one value of it. */
export const mutations = { count: 0 };

export abstract class DomNode {
  static readonly ELEMENT_NODE = ELEMENT_NODE;
  static readonly TEXT_NODE = TEXT_NODE;
  static readonly COMMENT_NODE = COMMENT_NODE;
  static readonly DOCUMENT_NODE = DOCUMENT_NODE;
  static readonly DOCUMENT_FRAGMENT_NODE = FRAGMENT_NODE;

  // DOMPurify reads these two through the getters of the class itself.
  private readonly type: number;
  private readonly name: string;
  private readonly owner: DomDocument | null;
  private parent: DomNode | null = null;
  private first: DomNode | null = null;
  private last: DomNode | null = null;
  private previous: DomNode | null = null;
  private next: DomNode | null = null;

  constructor(type: number, name: string, ownerDocument: DomDocument | null) {
    this.type = type;
    this.name = name;
    this.owner = ownerDocument;
  }

  get nodeType(): number {
    return this.type;
  }
  get nodeName(): string {
    return this.name;
  }
  get ownerDocument(): DomDocument | null {
    return this.owner;
  }
  get parentNode(): DomNode | null {
    return this.parent;
  }
  get parentElement(): DomElement | null {
    return this.parent instanceof DomElement ? this.parent : null;
  }
  get firstChild(): DomNode | null {
    return this.first;
  }
  get lastChild(): DomNode | null {
    return this.last;
  }
  get previousSibling(): DomNode | null {
    return this.previous;
  }
  get nextSibling(): DomNode | null {
    return this.next;
  }
  get childNodes(): DomNode[] {
    const nodes: DomNode[] = [];
    for (let child = this.first; child; child = child.next) nodes.push(child);
    return nodes;
  }
  get children(): DomElement[] {
    return this.childNodes.filter((node) => node instanceof DomElement);
  }
  get childElementCount(): number {
    return this.children.length;
  }
  get firstElementChild(): DomElement | null {
    return this.children[0] ?? null;
  }
  get lastElementChild(): DomElement | null {
    return this.children.at(-1) ?? null;
  }
  get isConnected(): boolean {
    return this.getRootNode() instanceof DomDocument;
  }
  get nodeValue(): string | null {
    return null;
  }
  get textContent(): string | null {
    let text = "";
    for (let child = this.first; child; child = child.next) {
      if (child.nodeType !== COMMENT_NODE) text += child.textContent ?? "";
    }
    return text;
  }
  set textContent(value: string | null) {
    this.removeChildren();
    const text = value === null || value === undefined ? "" : String(value);
    if (text !== "") this.appendChild(new DomText(text, this.document()));
  }

  hasChildNodes(): boolean {
    return this.first !== null;
  }

  getRootNode(): DomNode {
    let root: DomNode | null = this.parent;
    while (root?.parent) root = root.parent;
    return root ?? this;
  }

  contains(node: DomNode | null): boolean {
    for (let current = node; current; current = current.parent) {
      if (current === this) return true;
    }
    return false;
  }

  /** Only the bits of the answer that d3 reads: precedes and follows. */
  compareDocumentPosition(other: DomNode): number {
    if (other === this) return 0;
    if (this.contains(other)) return 20;
    if (other.contains(this)) return 10;
    const path = ancestors(this);
    for (let node: DomNode = other; node.parent; node = node.parent) {
      const mine = path.find((candidate) => candidate.parent === node.parent);
      if (!mine) continue;
      for (let sibling = mine.next; sibling; sibling = sibling.next) {
        if (sibling === node) return 4;
      }
      return 2;
    }
    return 1;
  }

  appendChild<T extends DomNode>(node: T): T {
    return this.insertBefore(node, null);
  }

  insertBefore<T extends DomNode>(node: T, reference: DomNode | null): T {
    if (node.nodeType === FRAGMENT_NODE) {
      for (const child of node.childNodes) this.insertBefore(child, reference);
      return node;
    }
    if (reference === node) return node;
    if (node.contains(this)) throw new Error("A node cannot contain itself");
    if (reference && reference.parent !== this) throw new Error("The reference is not a child");
    node.detach();
    mutations.count += 1;
    node.parent = this;
    node.next = reference;
    node.previous = reference ? reference.previous : this.last;
    if (node.previous) node.previous.next = node;
    else this.first = node;
    if (reference) reference.previous = node;
    else this.last = node;
    return node;
  }

  removeChild<T extends DomNode>(node: T): T {
    if (node.parent !== this) throw new Error("The node to remove is not a child");
    node.detach();
    return node;
  }

  replaceChild<T extends DomNode>(node: DomNode, replaced: T): T {
    const reference = replaced.next === node ? node.next : replaced.next;
    this.removeChild(replaced);
    this.insertBefore(node, reference);
    return replaced;
  }

  append(...nodes: (DomNode | string)[]): void {
    for (const node of nodes) this.appendChild(this.toNode(node));
  }
  prepend(...nodes: (DomNode | string)[]): void {
    const reference = this.first;
    for (const node of nodes) this.insertBefore(this.toNode(node), reference);
  }
  before(...nodes: (DomNode | string)[]): void {
    for (const node of nodes) this.parent?.insertBefore(this.toNode(node), this);
  }
  after(...nodes: (DomNode | string)[]): void {
    const reference = this.next;
    for (const node of nodes) this.parent?.insertBefore(this.toNode(node), reference);
  }
  replaceWith(...nodes: (DomNode | string)[]): void {
    this.before(...nodes);
    this.remove();
  }
  replaceChildren(...nodes: (DomNode | string)[]): void {
    this.removeChildren();
    this.append(...nodes);
  }
  remove(): void {
    this.detach();
  }
  normalize(): void {}

  cloneNode(deep = false): DomNode {
    const clone = this.cloneShallow(this.document());
    if (deep) {
      for (let child = this.first; child; child = child.next)
        clone.appendChild(child.cloneNode(true));
    }
    return clone;
  }

  protected abstract cloneShallow(document: DomDocument): DomNode;

  querySelector(selector: string): DomElement | null {
    const compiled = compileSelector(selector);
    return this.descend((element) => matchesSelector(element, compiled), true)[0] ?? null;
  }
  querySelectorAll(selector: string): DomElement[] {
    const compiled = compileSelector(selector);
    return this.descend((element) => matchesSelector(element, compiled), false);
  }
  getElementsByTagName(name: string): DomElement[] {
    const wanted = name.toLowerCase();
    return this.descend(
      (element) => wanted === "*" || element.localName.toLowerCase() === wanted,
      false,
    );
  }
  getElementsByTagNameNS(_namespace: string | null, name: string): DomElement[] {
    return this.getElementsByTagName(name);
  }
  getElementsByClassName(names: string): DomElement[] {
    const wanted = names.split(/\s+/).filter(Boolean);
    return this.descend((element) => wanted.every((name) => element.hasClass(name)), false);
  }

  /** A browser's nodes have no properties of their own. Mermaid logs objects that hold some. */
  toJSON(): object {
    return {};
  }

  addEventListener(): void {}
  removeEventListener(): void {}
  dispatchEvent(): boolean {
    return true;
  }

  /** The elements below this one that pass, in document order. */
  protected descend(accepts: (element: DomElement) => boolean, first: boolean): DomElement[] {
    const found: DomElement[] = [];
    let node: DomNode | null = this.first;
    while (node) {
      if (node instanceof DomElement && accepts(node)) {
        found.push(node);
        if (first) return found;
      }
      node = nextInTree(node, this);
    }
    return found;
  }

  protected document(): DomDocument {
    if (this instanceof DomDocument) return this;
    if (!this.owner) throw new Error("The node has no document");
    return this.owner;
  }

  protected removeChildren(): void {
    while (this.first) this.first.detach();
  }

  private detach(): void {
    if (!this.parent) return;
    mutations.count += 1;
    if (this.previous) this.previous.next = this.next;
    else this.parent.first = this.next;
    if (this.next) this.next.previous = this.previous;
    else this.parent.last = this.previous;
    this.parent = null;
    this.previous = null;
    this.next = null;
  }

  private toNode(node: DomNode | string): DomNode {
    return typeof node === "string" ? new DomText(node, this.document()) : node;
  }
}

function ancestors(node: DomNode): DomNode[] {
  const path: DomNode[] = [];
  for (let current: DomNode | null = node; current; current = current.parentNode)
    path.push(current);
  return path;
}

/** The node after `node` in document order, inside `root`. */
export function nextInTree(node: DomNode, root: DomNode): DomNode | null {
  if (node.firstChild) return node.firstChild;
  let current: DomNode | null = node;
  while (current && current !== root) {
    if (current.nextSibling) return current.nextSibling;
    current = current.parentNode;
  }
  return null;
}

abstract class DomCharacterData extends DomNode {
  private text: string;

  constructor(type: number, name: string, data: string, ownerDocument: DomDocument | null) {
    super(type, name, ownerDocument);
    this.text = String(data);
  }

  get data(): string {
    return this.text;
  }
  set data(value: string) {
    mutations.count += 1;
    this.text = String(value);
  }
  get nodeValue(): string {
    return this.text;
  }
  set nodeValue(value: string) {
    this.data = value;
  }
  get textContent(): string {
    return this.text;
  }
  set textContent(value: string | null) {
    this.data = value ?? "";
  }
}

export class DomText extends DomCharacterData {
  constructor(data: string, ownerDocument: DomDocument | null) {
    super(TEXT_NODE, "#text", data, ownerDocument);
  }
  protected cloneShallow(document: DomDocument): DomNode {
    return new DomText(this.data, document);
  }
}

export class DomComment extends DomCharacterData {
  constructor(data: string, ownerDocument: DomDocument | null) {
    super(COMMENT_NODE, "#comment", data, ownerDocument);
  }
  protected cloneShallow(document: DomDocument): DomNode {
    return new DomComment(this.data, document);
  }
}

export class DomDocumentFragment extends DomNode {
  constructor(ownerDocument: DomDocument | null) {
    super(FRAGMENT_NODE, "#document-fragment", ownerDocument);
  }
  protected cloneShallow(document: DomDocument): DomNode {
    return new DomDocumentFragment(document);
  }
}

export interface DomAttribute {
  readonly name: string;
  readonly localName: string;
  readonly namespaceURI: string | null;
  value: string;
}

export class DomElement extends DomNode {
  readonly localName: string;
  readonly namespaceURI: string;
  private readonly values = new Map<string, DomAttribute>();
  private classes: Set<string> | null = null;
  private inline: InlineStyle | null = null;

  constructor(localName: string, namespaceURI: string, ownerDocument: DomDocument | null) {
    const name = namespaceURI === HTML_NAMESPACE ? localName.toUpperCase() : localName;
    super(ELEMENT_NODE, name, ownerDocument);
    this.localName = localName;
    this.namespaceURI = namespaceURI;
  }

  get tagName(): string {
    return this.nodeName;
  }
  get prefix(): null {
    return null;
  }
  get shadowRoot(): null {
    return null;
  }
  get attributes(): DomAttribute[] {
    return [...this.values.values()];
  }
  get id(): string {
    return this.getAttribute("id") ?? "";
  }
  set id(value: string) {
    this.setAttribute("id", value);
  }
  get classList(): DomClassList {
    return new DomClassList(this);
  }
  get style(): InlineStyle {
    this.inline ??= new InlineStyle(this);
    return this.inline;
  }
  set style(text: string | InlineStyle) {
    this.setAttribute("style", String(text));
  }
  get dataset(): Record<string, string> {
    const data: Record<string, string> = {};
    for (const { name, value } of this.values.values()) {
      if (!name.startsWith("data-")) continue;
      data[name.slice(5).replace(/-([a-z])/g, (_, letter: string) => letter.toUpperCase())] = value;
    }
    return data;
  }
  get innerHTML(): string {
    return serializeChildren(this);
  }
  set innerHTML(markup: string) {
    this.removeChildren();
    for (const node of parseMarkup(String(markup), this)) this.appendChild(node);
  }
  get outerHTML(): string {
    return serializeNode(this);
  }
  get nextElementSibling(): DomElement | null {
    let node = this.nextSibling;
    while (node && !(node instanceof DomElement)) node = node.nextSibling;
    return node;
  }
  get previousElementSibling(): DomElement | null {
    let node = this.previousSibling;
    while (node && !(node instanceof DomElement)) node = node.previousSibling;
    return node;
  }

  hasClass(name: string): boolean {
    this.classes ??= new Set((this.getAttribute("class") ?? "").split(/\s+/).filter(Boolean));
    return this.classes.has(name);
  }

  classNames(): string[] {
    this.hasClass("");
    return [...(this.classes ?? [])];
  }

  getAttribute(name: string): string | null {
    return this.values.get(this.attributeName(name))?.value ?? null;
  }
  getAttributeNS(namespace: string | null, name: string): string | null {
    for (const attribute of this.values.values()) {
      if (attribute.localName === name && attribute.namespaceURI === (namespace || null)) {
        return attribute.value;
      }
    }
    return null;
  }
  getAttributeNode(name: string): DomAttribute | null {
    return this.values.get(this.attributeName(name)) ?? null;
  }
  getAttributeNames(): string[] {
    return [...this.values.keys()];
  }
  hasAttribute(name: string): boolean {
    return this.values.has(this.attributeName(name));
  }
  hasAttributes(): boolean {
    return this.values.size > 0;
  }
  setAttribute(name: string, value: unknown): void {
    this.setAttributeNS(null, this.attributeName(name), value);
  }
  setAttributeNS(namespace: string | null, name: string, value: unknown): void {
    mutations.count += 1;
    const localName = name.slice(name.indexOf(":") + 1);
    this.values.set(name, {
      name,
      localName,
      namespaceURI: namespace || null,
      value: String(value),
    });
    this.attributeChanged(name);
  }
  removeAttribute(name: string): void {
    const key = this.attributeName(name);
    if (!this.values.delete(key)) return;
    mutations.count += 1;
    this.attributeChanged(key);
  }
  removeAttributeNS(_namespace: string | null, name: string): void {
    this.removeAttribute(name);
  }

  matches(selector: string): boolean {
    return matchesSelector(this, compileSelector(selector));
  }
  closest(selector: string): DomElement | null {
    const compiled: CompiledSelector = compileSelector(selector);
    if (matchesSelector(this, compiled)) return this;
    let element = this.parentElement;
    while (element && !matchesSelector(element, compiled)) element = element.parentElement;
    return element;
  }
  insertAdjacentElement(position: string, element: DomElement): DomElement {
    if (position === "beforebegin") this.before(element);
    else if (position === "afterbegin") this.prepend(element);
    else if (position === "beforeend") this.append(element);
    else this.after(element);
    return element;
  }
  focus(): void {}
  blur(): void {}
  click(): void {}

  protected cloneShallow(document: DomDocument): DomNode {
    const clone = document.createElementNS(this.namespaceURI, this.localName);
    for (const { name, namespaceURI, value } of this.values.values()) {
      clone.setAttributeNS(namespaceURI, name, value);
    }
    return clone;
  }

  private attributeName(name: string): string {
    return this.namespaceURI === HTML_NAMESPACE ? name.toLowerCase() : name;
  }

  private attributeChanged(name: string): void {
    if (name === "class") this.classes = null;
    if (name === "style") this.inline?.attributeChanged();
  }
}

class DomClassList {
  constructor(private readonly element: DomElement) {}

  get length(): number {
    return this.element.classNames().length;
  }
  contains(name: string): boolean {
    return this.element.hasClass(name);
  }
  add(...names: string[]): void {
    this.write([...new Set([...this.element.classNames(), ...names])]);
  }
  remove(...names: string[]): void {
    this.write(this.element.classNames().filter((name) => !names.includes(name)));
  }
  toggle(name: string, force = !this.contains(name)): boolean {
    if (force) this.add(name);
    else this.remove(name);
    return force;
  }
  toString(): string {
    return this.element.getAttribute("class") ?? "";
  }
  [Symbol.iterator](): Iterator<string> {
    return this.element.classNames()[Symbol.iterator]();
  }
  private write(names: string[]): void {
    this.element.setAttribute("class", names.join(" "));
  }
}

type ElementClass = new (
  localName: string,
  namespaceURI: string,
  ownerDocument: DomDocument | null,
) => DomElement;

/** Which class an element gets. The layout registers its own, so the tree does not depend on it. */
export const elementClasses: { choose: (namespaceURI: string, localName: string) => ElementClass } =
  { choose: () => DomElement };

export class DomDocument extends DomNode {
  readonly implementation = {
    createHTMLDocument: (title?: string): DomDocument => createHtmlDocument(title),
    createDocument: (): DomDocument => new DomDocument(),
  };
  readonly currentScript = null;
  readonly readyState = "complete";
  readonly fonts = { ready: Promise.resolve(), load: async () => [] };
  defaultView: unknown = null;

  constructor() {
    super(DOCUMENT_NODE, "#document", null);
  }

  get textContent(): null {
    return null;
  }
  get documentElement(): DomElement | null {
    return this.firstElementChild;
  }
  get head(): DomElement | null {
    return this.childOfRoot("head");
  }
  get body(): DomElement | null {
    return this.childOfRoot("body");
  }

  createElement(name: string): DomElement {
    return this.createElementNS(HTML_NAMESPACE, String(name).toLowerCase());
  }
  createElementNS(namespace: string | null, name: string): DomElement {
    const uri = namespace || HTML_NAMESPACE;
    const localName = name.slice(name.indexOf(":") + 1);
    return new (elementClasses.choose(uri, localName))(localName, uri, this);
  }
  createTextNode(data: string): DomText {
    return new DomText(data, this);
  }
  createComment(data: string): DomComment {
    return new DomComment(data, this);
  }
  createDocumentFragment(): DomDocumentFragment {
    return new DomDocumentFragment(this);
  }
  getElementById(id: string): DomElement | null {
    return this.descend((element) => element.getAttribute("id") === id, true)[0] ?? null;
  }
  importNode(node: DomNode, deep = false): DomNode {
    return node.cloneNode(deep);
  }
  adoptNode<T extends DomNode>(node: T): T {
    node.remove();
    return node;
  }
  createNodeIterator(root: DomNode, whatToShow = 0xffffffff): DomNodeIterator {
    return new DomNodeIterator(root, whatToShow);
  }
  createTreeWalker(root: DomNode, whatToShow = 0xffffffff): DomNodeIterator {
    return new DomNodeIterator(root, whatToShow, root);
  }

  protected cloneShallow(): DomNode {
    return new DomDocument();
  }

  private childOfRoot(name: string): DomElement | null {
    return this.documentElement?.children.find((child) => child.localName === name) ?? null;
  }
}

/** Walks a tree that its caller may take the current node out of. */
class DomNodeIterator {
  private before: DomNode | null = null;

  constructor(
    private readonly root: DomNode,
    private readonly whatToShow: number,
    public currentNode: DomNode | null = null,
  ) {}

  nextNode(): DomNode | null {
    // What took the place of a removed node comes next, as in a browser.
    const removed = this.currentNode !== null && !this.root.contains(this.currentNode);
    const from = removed ? this.before : this.currentNode;
    let node = from ? nextInTree(from, this.root) : this.root;
    while (node && !(this.whatToShow & (1 << (node.nodeType - 1)))) {
      node = nextInTree(node, this.root);
    }
    if (!node) return null;
    this.currentNode = node;
    this.before = previousInTree(node, this.root);
    return node;
  }
}

function previousInTree(node: DomNode, root: DomNode): DomNode | null {
  if (node === root) return null;
  if (!node.previousSibling) return node.parentNode;
  let previous = node.previousSibling;
  while (previous.lastChild) previous = previous.lastChild;
  return previous;
}

export function createHtmlDocument(title?: string): DomDocument {
  const document = new DomDocument();
  const root = document.appendChild(document.createElement("html"));
  const head = root.appendChild(document.createElement("head"));
  if (title !== undefined) head.appendChild(document.createElement("title")).textContent = title;
  root.appendChild(document.createElement("body"));
  return document;
}
