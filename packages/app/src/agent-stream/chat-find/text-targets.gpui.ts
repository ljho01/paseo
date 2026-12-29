import { createContext, useContext, useLayoutEffect } from "react";
import type { View } from "react-native";

export interface FindPaint {
  /** The occurrence inside this text; negative paints none. */
  occurrence: number;
  background: string;
  color: string;
}

export interface FindAnswer {
  count: number;
  /** Where the painted occurrence lies in the text's view. */
  top: number;
}

/** One mounted text of a message. Only the view that draws a text knows what it shows. */
export interface FindTextTarget {
  getView(): View | null;
  find(query: string, paint: FindPaint | null): Promise<FindAnswer>;
}

export class FindTextTargets {
  private byMessageId = new Map<string, Set<FindTextTarget>>();

  add(messageId: string, target: FindTextTarget): () => void {
    const targets = this.byMessageId.get(messageId) ?? new Set();
    this.byMessageId.set(messageId, targets.add(target));
    return () => {
      targets.delete(target);
      if (targets.size === 0 && this.byMessageId.get(messageId) === targets) {
        this.byMessageId.delete(messageId);
      }
    };
  }

  of(messageId: string): FindTextTarget[] {
    return [...(this.byMessageId.get(messageId) ?? [])];
  }
}

export const FindTextTargetsContext = createContext<FindTextTargets | null>(null);

/** Set around the text of an assistant message, so tool details inside a chat stay unsearched. */
export const MessageTextContext = createContext<string | null>(null);

export function useFindTextTarget(messageId: string | null, target: FindTextTarget): void {
  const targets = useContext(FindTextTargetsContext);
  useLayoutEffect(() => {
    if (!targets || messageId === null) return;
    return targets.add(messageId, target);
  }, [messageId, target, targets]);
}
