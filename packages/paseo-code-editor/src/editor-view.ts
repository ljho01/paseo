import { redo, selectAll, undo } from "@codemirror/commands";
import {
  EditorSelection,
  EditorState,
  type StateEffectType,
  type Transaction,
} from "@codemirror/state";
import {
  type DecorationSet,
  EditorView,
  keymap,
  logException,
  type Rect,
  showPanel,
  ViewUpdate,
} from "@codemirror/view";
import { codeEditorAppearance, codeEditorLineNumbers, surfaceConfig } from "./appearance";
import { type Clipboard, copy, paste } from "./clipboard";
import { LineColors } from "./colors";
import { type PluginInstance, plainEvent, runHandlers } from "./handlers";
import { type Chord, chordOfBinding, keyPress, type KeyPress } from "./keys";
import { Changed, Layout, ViewElement } from "./layout";
import { PanelDocument, type PanelElement } from "./panel-document";
import { dropAt, groupAt, MouseSelection } from "./pointer";
import { withDocument } from "./scope";
import { SCROLL_KEYS, scrollKey } from "./scroll-keys";
import {
  type DropInput,
  type EditCommand,
  type MouseInput,
  newEditorId,
  Surface,
  type SurfaceEvent,
  type SurfaceUpdate,
  type TextInput,
} from "./surface";
import { Typing } from "./typing";
import { stopVimDrawing, vimCursors, vimMode } from "./vim";

/** What shows an editor: the mounted `CodeEditor`. */
export interface EditorParent {
  show(view: CodeEditorView): void;
  hide(view: CodeEditorView): void;
  focus(): void;
}

export interface CodeEditorViewConfig {
  state: EditorState;
  parent: EditorParent;
  clipboard: Clipboard;
}

/** Which of a binding's keys CodeMirror uses. */
let platform: "mac" | "win" | "linux" = "linux";
if (/Mac/.test(navigator.platform)) platform = "mac";
else if (/Win/.test(navigator.platform)) platform = "win";

/** `EditorView.updateState`. */
const State = { Idle: 0, Measuring: 1, Updating: 2 };
/** How long Tab leaves the editor after Escape. */
const TAB_LEAVES = 2_000;
/** Between two slices of lines that are colored before they show. */
const COLORING_PAUSE = 16;
/** A plugin whose measurements ask for more has to wait for the next turn. */
const MOST_ROUNDS = 5;

type Request = Parameters<EditorView["requestMeasure"]>[0];

/** What `EditorView` keeps, which its methods and CodeMirror's packages look at. */
interface Parts {
  _root: unknown;
  viewState: Layout;
  docView: DocumentLayout;
  inputState: Typing;
  plugins: PluginInstance[];
  pluginMap: Map<unknown, unknown>;
  bidiCache: unknown[];
  destroyed: boolean;
  updateState: number;
  readMeasured(): void;
  updatePlugins(update: ViewUpdate): void;
}

interface UpdateParts {
  flags: number;
  empty: boolean;
}

/** All of `EditorView` but its constructor, which builds a DOM. */
const EditorViewMembers = function () {} as unknown as new () => EditorView;
EditorViewMembers.prototype = EditorView.prototype;

const createUpdate = (
  ViewUpdate as unknown as {
    create(
      view: EditorView,
      state: EditorState,
      transactions: readonly Transaction[],
    ): ViewUpdate & UpdateParts;
  }
).create;

/**
 * An `EditorView` without a DOM. State, commands, plugins, panels and Vim are
 * CodeMirror's own, as are the members that this class leaves out. It hands what there is
 * to see to a native view, which it asks where things are, and gets keys, text and mouse
 * from. Coordinates are from the top left corner of that view.
 */
export class CodeEditorView extends EditorViewMembers {
  readonly id = newEditorId();
  /** Holds the panels. */
  readonly panels = new PanelDocument();
  private readonly surface = new Surface(this.id);
  private readonly layout: Layout;
  private readonly typing: Typing;
  private readonly parts: Parts;
  private readonly parent: EditorParent;
  private readonly clipboard: Clipboard;
  private readonly colors = new LineColors();
  /** Typed keys that are the app's. */
  private appKeys: readonly Chord[] = [];
  private mouse: MouseSelection | null = null;
  private requests: NonNullable<Request>[] = [];
  private scheduled = false;
  private measureDue = true;
  private flushDue = false;
  /** What happened since the last flush. */
  private revealed = false;
  private panelsChanged = false;
  private coloring: ReturnType<typeof setTimeout> | null = null;
  private tabTimer: ReturnType<typeof setTimeout> | null = null;
  /** What the native view was last told, as JSON. */
  private readonly told = { marks: "[]", blockCursors: "[]", keys: "" };
  private commands: { of: unknown; editable: boolean; chords: Chord[] } = {
    of: null,
    editable: true,
    chords: [],
  };

  constructor({ state, parent, clipboard }: CodeEditorViewConfig) {
    super();
    this.parent = parent;
    this.clipboard = clipboard;
    this.layout = new Layout(EditorState.create(), this.surface);
    this.typing = new Typing(this);

    const { panels, layout } = this;
    const dom = new ViewElement(panels, "div");
    const scrollDOM = new ViewElement(panels, "div");
    const contentDOM = new ViewElement(panels, "div");
    for (const element of [dom, scrollDOM, contentDOM]) element.layout = layout;
    dom.box = scrollDOM.box = layout.viewBox;
    dom.boxOf = layout.panelBox;
    contentDOM.box = layout.contentBox;
    dom.scrollTo = scrollDOM.scrollTo = (left, top) => this.scrollTo(left, top);

    this.parts = this as unknown as Parts;
    this.dispatch = this.dispatch.bind(this);
    Object.assign(this, {
      dom,
      scrollDOM,
      contentDOM,
      _root: panels,
      viewState: layout,
      docView: new DocumentLayout(this.surface, this),
      inputState: this.typing,
      plugins: [],
      pluginMap: new Map(),
      bidiCache: [],
      destroyed: false,
      updateState: State.Updating,
      readMeasured: () => this.readLayout(),
      dispatchTransactions: (transactions: readonly Transaction[]) => this.update(transactions),
    });

    contentDOM.addEventListener("focus", () => this.runHandlers("focus"));
    contentDOM.addEventListener("blur", () => this.runHandlers("blur"));

    this.within(() => {
      // Its plugins are those that an update from a state without any adds.
      const first = createUpdate(this, state, []);
      layout.open(state);
      this.surface.open(state.doc.toString(), {
        config: surfaceConfig(state),
        ...this.selectionUpdate(state),
      });
      this.updatePluginsTo(first);
      this.parts.updateState = State.Idle;
      this.decorate();
    });
    parent.show(this);
    this.schedule();
  }

  // -- Updates ---------------------------------------------------------------------------

  override update(transactions: readonly Transaction[]): void {
    this.within(() => this.apply(transactions));
  }

  private within<Result>(run: () => Result): Result {
    return withDocument(this.panels, this.clipboard, run);
  }

  private apply(transactions: readonly Transaction[]): void {
    const { parts, layout } = this;
    if (parts.updateState !== State.Idle) {
      throw new Error("Calls to EditorView.update are not allowed while an update is in progress");
    }
    const startState = this.state;
    let state = startState;
    for (const transaction of transactions) {
      if (transaction.startState !== state) {
        throw new RangeError(
          "Trying to update state with a transaction that doesn't start from the previous state.",
        );
      }
      state = transaction.state;
    }
    if (parts.destroyed) {
      layout.state = state;
      return;
    }
    const update = createUpdate(this, state, transactions);
    if (this.typing.notifiedFocused !== this.hasFocus) {
      this.typing.notifiedFocused = this.hasFocus;
      update.flags |= Changed.Focus;
    }
    try {
      parts.updateState = State.Updating;
      layout.update(state, update.changes);
      this.typing.update(update);
      if (update.docChanged) parts.bidiCache = [];
      this.send(this.textUpdate(update));
      update.flags |= layout.measure();
      if (!update.empty) {
        this.updatePluginsTo(update);
        this.mouse?.update(update);
      }
      this.colors.update(startState, state, update.changes);
    } finally {
      parts.updateState = State.Idle;
    }
    this.decorate();
    this.schedule();
    if (!update.empty) this.announceUpdate(update);
  }

  private updatePluginsTo(update: ViewUpdate): void {
    this.parts.updatePlugins(update);
    stopVimDrawing(this);
  }

  private announceUpdate(update: ViewUpdate): void {
    for (const listener of this.state.facet(EditorView.updateListener)) {
      try {
        listener(update);
      } catch (error) {
        logException(this.state, error, "update listener");
      }
    }
  }

  /** What of an update moves text or the view, and so has to come before plugins measure. */
  private textUpdate(update: ViewUpdate): SurfaceUpdate {
    const { startState, state, transactions } = update;
    const sent: SurfaceUpdate = {};
    const looks = [
      codeEditorAppearance,
      codeEditorLineNumbers,
      EditorState.tabSize,
      EditorView.editable,
      EditorView.contentAttributes,
    ];
    if (looks.some((facet) => startState.facet(facet as never) !== state.facet(facet as never))) {
      sent.config = surfaceConfig(state);
    }
    if (update.docChanged) {
      sent.changes = [];
      update.changes.iterChanges((fromA, toA, fromB, _toB, inserted) => {
        // Those before it are in place by then, so it starts where it will end up.
        sent.changes?.push([fromB, fromB + toA - fromA, inserted.toString()]);
      }, true);
    }
    if (update.docChanged || update.selectionSet) {
      Object.assign(sent, this.selectionUpdate(state));
    }
    if (update.docChanged && this.typing.composed) Object.assign(sent, this.answer());
    for (const transaction of transactions) {
      const reveal = this.revealOf(transaction);
      if (reveal) sent.reveal = reveal;
    }
    if (sent.reveal) this.revealed = true;
    if (startState.facet(showPanel) !== state.facet(showPanel)) this.panelsChanged = true;
    return sent;
  }

  private selectionUpdate({ selection }: EditorState): Pick<SurfaceUpdate, "selection"> {
    const others = selection.ranges.filter((range) => range !== selection.main);
    const ranges = [selection.main, ...others];
    return { selection: ranges.map(({ anchor, head, assoc }) => [anchor, head, assoc]) };
  }

  /** Where a transaction wants the view to be. */
  private revealOf(transaction: Transaction): SurfaceUpdate["reveal"] | undefined {
    const { state, effects } = transaction;
    let target: ScrollTarget | undefined;
    if (transaction.scrollIntoView) {
      const { main } = state.selection;
      const { x, y } = state.facet(EditorView.cursorScrollMargin);
      const range = main.empty
        ? main
        : EditorSelection.cursor(main.head, main.head > main.anchor ? -1 : 1);
      target = { range, x: "nearest", y: "nearest", xMargin: x, yMargin: y };
    }
    for (const effect of effects) {
      if (effect.is(scrollIntoView)) target = effect.value;
    }
    if (!target) return undefined;
    const last = state.doc.length;
    const { range, x, y, xMargin, yMargin } = target;
    return {
      anchor: Math.min(range.anchor, last),
      head: Math.min(range.head, last),
      assoc: range.assoc,
      x,
      y,
      xMargin,
      yMargin,
      covered: this.covered(),
    };
  }

  private covered(): [number, number, number, number] {
    const covered: [number, number, number, number] = [0, 0, 0, 0];
    for (const source of this.state.facet(EditorView.scrollMargins)) {
      const { top = 0, right = 0, bottom = 0, left = 0 } = source(this) ?? {};
      [top, right, bottom, left].forEach((margin, edge) => {
        covered[edge] = Math.max(covered[edge], margin);
      });
    }
    return covered;
  }

  // -- What there is to see --------------------------------------------------------------

  private send(update: SurfaceUpdate): void {
    this.surface.update(update, true);
    this.layout.moved();
    this.flushDue = true;
  }

  /** Sends colors, marks, Vim's cursors and the keys, as far as they are other ones. */
  private decorate(): void {
    const sent: SurfaceUpdate = {};
    const styles = this.colors.shown(this.state, this.visibleRanges);
    if (styles.length > 0) sent.styles = styles;
    const seen = {
      marks: this.marks(),
      blockCursors: vimCursors(this),
      keys: this.keys(),
    };
    for (const name of ["marks", "blockCursors", "keys"] as const) {
      const json = JSON.stringify(seen[name]);
      if (this.told[name] === json) continue;
      this.told[name] = json;
      Object.assign(sent, { [name]: seen[name] });
    }
    if (Object.keys(sent).length > 0) this.send(sent);
    this.colorRest();
  }

  private marks(): NonNullable<SurfaceUpdate["marks"]> {
    const looks = this.state.facet(codeEditorAppearance)?.marks ?? [];
    const marks: NonNullable<SurfaceUpdate["marks"]> = [];
    const sets = this.state
      .facet(EditorView.decorations)
      .map((set): DecorationSet => (typeof set === "function" ? set(this) : set));
    for (const set of sets) {
      for (const range of this.visibleRanges) {
        set.between(range.from, range.to, (from, to, { spec }) => {
          const classes = String(spec.class ?? "").split(" ");
          const look = looks.findLastIndex((mark) => classes.includes(mark.class));
          if (look < 0 || from === to || (looks[look].focused && !this.hasFocus)) return;
          marks.push([from, to, look]);
        });
      }
    }
    return marks;
  }

  private keys(): NonNullable<SurfaceUpdate["keys"]> {
    const bindings = this.state.facet(keymap);
    const editable = this.state.facet(EditorView.editable);
    if (this.commands.of !== bindings || this.commands.editable !== editable) {
      const names = bindings
        .flat()
        .filter(({ scope }) => !scope || scope.split(" ").includes("editor"))
        .flatMap((binding) => {
          const name = binding[platform] ?? binding.key;
          if (!name) return [];
          return binding.shift ? [name, `Shift-${name}`] : [name];
        });
      const chords = [...names, ...(editable ? [] : SCROLL_KEYS)]
        .map((name) => chordOfBinding(name, platform === "mac"))
        .filter((chord) => chord !== null);
      this.commands = { of: bindings, editable, chords };
    }
    const mode = vimMode(this);
    return {
      commands: this.commands.chords,
      app: [...this.appKeys],
      modal: mode === "command",
      control: mode !== null,
      tabLeaves: this.tabLeaves,
    };
  }

  private get tabLeaves(): boolean {
    const { tabFocusMode } = this.typing;
    return tabFocusMode === 0 || tabFocusMode > Date.now();
  }

  /** Colors lines that do not show yet, a few at a time. */
  private colorRest(): void {
    this.coloring ??= setTimeout(() => {
      this.coloring = null;
      if (this.parts.destroyed) return;
      const styles = this.colors.next(this.state);
      if (!styles) return;
      if (styles.length > 0) this.surface.update({ styles }, false);
      this.colorRest();
    }, COLORING_PAUSE);
  }

  // -- Measuring -------------------------------------------------------------------------

  override requestMeasure(request?: Request): void {
    if (request) {
      const known = this.requests.findIndex(
        (other) => other === request || (request.key != null && other.key === request.key),
      );
      if (known < 0) this.requests.push(request);
      else this.requests[known] = request;
    }
    this.schedule();
  }

  private schedule(): void {
    this.measureDue = true;
    if (this.scheduled) return;
    this.scheduled = true;
    queueMicrotask(() => {
      this.scheduled = false;
      if (this.parts.destroyed) return;
      this.within(() => this.measureNow());
      if (!this.flushDue) return;
      this.surface.update(this.revealed && this.panelsChanged ? { resizes: true } : {}, false);
      this.flushDue = this.revealed = this.panelsChanged = false;
    });
  }

  /** `EditorView.readMeasured`, which comes before every look at the layout. */
  private readLayout(): void {
    if (this.parts.updateState === State.Updating) {
      throw new Error("Reading the editor layout isn't allowed during an update");
    }
    if (this.parts.updateState === State.Idle && this.measureDue) this.measureNow();
  }

  measure(): void {
    this.within(() => this.measureNow());
  }

  private measureNow(): void {
    const { parts, layout } = this;
    if (parts.destroyed || parts.updateState !== State.Idle) return;
    let updated = 0;
    if (this.typing.notifiedFocused !== this.hasFocus) this.apply([]);
    this.measureDue = false;
    for (let round = 0; round < MOST_ROUNDS; round += 1) {
      const flags = layout.measure();
      const requests = flags & Changed.Viewport ? [] : this.requests.splice(0);
      if (!flags && requests.length === 0) break;
      parts.updateState = State.Measuring;
      const reads = requests.map((request) => this.attempt(() => request.read(this)));
      if (flags) {
        const update = createUpdate(this, this.state, []);
        update.flags |= flags;
        updated |= flags;
        parts.updateState = State.Updating;
        this.updatePluginsTo(update);
      }
      requests.forEach((request, index) => {
        const read = reads[index];
        if (read) this.attempt(() => request.write?.(read.value, this));
      });
      parts.updateState = State.Idle;
      this.decorate();
    }
    if (!updated) return;
    const update = createUpdate(this, this.state, []);
    update.flags |= updated;
    this.announceUpdate(update);
  }

  private attempt<Value>(run: () => Value): { value: Value } | null {
    try {
      return { value: run() };
    } catch (error) {
      logException(this.state, error);
      return null;
    }
  }

  private scrollTo(left: number, top: number): void {
    if (this.surface.scrollTo(left, top)) {
      this.layout.moved();
      this.schedule();
    }
  }

  override posAtCoords(coords: { x: number; y: number }): number {
    return this.posAndSideAtCoords(coords).pos;
  }

  override posAndSideAtCoords(coords: { x: number; y: number }): { pos: number; assoc: -1 | 1 } {
    this.readLayout();
    return this.surface.offsetAt(coords.x, coords.y) ?? { pos: 0, assoc: 1 };
  }

  /** CodeMirror's, for text without anything between its lines. */
  override moveVertically(
    start: EditorSelection["main"],
    forward: boolean,
    distance?: number,
  ): EditorSelection["main"] {
    const { head } = start;
    if (head === (forward ? this.state.doc.length : 0)) {
      return EditorSelection.cursor(head, start.assoc);
    }
    const direction = forward ? 1 : -1;
    const content = this.contentDOM.getBoundingClientRect();
    const towards = start.empty ? forward : head === start.from;
    const coords = this.coordsAtPos(head, side(start.assoc) ?? (towards ? 1 : -1));
    if (!coords) return EditorSelection.cursor(head, start.assoc);
    const goal = start.goalColumn ?? coords.left - content.left;
    const startY = forward ? coords.bottom : coords.top;
    const half = Math.floor(this.layout.heightOracle.textHeight / 2);
    for (let scan = 0; ; scan += half) {
      const y = startY + ((distance ?? half) + scan) * direction;
      const { pos, assoc } = this.posAndSideAtCoords({ x: content.left + goal, y });
      if (forward ? y > content.bottom : y < content.top) return EditorSelection.cursor(pos, assoc);
      const found = this.coordsAtPos(pos, assoc);
      const middle = found ? (found.top + found.bottom) / 2 : 0;
      if (!found || (forward ? middle > startY : middle < startY)) {
        return EditorSelection.cursor(pos, assoc, undefined, goal);
      }
    }
  }

  // -- What the user does ----------------------------------------------------------------

  /** `before` sees a key press before the editor does. */
  receive(event: SurfaceEvent, before?: (press: KeyPress) => void): void {
    if (this.parts.destroyed) return;
    const press = event.type === "key" ? keyPress(event.key, event, event.repeat) : null;
    if (press) before?.(press);
    this.within(() => {
      const { activeElement } = this.panels;
      const field = activeElement?.nodeName === "INPUT" ? activeElement : null;
      if (field && (press || event.type === "text")) return this.typeAhead(field, event, press);
      switch (event.type) {
        case "viewport":
          this.layout.moved();
          this.runHandlers("scroll");
          return this.schedule();
        case "focus":
          return this.focusMoved(event.focused);
        case "key":
          return press?.defaultPrevented ? undefined : this.press(press as KeyPress, event.text);
        case "text":
          return this.type(event);
        case "mouse":
          return this.point(event);
        case "drop":
          return this.drop(event);
        case "command":
          return this.run(event);
      }
    });
  }

  private runHandlers(type: string): void {
    runHandlers(this, this.parts.plugins, plainEvent(type));
  }

  private press(press: KeyPress, text = press.key): void {
    const { typing } = this;
    if (press.key === "Tab" && this.tabLeaves) return;
    if (typing.tabFocusMode > 0 && press.key !== "Escape") this.leaveWithTab(-1);
    runHandlers(this, this.parts.plugins, press);
    if (press.defaultPrevented) return;
    // The view sent the key before it knew that Vim would be in insert mode by now.
    if (press.key.length === 1 && !press.ctrlKey && !press.metaKey) {
      typing.type({ type: "text", input: typing.answered, text, composing: false });
    }
    if (press.key === "Escape" && typing.tabFocusMode !== 0) {
      this.leaveWithTab(Date.now() + TAB_LEAVES);
    }
    if (!this.state.facet(EditorView.editable)) {
      scrollKey(press, this.scrollDOM, (x, y) => this.surface.scrollBy(x, y));
    }
  }

  /** The field of a panel that just opened gets what is typed before the native focus is there. */
  private typeAhead(field: PanelElement, event: SurfaceEvent, press: KeyPress | null): void {
    if (event.type === "text") {
      this.typing.answered = event.input;
      this.sendAnswer();
      if (!event.composing) field.typeAhead(event.text, false);
      return;
    }
    if (event.type !== "key" || !press || press.defaultPrevented) return;
    const typed = press.key.length === 1 && !press.ctrlKey && !press.metaKey;
    const text = typed ? (event.text ?? press.key) : "";
    if (field.dispatchEvent({ ...press }) && (typed || press.key === "Backspace")) {
      field.typeAhead(text, !typed);
    }
    field.dispatchEvent({ ...press, type: "keyup" });
  }

  /** Whether a panel that has this element is still open. */
  hasPanel(element: PanelElement): boolean {
    return (this.dom as unknown as PanelElement).contains(element);
  }

  /** And the text gets what is typed into a panel that just closed. */
  pressAfterPanel(press: KeyPress): void {
    this.within(() => this.press(press));
  }

  override setTabFocusMode(to?: boolean | number): void {
    const { tabFocusMode } = this.typing;
    if (to === undefined) this.leaveWithTab(tabFocusMode < 0 ? 0 : -1);
    else if (typeof to === "boolean") this.leaveWithTab(to ? 0 : -1);
    else if (tabFocusMode !== 0) this.leaveWithTab(Date.now() + to);
  }

  private leaveWithTab(until: number): void {
    this.typing.tabFocusMode = until;
    if (this.tabTimer) clearTimeout(this.tabTimer);
    this.tabTimer = until > 0 ? setTimeout(() => this.leaveWithTab(-1), until - Date.now()) : null;
    this.decorate();
    this.schedule();
  }

  private type(input: TextInput): void {
    // Vim has commands in its insert mode too, and types itself when it types over text.
    const typed = input.composing || input.replaces || this.typing.composed ? "" : input.text;
    if (vimMode(this) && Array.from(typed).length === 1) {
      const press = keyPress(typed, { shift: false, ctrl: false, alt: false, meta: false });
      runHandlers(this, this.parts.plugins, press);
      if (press.defaultPrevented) {
        this.typing.answered = input.input;
        return this.sendAnswer();
      }
    }
    if (input.composing && this.typing.composing < 0) this.runHandlers("compositionstart");
    const composing = this.typing.composing >= 0 || input.composing;
    this.typing.type(input);
    if (composing && !this.typing.composed) this.runHandlers("compositionend");
    this.sendAnswer();
  }

  private answer(): Pick<SurfaceUpdate, "answer" | "composed"> {
    const { answered, composed } = this.typing;
    return { answer: answered, composed: composed ? [composed.from, composed.to] : undefined };
  }

  private sendAnswer(): void {
    this.send(this.answer());
    this.schedule();
  }

  private point(event: MouseInput): void {
    if (event.phase !== "down") {
      if (event.button !== 0) return;
      if (event.phase === "move") this.mouse?.move(event);
      else this.mouse?.up(event);
      return;
    }
    this.mouse?.end();
    const focused = !this.hasFocus;
    this.contentDOM.focus();
    if (event.button === 2) return this.selectForMenu(event);
    if (event.button !== 0) return;
    const press = { ...plainEvent("mousedown"), button: 0, detail: event.clicks };
    runHandlers(this, this.parts.plugins, press);
    if (press.defaultPrevented) return;
    const host = {
      view: this as EditorView,
      focused,
      isSelected: (x: number, y: number) => this.isSelected(x, y),
      scrollBy: (x: number, y: number) =>
        this.scrollTo(this.scrollDOM.scrollLeft + x, this.scrollDOM.scrollTop + y),
    };
    let ended = false;
    const mouse = new MouseSelection(host, event, () => {
      ended = true;
      this.mouse = null;
    });
    if (!ended) this.mouse = mouse;
  }

  private drop({ text, x, y }: DropInput): void {
    if (this.state.readOnly || !text) return;
    this.focus();
    dropAt(this, this.posAtCoords({ x, y }), this.state.toText(text));
  }

  private isSelected(x: number, y: number): boolean {
    const { main } = this.state.selection;
    const { pos, assoc } = this.posAndSideAtCoords({ x, y });
    const from = assoc < 0 ? pos - 1 : pos;
    if (main.empty || from < main.from || from + 1 > main.to) return false;
    const box = this.coordsForChar(from);
    return box !== null && x >= box.left && x <= box.right && y >= box.top && y <= box.bottom;
  }

  /** The menu is about the word under the pointer, unless what is selected is. */
  private selectForMenu({ x, y }: MouseInput): void {
    if (this.isSelected(x, y)) return;
    const { pos, assoc } = this.posAndSideAtCoords({ x, y });
    const word = groupAt(this.state, pos, assoc);
    const blank = this.state.sliceDoc(word.from, word.to).trim() === "";
    const selection = blank ? EditorSelection.cursor(pos, assoc) : word;
    this.dispatch({ selection, userEvent: "select.pointer" });
  }

  private run({ command, text }: EditCommand): void {
    switch (command) {
      case "undo":
        undo(this);
        break;
      case "redo":
        redo(this);
        break;
      case "selectAll":
        selectAll(this);
        break;
      case "paste":
        if (text) paste(this, text);
        break;
      default:
        copy(this, this.clipboard, command === "cut");
    }
  }

  // -- Focus -----------------------------------------------------------------------------

  override focus(): void {
    this.parent.focus();
    this.contentDOM.focus();
    this.schedule();
  }

  /** The native view got or lost the focus, or a panel has it now. */
  private focusMoved(focused: boolean): void {
    const content = this.contentDOM as unknown as ViewElement;
    if (focused) content.focused();
    else content.blurred();
    this.schedule();
  }

  // -- What the host decides -------------------------------------------------------------

  setAppKeys(keys: readonly Chord[]): void {
    this.appKeys = keys;
    this.decorate();
    this.schedule();
  }

  /** Has an event of a panel go to CodeMirror's listeners. */
  runPanel<Result>(run: () => Result): Result {
    return this.within(run);
  }

  override destroy(): void {
    if (this.parts.destroyed) return;
    this.within(() => {
      this.mouse?.end();
      for (const plugin of this.parts.plugins) plugin.destroy(this);
      this.parts.plugins = [];
    });
    this.parts.destroyed = true;
    if (this.coloring) clearTimeout(this.coloring);
    if (this.tabTimer) clearTimeout(this.tabTimer);
    this.parent.hide(this);
    this.surface.close();
  }
}

/** What `EditorView.scrollIntoView` asks for. */
interface ScrollTarget {
  range: EditorSelection["main"];
  x: "nearest" | "start" | "end" | "center";
  y: "nearest" | "start" | "end" | "center";
  xMargin: number;
  yMargin: number;
}

/** Its type, which only the effect itself tells. */
const scrollIntoView = (
  EditorView.scrollIntoView(0) as unknown as { type: StateEffectType<ScrollTarget> }
).type;

function side(assoc: number): -1 | 1 | null {
  if (assoc === 0) return null;
  return assoc < 0 ? -1 : 1;
}

/** What `EditorView` asks its `docView`. */
class DocumentLayout {
  constructor(
    private readonly surface: Surface,
    private readonly view: EditorView,
  ) {}

  coordsAt(pos: number, assoc: number): Rect | null {
    return this.surface.coordsAt(pos, assoc);
  }

  coordsForChar(pos: number): Rect | null {
    const line = this.view.state.doc.lineAt(pos);
    if (pos >= line.to) return null;
    const start = this.surface.coordsAt(pos, 1);
    const end = this.surface.coordsAt(pos + 1, -1);
    return start && end ? { ...start, right: end.left } : null;
  }

  textDirectionAt() {
    return this.view.textDirection;
  }
}
