/**
 * CodeMirror's own panels, Go to line and Vim's command line, as its CSS and a browser
 * lay them out. A panel of another kind is its owner's to show.
 */
// An element of a panel changes in place, so a render that the compiler skips because it has the
// same elements would leave an old text in the field.
"use no memo";

import {
  type ComponentRef,
  type ReactNode,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  Pressable,
  type StyleProp,
  StyleSheet,
  Text,
  TextInput,
  type TextStyle,
  View,
  type ViewProps,
  type ViewStyle,
} from "react-native";
import { type CodeEditorAppearance, codeEditorAppearance } from "./appearance";
import type { CodeEditorView } from "./editor-view";
import { type KeyPress, panelKeyPress } from "./keys";
import { PanelElement, type PanelNode, PanelText } from "./panel-document";

/** `monospace` and the font of controls in Chromium on macOS. */
const MONOSPACE = "Menlo";
const CONTROLS = "Arial";
const CONTROL_SIZE = 13.3333;

interface PanelProps {
  view: CodeEditorView;
  panel: PanelElement;
  look: PanelStyles;
}

/** The panels at an edge of the editor, by the line that CodeMirror draws beside them. */
export function CodeEditorPanels({ view, edge }: { view: CodeEditorView; edge: "top" | "bottom" }) {
  const [, setRevision] = useState(0);
  useEffect(() => view.panels.subscribe(() => setRevision((revision) => revision + 1)), [view]);
  const appearance = view.state.facet(codeEditorAppearance);
  const look = useMemo(() => appearance && panelStyles(appearance), [appearance]);
  const root = view.dom as unknown as PanelElement;
  const container = root.children.find((child) => child.classList.contains(`cm-panels-${edge}`));
  const shown = container?.children.filter(kindOf) ?? [];
  if (!look || shown.length === 0) return null;
  return (
    <View style={edge === "bottom" ? look.bottom : look.top}>
      {shown.map((panel) => {
        const Panel = kindOf(panel) ?? Dialog;
        return <Panel key={panel.key} view={view} panel={panel} look={look} />;
      })}
    </View>
  );
}

function kindOf(panel: PanelElement) {
  if (panel.classList.contains("cm-vim-panel")) return VimPanel;
  return panel.classList.contains("cm-dialog") ? Dialog : null;
}

// -- Go to line --------------------------------------------------------------------------

/** A form of a label, a field and a button, and the button that closes it. */
function Dialog({ view, panel, look }: PanelProps) {
  const [form, close] = panel.children;
  const label = form?.querySelector("label");
  const input = form?.querySelector("input");
  const submit = form?.querySelector("button");
  return (
    <View style={look.dialog}>
      <Text style={look.label}>{label?.textContent ?? ""}</Text>
      {input ? (
        <PanelInput
          view={view}
          element={input}
          label={label?.textContent ?? ""}
          frame={look.field}
          ring={look.ring}
          style={look.fieldText}
          marks={look.marks}
        />
      ) : null}
      {form && submit ? (
        <PanelButton view={view} element={submit} event="submit" target={form} look={look.button}>
          <Text style={look.buttonText}>{submit.textContent}</Text>
        </PanelButton>
      ) : null}
      {close ? (
        <PanelButton view={view} element={close} event="click" target={close} look={look.close}>
          <Text style={look.closeText}>{close.textContent}</Text>
        </PanelButton>
      ) : null}
    </View>
  );
}

// -- Vim ---------------------------------------------------------------------------------

/** Vim's messages and its command line. */
function VimPanel({ view, panel, look }: PanelProps) {
  return (
    <View style={look.vim}>
      {panel.childNodes.map((node) => (
        <VimNode key={node.key} view={view} node={node} text={look.vimText} look={look} inRow />
      ))}
    </View>
  );
}

interface VimNodeProps {
  view: CodeEditorView;
  node: PanelNode;
  /** What the node inherits. */
  text: StyleProp<TextStyle>;
  look: PanelStyles;
  /** It is beside its siblings, not below them. */
  inRow: boolean;
}

/** An element is a row where its style says `flex`, a run of text, or a block. */
function VimNode({ view, node, text: inherited, look, inRow }: VimNodeProps) {
  const text = StyleSheet.compose(inherited, ownText(node));
  const element = node instanceof PanelElement ? node : null;
  const press = useCallback(() => {
    if (element) view.runPanel(() => element.dispatchEvent({ type: "click" }));
  }, [element, view]);
  if (!element) return <Text style={text}>{node.textContent}</Text>;
  if (element.nodeName === "INPUT") {
    return (
      <PanelInput
        view={view}
        element={element}
        label={element.parentElement?.textContent ?? ""}
        frame={look.vimField}
        style={look.vimFieldText}
        marks={look.vimMarks}
      />
    );
  }
  if (element.childNodes.length === 0) return null;
  if (!element.querySelector("input") && !element.querySelector("div")) {
    return (
      <Text
        style={element.style.flex ? StyleSheet.compose(text, look.fill) : text}
        onPress={"onclick" in element ? press : undefined}
      >
        <Runs of={element} />
      </Text>
    );
  }
  const isRow = element.style.display === "flex";
  const children = element.childNodes.map((child) => (
    <VimNode key={child.key} view={view} node={child} text={text} look={look} inRow={isRow} />
  ));
  const content = isRow ? <View style={look.row}>{children}</View> : children;
  const flow = inRow ? look.fill : undefined;
  if (!("onclick" in element)) return <View style={flow}>{content}</View>;
  return (
    <Pressable style={flow} onPress={press}>
      {content}
    </Pressable>
  );
}

function Runs({ of }: { of: PanelElement }): ReactNode {
  return of.childNodes.map((node) => {
    // A line break that ends a block starts no line.
    if (node instanceof PanelText)
      return node.nextSibling ? node.data : node.data.replace(/\n$/, "");
    if (!(node instanceof PanelElement)) return null;
    const strong = node.nodeName === "STRONG";
    return (
      <Text
        key={node.key}
        style={strong ? StyleSheet.compose(styles.strong, ownText(node)) : ownText(node)}
      >
        <Runs of={node} />
      </Text>
    );
  });
}

function ownText(node: PanelNode): TextStyle {
  const color = node instanceof PanelElement ? node.style.color : undefined;
  return color ? { color } : {};
}

// -- Controls ----------------------------------------------------------------------------

interface PanelInputProps {
  view: CodeEditorView;
  element: PanelElement;
  label: string;
  /** Of the box around the text. A field by itself is laid out to whole pixels, as text is. */
  frame: ViewStyle;
  /** Around the box of the focused field. */
  ring?: ViewStyle;
  style: TextStyle;
  /** What the selected text and the caret look like. */
  marks: TextStyle;
}

interface KeyEvent {
  nativeEvent: Parameters<typeof panelKeyPress>[1] & { isComposing?: boolean };
}

/** An `input` of a panel, whose listeners hear of its events. */
function PanelInput({ view, element, label, frame, ring, style, marks }: PanelInputProps) {
  const ref = useRef<ComponentRef<typeof TextInput>>(null);
  const [focused, setFocused] = useState(false);

  useLayoutEffect(() => {
    element.onFocusRequest = (wanted) => (wanted ? ref.current?.focus() : ref.current?.blur());
    if (view.panels.activeElement === element) ref.current?.focus();
    return () => {
      element.onFocusRequest = null;
    };
  }, [element, view]);
  useLayoutEffect(() => {
    const { selectRequest, value } = element;
    if (!selectRequest) return;
    element.selectRequest = null;
    ref.current?.setSelection(selectRequest === "all" ? 0 : value.length, value.length);
  });

  const keys = useMemo(() => {
    const send = (type: KeyPress["type"]) => (event: KeyEvent) => {
      if (event.nativeEvent.isComposing) return;
      const press = panelKeyPress(type, event.nativeEvent);
      if (!view.hasPanel(element)) return void (type === "keydown" && view.pressAfterPanel(press));
      view.runPanel(() => {
        element.dispatchEvent({ ...press });
      });
    };
    // GPUI's own, which React Native's types do not list.
    return { onKeyDown: send("keydown"), onKeyUp: send("keyup") } as ViewProps;
  }, [element, view]);
  const change = useCallback(
    (value: string) => {
      if (!view.hasPanel(element)) return;
      element.value = value;
      view.runPanel(() => element.dispatchEvent({ type: "input" }));
    },
    [element, view],
  );
  const focus = useCallback(() => {
    setFocused(true);
    view.runPanel(() => element.focused());
  }, [element, view]);
  const blur = useCallback(() => {
    setFocused(false);
    view.runPanel(() => element.blurred());
  }, [element, view]);

  return (
    <View style={focused && ring ? StyleSheet.compose(frame, ring) : frame}>
      <TextInput
        ref={ref}
        {...keys}
        value={element.value}
        onChangeText={change}
        onFocus={focus}
        onBlur={blur}
        accessibilityLabel={label.trim()}
        autoCapitalize="none"
        autoCorrect={false}
        spellCheck={false}
        blurOnSubmit={false}
        selectionColor={marks.backgroundColor}
        cursorColor={marks.color}
        style={style}
      />
    </View>
  );
}

interface PanelButtonProps {
  view: CodeEditorView;
  element: PanelElement;
  /** What a click on it is, and to what. */
  event: string;
  target: PanelElement;
  /** At rest, and pressed. */
  look: readonly [ViewStyle, ViewStyle];
  children: ReactNode;
}

function PanelButton(props: PanelButtonProps) {
  const { view, element, event, target, look, children } = props;
  const press = useCallback(() => {
    view.runPanel(() => target.dispatchEvent({ type: event }));
  }, [event, target, view]);
  const focus = useCallback(() => view.runPanel(() => element.focused()), [element, view]);
  const blur = useCallback(() => view.runPanel(() => element.blurred()), [element, view]);
  const style = useCallback(({ pressed }: { pressed: boolean }) => look[pressed ? 1 : 0], [look]);
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={element.getAttribute("aria-label") ?? element.textContent}
      onPress={press}
      onFocus={focus}
      onBlur={blur}
      style={style}
    >
      {children}
    </Pressable>
  );
}

const styles = StyleSheet.create({ strong: { fontWeight: "bold" } });

// -- Styles ------------------------------------------------------------------------------

type PanelStyles = ReturnType<typeof panelStyles>;

/** The sizes are what CodeMirror's `em`s come to, in the lines a browser makes of them. */
function panelStyles({ colors, dark, fontFamily, fontSize: em }: CodeEditorAppearance) {
  const { background, foreground: color, focusRing, selection } = colors;
  const label = em * 0.8;
  const control = label * 0.7;
  const button = em * 0.7;
  const top: ViewStyle = { backgroundColor: background };
  const bare: TextStyle = {
    flex: 1,
    margin: 0,
    padding: 0,
    borderWidth: 0,
    // The box around the text has the ring, where there is one.
    outlineWidth: 0,
    backgroundColor: "transparent",
    fontFamily: CONTROLS,
    color,
  };
  const buttonBox: ViewStyle = {
    height: em * 1.1133 + 2,
    paddingHorizontal: button,
    paddingVertical: button * 0.2,
    borderWidth: 1,
    borderColor: "#888888",
    borderRadius: 1,
  };
  const close: ViewStyle = { position: "absolute", top: 3, right: 4 };
  return {
    top,
    bottom: dark ? top : { ...top, borderTopWidth: 1, borderTopColor: "#dddddd" },
    fill: { flex: 1 } as const,
    row: { flexDirection: "row" } as const,
    marks: { backgroundColor: selection, color },
    dialog: {
      flexDirection: "row",
      alignItems: "flex-start",
      paddingTop: 2,
      paddingRight: 19,
      paddingLeft: 6,
      height: 6 + em * 1.2832,
    } as const,
    label: { color, fontFamily, fontSize: label, lineHeight: label * 1.198, marginTop: em / 6 },
    field: {
      width: control * 11.789 + 2,
      height: control * 1.516 + 2,
      marginTop: em * 0.19,
      // The space between two inline elements.
      marginRight: em * 0.6022,
      paddingVertical: control * 0.2,
      paddingHorizontal: control * 0.5,
      borderWidth: 1,
      borderColor: dark ? "#555555" : "#c0c0c0",
      backgroundColor: dark ? "transparent" : "white",
    },
    fieldText: { ...bare, fontSize: control },
    ring: { outlineColor: focusRing, outlineWidth: 2, outlineOffset: 2 },
    button: [
      { ...buttonBox, ...gradient(dark ? ["#393939", "#111"] : ["#eff1f5", "#d9d9df"]) },
      { ...buttonBox, ...gradient(dark ? ["#111", "#333"] : ["#b4b4b4", "#d0d3d6"]) },
    ] as const,
    buttonText: { color, fontFamily: CONTROLS, fontSize: button, lineHeight: em * 0.8333 },
    close: [close, close] as const,
    closeText: { color: dark ? "white" : "black", fontFamily, fontSize: 14, lineHeight: 16.5 },
    vim: { flexDirection: "row", paddingHorizontal: 10, minHeight: em * 1.3 } as const,
    vimText: { color, fontFamily: MONOSPACE, fontSize: em, lineHeight: Math.ceil(em * 1.164) },
    vimField: { flex: 1, height: 17.5, paddingVertical: 1, paddingHorizontal: 2 },
    // A browser's own, in dark too, as no style sets another.
    vimFieldText: { ...bare, color: "black", fontSize: CONTROL_SIZE },
    vimMarks: { backgroundColor: selection, color: "black" },
  };
}

function gradient([from, to]: [string, string]): ViewStyle {
  return { experimental_backgroundImage: `linear-gradient(${from}, ${to})` };
}
