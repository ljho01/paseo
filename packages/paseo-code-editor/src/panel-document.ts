/**
 * As much of a document as CodeMirror's panels and Vim's command line need to build
 * themselves: elements, text, a few events, and which element has the focus. The
 * host renders what is in it.
 */

type Listener = ((event: PanelEvent) => void) | { handleEvent(event: PanelEvent): void };

export interface PanelEvent {
  type: string;
  target?: PanelNode;
  bubbles?: boolean;
  defaultPrevented?: boolean;
  preventDefault?(): void;
  stopPropagation?(): void;
  [detail: string]: unknown;
}

export interface Box {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

const NO_BOX: Box = { left: 0, top: 0, right: 0, bottom: 0 };

export class PanelDocument {
  readonly nodeType = 9;
  readonly documentElement = this.createElement("html");
  readonly head = this.createElement("head");
  readonly body = this.createElement("body");
  activeElement: PanelElement | null = null;
  readonly fonts = undefined;
  private listeners = new Set<() => void>();
  private announced = false;

  get defaultView(): typeof globalThis {
    return globalThis;
  }

  hasFocus(): boolean {
    return true;
  }

  createElement(name: string): PanelElement {
    return new PanelElement(this, name);
  }

  createTextNode(text: string): PanelText {
    return new PanelText(this, text);
  }

  // Events of the whole document are the host's to deliver, and it has none.
  addEventListener(): void {}
  removeEventListener(): void {}

  subscribe(listener: () => void): () => void {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  /** Tells the host, once for all that changes together. */
  changed(): void {
    if (this.announced) return;
    this.announced = true;
    queueMicrotask(() => {
      this.announced = false;
      for (const listener of this.listeners) listener();
    });
  }
}

let nextKey = 1;

export class PanelNode {
  parentNode: PanelElement | null = null;
  readonly key = nextKey++;
  readonly nodeType: number = 0;

  constructor(readonly ownerDocument: PanelDocument) {}

  get parentElement(): PanelElement | null {
    return this.parentNode;
  }

  get nextSibling(): PanelNode | null {
    const siblings = this.parentNode?.childNodes;
    return siblings?.[siblings.indexOf(this) + 1] ?? null;
  }

  get textContent(): string {
    return "";
  }

  remove(): void {
    this.parentNode?.removeChild(this);
  }
}

export class PanelText extends PanelNode {
  override readonly nodeType = 3;

  constructor(
    document: PanelDocument,
    readonly data: string,
  ) {
    super(document);
  }

  override get textContent(): string {
    return this.data;
  }
}

class ClassList {
  constructor(private readonly element: PanelElement) {}

  private get names(): string[] {
    return this.element.className.split(/\s+/).filter(Boolean);
  }

  contains(name: string): boolean {
    return this.names.includes(name);
  }

  add(...names: string[]): void {
    this.element.className = [...new Set([...this.names, ...names])].join(" ");
  }

  remove(...names: string[]): void {
    this.element.className = this.names.filter((name) => !names.includes(name)).join(" ");
  }

  toggle(name: string, force = !this.contains(name)): void {
    if (force) this.add(name);
    else this.remove(name);
  }
}

export class PanelElement extends PanelNode {
  override readonly nodeType: number = 1;
  readonly nodeName: string;
  readonly childNodes: PanelNode[] = [];
  readonly classList = new ClassList(this);
  readonly style: Record<string, string> = {};
  tabIndex = -1;
  type = "";
  name = "";
  /** Where it is in the editor, for one that something measures. */
  box: () => Box = () => this.parentNode?.boxOf(this) ?? NO_BOX;
  /** Where a child is that does not know. */
  boxOf: (child: PanelElement) => Box = () => NO_BOX;
  /** Moves the host's focus, for one that can have it. */
  onFocusRequest: ((focused: boolean) => void) | null = null;
  /** What the host has to select of the input's text. */
  selectRequest: "all" | "end" | null = null;
  /** All of the text is selected, and nothing was typed since. */
  private replacing = false;
  private classes = "";
  private text = "";
  private readonly attributes = new Map<string, string>();
  private readonly listeners = new Map<string, Set<Listener>>();

  constructor(document: PanelDocument, name: string) {
    super(document);
    this.nodeName = name.toUpperCase();
  }

  get tagName(): string {
    return this.nodeName;
  }

  get className(): string {
    return this.classes;
  }
  set className(value: string) {
    if (value === this.classes) return;
    this.classes = value;
    this.ownerDocument.changed();
  }

  get value(): string {
    return this.text;
  }
  set value(value: string) {
    this.replacing = false;
    if (value === this.text) return;
    this.text = value;
    this.ownerDocument.changed();
  }

  /** Types into the input for the host, whose own field does not have the keys yet. */
  typeAhead(text: string, erases: boolean): void {
    const kept = this.replacing ? "" : this.text;
    this.value = (erases && !this.replacing ? kept.slice(0, -1) : kept) + text;
    this.selectRequest = "end";
    this.dispatchEvent({ type: "input" });
  }

  get firstChild(): PanelNode | null {
    return this.childNodes[0] ?? null;
  }

  get children(): PanelElement[] {
    return this.childNodes.filter((node): node is PanelElement => node instanceof PanelElement);
  }

  override get textContent(): string {
    return this.childNodes.map((node) => node.textContent).join("");
  }
  override set textContent(text: string) {
    for (const child of this.childNodes) child.parentNode = null;
    this.childNodes.length = 0;
    if (text) this.appendChild(this.ownerDocument.createTextNode(text));
    this.ownerDocument.changed();
  }

  /** The named fields of a form. */
  get elements(): Record<string, PanelElement> {
    const inputs = this.getElementsByTagName("input");
    return Object.fromEntries(inputs.map((input) => [input.name, input]));
  }

  appendChild<Node extends PanelNode>(node: Node): Node {
    return this.insertBefore(node, null);
  }

  insertBefore<Node extends PanelNode>(node: Node, before: PanelNode | null): Node {
    node.remove();
    const at = before ? this.childNodes.indexOf(before) : -1;
    if (at < 0) this.childNodes.push(node);
    else this.childNodes.splice(at, 0, node);
    node.parentNode = this;
    this.ownerDocument.changed();
    return node;
  }

  removeChild<Node extends PanelNode>(node: Node): Node {
    const at = this.childNodes.indexOf(node);
    if (at >= 0) {
      this.childNodes.splice(at, 1);
      node.parentNode = null;
      this.ownerDocument.changed();
    }
    return node;
  }

  replaceChild<Node extends PanelNode>(node: PanelNode, old: Node): Node {
    this.insertBefore(node, old);
    return this.removeChild(old);
  }

  contains(node: PanelNode | null): boolean {
    for (let at = node; at; at = at.parentNode) if (at === this) return true;
    return false;
  }

  getElementsByTagName(name: string): PanelElement[] {
    const found: PanelElement[] = [];
    for (const child of this.children) {
      if (child.nodeName === name.toUpperCase()) found.push(child);
      found.push(...child.getElementsByTagName(name));
    }
    return found;
  }

  /** Finds by the name of the element, which is all that is asked for. */
  querySelectorAll(name: string): PanelElement[] {
    return this.getElementsByTagName(name);
  }

  querySelector(name: string): PanelElement | null {
    return this.getElementsByTagName(name)[0] ?? null;
  }

  getAttribute(name: string): string | null {
    return this.attributes.get(name) ?? null;
  }

  setAttribute(name: string, value: string): void {
    this.attributes.set(name, value);
    if (name === "class") this.className = value;
    else if (name === "value") this.value = value;
    else if (name === "type") this.type = value;
    else if (name === "name") this.name = value;
    this.ownerDocument.changed();
  }

  removeAttribute(name: string): void {
    this.attributes.delete(name);
    this.ownerDocument.changed();
  }

  addEventListener(type: string, listener: Listener): void {
    const listeners = this.listeners.get(type) ?? new Set();
    this.listeners.set(type, listeners.add(listener));
  }

  removeEventListener(type: string, listener: Listener): void {
    this.listeners.get(type)?.delete(listener);
  }

  /** Returns false when something prevented the event's default action. */
  dispatchEvent(event: PanelEvent): boolean {
    let stopped = false;
    let prevented = event.defaultPrevented ?? false;
    const dispatched: PanelEvent = {
      ...event,
      target: this,
      get defaultPrevented() {
        return prevented;
      },
      preventDefault() {
        prevented = true;
        event.preventDefault?.();
      },
      stopPropagation() {
        stopped = true;
        event.stopPropagation?.();
      },
    };
    const path: PanelElement[] = [this];
    if (event.bubbles !== false && !["focus", "blur"].includes(event.type)) {
      for (let at = this.parentNode; at; at = at.parentNode) path.push(at);
    }
    for (const element of path) {
      element.hear(dispatched);
      if (stopped) break;
    }
    return !prevented;
  }

  private hear(event: PanelEvent): void {
    const handler = (this as unknown as Record<string, unknown>)[`on${event.type}`];
    if (typeof handler === "function") handler.call(this, event);
    for (const listener of this.listeners.get(event.type) ?? []) {
      if (typeof listener === "function") listener.call(this, event);
      else listener.handleEvent(event);
    }
  }

  focus(): void {
    this.onFocusRequest?.(true);
    this.focused();
  }

  blur(): void {
    this.onFocusRequest?.(false);
    this.blurred();
  }

  select(): void {
    this.selectRequest = "all";
    this.replacing = true;
    this.focus();
    this.ownerDocument.changed();
  }

  /** The host's focus came here. */
  focused(): void {
    const document = this.ownerDocument;
    if (document.activeElement === this) return;
    document.activeElement?.blurred();
    document.activeElement = this;
    document.changed();
    this.dispatchEvent({ type: "focus" });
  }

  /** The host's focus left. */
  blurred(): void {
    if (this.ownerDocument.activeElement !== this) return;
    this.ownerDocument.activeElement = null;
    this.dispatchEvent({ type: "blur" });
  }

  getBoundingClientRect(): Box & { width: number; height: number; x: number; y: number } {
    const box = this.box();
    return {
      ...box,
      x: box.left,
      y: box.top,
      width: box.right - box.left,
      height: box.bottom - box.top,
    };
  }
}
