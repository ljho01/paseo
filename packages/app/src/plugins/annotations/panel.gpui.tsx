import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
// oxlint-disable-next-line paseo/no-raw-pressable -- The plugin toolbar owns its 28px hover targets and transparent dismissal layer.
import { Pressable, Text, View, type LayoutChangeEvent } from "react-native";
import { StyleSheet, withUnistyles } from "react-native-unistyles";
import Copy from "lucide-react-native/icons/copy";
import Check from "lucide-react-native/icons/check";
import X from "lucide-react-native/icons/x";
import { FormTextInput } from "@/components/ui/form-field";
import { type EditingTextInputHandle } from "@/components/ui/text-input";
import { captureGpuiKeys } from "@/keyboard/internal/sources/hardware.gpui";
import { useStableEvent } from "@/hooks/use-stable-event";
import { copyText } from "../react-native/clipboard";
import { placePanel } from "./passage";
import type { Annotation, Passage } from "./contract";
import type { Theme } from "@/styles/theme";

export type Action = "add" | "ask" | "save" | "delete";
export interface Target {
  passage: Passage;
  note?: Annotation;
  x: number;
  y: number;
  width: number;
  height: number;
}
interface Props {
  target: Target;
  onAction: (action: Action, comment: string) => Promise<void>;
  close: () => void;
  beginEdit: () => void;
}
const Ink = (theme: Theme) => ({ color: theme.colors.foregroundMuted });
const CloseIcon = withUnistyles(X),
  CopyIcon = withUnistyles(Copy),
  CheckIcon = withUnistyles(Check);
function Control({
  onPress,
  id,
  label,
  children,
  primary,
  small,
  disabled,
}: {
  onPress: () => void;
  id: string;
  label: string;
  children?: ReactNode;
  primary?: boolean;
  small?: boolean;
  disabled?: boolean;
}) {
  const [hover, setHover] = useState(false);
  const enter = useCallback(() => setHover(true), []),
    leave = useCallback(() => setHover(false), []);
  return (
    <View onPointerEnter={enter} onPointerLeave={leave}>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={label}
        testID={id}
        disabled={disabled}
        onPress={onPress}
        style={[
          styles.control,
          small && styles.icon,
          hover && styles.hover,
          primary && styles.primary,
          disabled && styles.disabled,
        ]}
      >
        {children ?? <Text style={[styles.label, primary && styles.primaryLabel]}>{label}</Text>}
      </Pressable>
    </View>
  );
}

export function AnnotationPanel({ target, onAction, close, beginEdit }: Props) {
  const { note, passage } = target;
  const [mode, setMode] = useState<"tools" | "ask" | "add" | "save">(note ? "save" : "tools");
  const [size, setSize] = useState({ width: 0, height: 0 });
  const [busy, setBusy] = useState(false);
  const pending = useRef(false);
  const [error, setError] = useState("");
  const [copied, setCopied] = useState(false);
  const input = useRef<EditingTextInputHandle>(null);
  const readOnly = note?.status === "sent";
  const tools = mode === "tools";
  const title = {
    tools: "",
    ask: "Ask about selection",
    add: "Annotate selection",
    save: readOnly ? "Sent annotation" : "Annotation",
  }[mode];
  const submitLabel = { tools: "", ask: "Ask in new chat", add: "Add to chat", save: "Save" }[mode];
  const measurePanel = useCallback(
    ({ nativeEvent: { layout } }: LayoutChangeEvent) =>
      setSize((last) =>
        last.width === layout.width && last.height === layout.height
          ? last
          : { width: layout.width, height: layout.height },
      ),
    [],
  );
  const position = placePanel(target, target, size, !tools);
  const act = useStableEvent(async (action: Action) => {
    if (pending.current) return;
    pending.current = true;
    setBusy(true);
    setError("");
    try {
      await onAction(action, input.current?.getText().trim() ?? "");
      close();
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "Could not save annotation");
      pending.current = false;
      setBusy(false);
    }
  });
  const submit = useStableEvent(() => {
    if (!tools && !readOnly) void act(mode);
  });
  const remove = useStableEvent(() => void act("delete"));
  const cancel = useStableEvent(() => {
    if (!pending.current) close();
  });
  const outside = useStableEvent(() => {
    if (tools || readOnly || mode === "ask") cancel();
    else submit();
  });
  const add = useCallback(() => {
      beginEdit();
      setMode("add");
    }, [beginEdit]),
    ask = useCallback(() => {
      beginEdit();
      setMode("ask");
    }, [beginEdit]);
  const copy = useStableEvent(() => {
    void copyText(passage.quote.trim()).then(
      () => setCopied(true),
      () => setError("Copy failed"),
    );
  });
  useEffect(() => {
    if (!copied) return;
    const t = setTimeout(close, 700);
    return () => clearTimeout(t);
  }, [copied, close]);
  useEffect(
    () =>
      captureGpuiKeys(
        (event) => {
          if (event.isComposing) return false;
          if (event.key === "Escape") {
            cancel();
            return true;
          }
          if (
            !tools &&
            !readOnly &&
            event.key === "Enter" &&
            !event.shiftKey &&
            !event.altKey &&
            input.current?.isFocused()
          ) {
            submit();
            return true;
          }
          return false;
        },
        tools || readOnly
          ? [{ code: "Escape", shift: false, alt: false }]
          : [
              { code: "Escape", shift: false, alt: false },
              { code: "Enter", shift: false, alt: false },
            ],
      ),
    [tools, readOnly, cancel, submit],
  );
  return (
    <View pointerEvents="box-none" style={styles.overlay}>
      {!tools && <Pressable style={styles.fill} accessible={false} onPress={outside} />}
      <View
        style={[
          styles.surface,
          !tools && styles.card,
          { ...position, opacity: size.width ? 1 : 0, maxWidth: Math.max(1, target.width - 16) },
        ]}
        onLayout={measurePanel}
        testID="annotation-panel"
      >
        {tools ? (
          <View style={styles.tools}>
            <Control id="annotation-add" label="Add to chat" onPress={add} />
            <View style={styles.divider} />
            <Control id="annotation-ask" label="Ask in new chat" onPress={ask} />
            <View style={styles.divider} />
            <Control id="annotation-copy" label="Copy selection" small onPress={copy}>
              {copied ? (
                <CheckIcon size={14} uniProps={Ink} />
              ) : (
                <CopyIcon size={14} uniProps={Ink} />
              )}
            </Control>
          </View>
        ) : (
          <>
            <View style={styles.header}>
              <Text style={styles.title} numberOfLines={1}>
                {title}
              </Text>
              <Control id="annotation-close" label="Close" small onPress={cancel}>
                <CloseIcon size={16} uniProps={Ink} />
              </Control>
            </View>
            {readOnly ? (
              <Text selectable style={styles.label}>
                {note.comment}
              </Text>
            ) : (
              <FormTextInput
                ref={input}
                autoFocus
                multiline
                editable={!busy}
                initialValue={note?.comment ?? ""}
                testID="annotation-comment"
                accessibilityLabel="Comment"
                style={styles.input}
                placeholder={
                  mode === "ask"
                    ? "Ask about this selection…"
                    : "Message to the agent about this selection…"
                }
              />
            )}
            <View style={styles.actions}>
              {note ? (
                <Control label="Delete" id="annotation-delete" onPress={remove} disabled={busy} />
              ) : (
                <Control id="annotation-cancel" label="Cancel" onPress={cancel} disabled={busy} />
              )}
              {!readOnly && (
                <Control
                  primary
                  id="annotation-submit"
                  label={submitLabel}
                  onPress={submit}
                  disabled={busy}
                />
              )}
            </View>
          </>
        )}
        {!!error && <Text style={styles.error}>{error}</Text>}
      </View>
    </View>
  );
}
const styles = StyleSheet.create((theme) => ({
  overlay: { position: "absolute", top: 0, bottom: 0, left: 0, right: 0, zIndex: 100 },
  fill: { position: "absolute", top: 0, left: 0, right: 0, bottom: 0 },
  surface: {
    position: "absolute",
    backgroundColor: theme.colors.surface1,
    borderColor: theme.colors.borderAccent,
    borderWidth: 1,
    borderRadius: 8,
    shadowColor: "#000",
    shadowOffset: { width: 0, height: 4 },
    shadowOpacity: theme.colorScheme === "dark" ? 0.2 : 0.04,
    shadowRadius: theme.colorScheme === "dark" ? 8 : 16,
  },
  tools: {
    userSelect: "none",
    flexDirection: "row",
    alignItems: "center",
    gap: 2,
    padding: 4,
    flexWrap: "wrap",
  },
  divider: {
    width: 1,
    height: 20,
    marginHorizontal: 2,
    backgroundColor: theme.colors.borderAccent,
  },
  control: {
    borderRadius: 6,
    minHeight: 28,
    paddingHorizontal: 9,
    paddingVertical: 4,
    alignItems: "center",
    justifyContent: "center",
  },
  icon: { width: 28, paddingHorizontal: 0 },
  hover: { backgroundColor: theme.colors.surface2 },
  primary: {
    paddingHorizontal: 12,
    minHeight: 32,
    borderRadius: 12,
    backgroundColor: theme.colors.accent,
  },
  disabled: { opacity: 0.5 },
  card: {
    padding: 12,
    gap: 8,
    width: 422,
    backgroundColor: theme.colors.surface0,
    borderColor: theme.colors.border,
    shadowRadius: 16,
    shadowOpacity: 0.18,
    shadowOffset: { width: 0, height: 6 },
  },
  header: { flexDirection: "row", alignItems: "center", gap: 8 },
  label: { fontSize: 14, lineHeight: 18, color: theme.colors.foreground },
  primaryLabel: { color: theme.colors.accentForeground },
  title: {
    fontSize: 14,
    lineHeight: 18,
    fontWeight: "600",
    color: theme.colors.foreground,
    flex: 1,
  },
  input: {
    minHeight: 78,
    maxHeight: 200,
    fontSize: 14,
    lineHeight: 20,
    textAlignVertical: "top",
    padding: 8,
    borderWidth: 1,
    borderColor: theme.colors.border,
    borderRadius: 6,
    color: theme.colors.foreground,
    backgroundColor: theme.colors.surface1,
  },
  actions: { flexDirection: "row", justifyContent: "flex-end", alignItems: "center", gap: 8 },
  error: { fontSize: 12, lineHeight: 16, color: theme.colors.destructive },
}));
