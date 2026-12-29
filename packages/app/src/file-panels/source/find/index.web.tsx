import { useCallback, useMemo, useRef, useSyncExternalStore, type RefObject } from "react";
import type { EditorView } from "@codemirror/view";
import { View } from "react-native";
import { StyleSheet } from "react-native-unistyles";
import { useTranslation } from "react-i18next";
import { PaneFind, type PaneFindHandle } from "@/pane-find";
import { usePaneFocus } from "@/panels/pane-context";
import { useRetainedPanelActive } from "@/components/retained-panel";
import { useTerminalFindShortcut as useFindShortcut } from "@/terminal/find/terminal-find-shortcut";
import type { FileFindModel } from "./model.web";
import { FindWidgetFrame } from "./widget";

export { FileFindModel } from "./model.web";

export function FileFind({
  model,
  editor,
}: {
  model: FileFindModel;
  editor: RefObject<EditorView | null>;
}) {
  const { t } = useTranslation();
  const state = useSyncExternalStore(model.subscribe, model.getSnapshot, model.getSnapshot);
  const widget = useRef<PaneFindHandle>(null);
  const { isInteractive } = usePaneFocus();
  const active = useRetainedPanelActive();
  const openFind = useCallback(() => {
    model.open(editor.current);
    widget.current?.focus();
    return true;
  }, [editor, model]);
  useFindShortcut({ active: isInteractive && active, onShortcut: openFind });

  const replace = useMemo(
    () =>
      state.readOnly
        ? undefined
        : {
            value: state.replacement,
            onChange: model.setReplacement,
            onReplace: model.replace,
            onReplaceAll: model.replaceAll,
          },
    [model, state.readOnly, state.replacement],
  );
  if (!state.open) return null;
  const total = `${state.total}${state.limited ? "+" : ""}`;
  let status = "";
  if (state.query) {
    if (state.total === 0) status = t("paneFind.noMatches");
    else if (state.current) status = t("paneFind.position", { current: state.current, total });
    else status = t("paneFind.total", { total });
  }
  return (
    <View
      style={[styles.overlay, state.placement === "top" ? styles.overlayTop : styles.overlayBottom]}
      pointerEvents="box-none"
    >
      <FindWidgetFrame model={model} style={styles.widget}>
        <PaneFind
          ref={widget}
          query={state.query}
          status={status}
          canNavigate={state.total > 0}
          onQueryChange={model.setSearch}
          onNext={model.next}
          onPrevious={model.previous}
          onClose={model.close}
          replace={replace}
        />
      </FindWidgetFrame>
    </View>
  );
}

const styles = StyleSheet.create((theme) => ({
  // The widget floats over the content; the model flips the corner when it would
  // otherwise sit on top of the active match.
  overlay: {
    position: "absolute",
    left: theme.spacing[2],
    right: theme.spacing[2],
    alignItems: "flex-end",
    zIndex: 1,
  },
  // Bounds the widget to the pane; PaneFind's own maxWidth resolves against this.
  widget: { maxWidth: "100%" },
  overlayTop: { top: theme.spacing[2] },
  overlayBottom: { bottom: theme.spacing[2] },
}));
