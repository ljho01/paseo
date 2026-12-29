import { useCallback, useRef, useState } from "react";
import type { StoreApi } from "zustand/vanilla";
import { useStableEvent } from "@/hooks/use-stable-event";
import { copyToClipboard } from "@/utils/copy-to-clipboard";
import { selectAllSource, selectCellSource, selectedSourceText } from "../hit-testing";
import {
  hasPointerDragStarted,
  lineSelectionForDrag,
  wordSelectionForDrag,
  type LineAtPosition,
  type WordAtPosition,
} from "../pointer-gesture";
import { useCopySourceText } from "../source-context-menu";
import type { DiffDocumentModel, DiffHit, DiffSelection } from "../types";
import { wordRangeAtOffset } from "../word-boundaries";

export type DiffCellHit = Extract<DiffHit, { kind: "cell" }>;

/** What is painted over the document, apart from the model because it changes with every move. */
export interface DiffMarks {
  selection: DiffSelection | null;
  hasSelectedText: boolean;
  /** The file whose header is under the pointer. */
  activePath: string | null;
}

interface Drag {
  anchor: DiffSelection["anchor"];
  startX: number;
  startY: number;
  moved: boolean;
  dismissSelectionOnClick: boolean;
  granularity:
    | { kind: "character" }
    | { kind: "word"; anchor: WordAtPosition }
    | { kind: "line"; anchor: LineAtPosition };
}

/** Selecting source text with the mouse and the keyboard, as the web surface does. */
export function useDiffSelection(input: {
  modelRef: { current: DiffDocumentModel };
  marks: StoreApi<DiffMarks>;
}) {
  const { modelRef, marks } = input;
  const dragRef = useRef<Drag | null>(null);
  const [hasSelectedText, setHasSelectedText] = useState(false);
  const [contextHit, setContextHit] = useState<DiffCellHit | null>(null);

  const setSelection = useStableEvent((selection: DiffSelection | null) => {
    const hasText = selection !== null && selectedSourceText(modelRef.current, selection) !== "";
    marks.setState({ selection, hasSelectedText: hasText });
    setHasSelectedText(hasText);
  });
  const clear = useCallback(() => {
    dragRef.current = null;
    setSelection(null);
  }, [setSelection]);

  const cellAt = (hit: DiffCellHit) => {
    const row = modelRef.current.rows[hit.position.rowIndex];
    return row?.kind === "line" ? row.cells[hit.position.cellIndex] : null;
  };
  const wordAt = (hit: DiffCellHit): WordAtPosition | null => {
    const cell = cellAt(hit);
    return cell
      ? {
          position: { ...hit.position, sourceOffset: hit.graphemeOffset },
          word: wordRangeAtOffset(cell.content, hit.graphemeOffset),
        }
      : null;
  };
  const lineAt = (hit: DiffCellHit): LineAtPosition | null => {
    const cell = cellAt(hit);
    return cell ? { position: hit.position, end: cell.content.length } : null;
  };

  const press = useStableEvent(
    (hit: DiffHit | null, point: { x: number; y: number }, clickCount: number) => {
      const hadSelection = marks.getState().selection !== null;
      dragRef.current = null;
      if (hit?.kind !== "cell") {
        if (hadSelection) setSelection(null);
        return;
      }
      const drag: Drag = {
        anchor: hit.position,
        startX: point.x,
        startY: point.y,
        moved: false,
        dismissSelectionOnClick: hadSelection,
        granularity: { kind: "character" },
      };
      dragRef.current = drag;
      const word = clickCount === 2 ? wordAt(hit) : null;
      const line = clickCount >= 3 ? lineAt(hit) : null;
      if (word) {
        drag.granularity = { kind: "word", anchor: word };
        drag.dismissSelectionOnClick = false;
        setSelection(wordSelectionForDrag({ anchor: word, focus: word }));
      } else if (line) {
        drag.granularity = { kind: "line", anchor: line };
        drag.dismissSelectionOnClick = false;
        setSelection(lineSelectionForDrag({ anchor: line, focus: line }));
      } else {
        setSelection({ anchor: hit.position, focus: hit.position });
      }
    },
  );

  const move = useStableEvent((hit: DiffHit | null, point: { x: number; y: number }) => {
    const drag = dragRef.current;
    if (!drag) return;
    drag.moved = dragHasStarted(drag, point);
    if (hit?.kind !== "cell") return;
    if (drag.granularity.kind === "word") {
      const focus = wordAt(hit);
      if (focus) setSelection(wordSelectionForDrag({ anchor: drag.granularity.anchor, focus }));
    } else if (drag.granularity.kind === "line") {
      const focus = lineAt(hit);
      if (focus) setSelection(lineSelectionForDrag({ anchor: drag.granularity.anchor, focus }));
    } else {
      setSelection({ anchor: drag.anchor, focus: hit.position });
    }
  });

  const release = useStableEvent((point: { x: number; y: number }) => {
    const drag = dragRef.current;
    dragRef.current = null;
    if (drag?.dismissSelectionOnClick && !dragHasStarted(drag, point)) setSelection(null);
  });

  const cancel = useCallback(() => {
    dragRef.current = null;
  }, []);

  const selectAll = useStableEvent(() => {
    const preferred = contextHit?.position ?? marks.getState().selection?.focus;
    setSelection(selectAllSource(modelRef.current, preferred));
  });
  const selectedText = useCallback(() => {
    const { selection } = marks.getState();
    return selection ? selectedSourceText(modelRef.current, selection) : "";
  }, [marks, modelRef]);
  const runCommand = useStableEvent((command: string) => {
    if (command === "copy") void copyToClipboard(selectedText());
    else if (command === "selectAll") selectAll();
    else if (command === "clearSelection") setSelection(null);
  });

  // A menu that opens without a press is about no line.
  const forgetMenuLine = useCallback(() => setContextHit(null), []);
  const writeSourceText = useCopySourceText();
  const copy = useCallback(() => writeSourceText(selectedText()), [selectedText, writeSourceText]);
  const copyLine = useCallback(() => {
    if (!contextHit) return;
    const line = selectCellSource(modelRef.current, contextHit.position);
    writeSourceText(selectedSourceText(modelRef.current, line));
  }, [contextHit, modelRef, writeSourceText]);

  return {
    press,
    move,
    release,
    cancel,
    clear,
    runCommand,
    /** Says which line the context menu is about to open on. */
    prepareMenu: setContextHit,
    menu: {
      canCopy: hasSelectedText,
      canCopyLine: contextHit !== null,
      onCopy: copy,
      onCopyLine: copyLine,
      onSelectAll: selectAll,
      onClose: forgetMenuLine,
    },
  };
}

function dragHasStarted(drag: Drag, point: { x: number; y: number }): boolean {
  return hasPointerDragStarted({
    startX: drag.startX,
    startY: drag.startY,
    x: point.x,
    y: point.y,
    alreadyDragging: drag.moved,
  });
}
