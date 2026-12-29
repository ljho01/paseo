import { useContext, useState, type RefObject } from "react";
import { processColor, type NativeSyntheticEvent, type View } from "react-native";
import codegenNativeCommands from "react-native/Libraries/Utilities/codegenNativeCommands";
import {
  MessageTextContext,
  useFindTextTarget,
  type FindAnswer,
  type FindTextTarget,
} from "./text-targets.gpui";

interface FindResultEvent {
  request: number;
  count: number;
  top: number;
}

// `find` is a command of the desktop engine only, so it is not in the component's spec.
const Commands = codegenNativeCommands<{
  find(
    view: View,
    request: number,
    query: string,
    occurrence: number,
    background: number,
    color: number,
  ): void;
}>({ supportedCommands: ["find"] });

interface MarkdownFind {
  target: FindTextTarget;
  props: {
    ref: RefObject<View | null>;
    onFindResult: (event: NativeSyntheticEvent<FindResultEvent>) => void;
  };
}

function createMarkdownFind(): MarkdownFind {
  const ref: RefObject<View | null> = { current: null };
  const pending = new Map<number, (answer: FindAnswer) => void>();
  let lastRequest = 0;
  return {
    target: {
      getView: () => ref.current,
      find(query, paint) {
        return new Promise((resolve) => {
          const view = ref.current;
          if (!view) {
            resolve({ count: 0, top: 0 });
            return;
          }
          lastRequest += 1;
          pending.set(lastRequest, resolve);
          Commands.find(
            view,
            lastRequest,
            query,
            paint?.occurrence ?? -1,
            Number(processColor(paint?.background) ?? 0),
            Number(processColor(paint?.color) ?? 0),
          );
        });
      },
    },
    props: {
      ref,
      onFindResult({ nativeEvent }) {
        pending.get(nativeEvent.request)?.({ count: nativeEvent.count, top: nativeEvent.top });
        pending.delete(nativeEvent.request);
      },
    },
  };
}

export function useMarkdownFindProps(): object | undefined {
  const messageId = useContext(MessageTextContext);
  const [find] = useState(createMarkdownFind);
  useFindTextTarget(messageId, find.target);
  return messageId === null ? undefined : find.props;
}
