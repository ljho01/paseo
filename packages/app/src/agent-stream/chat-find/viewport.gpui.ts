import { PixelRatio } from "react-native";
import type { ChatFindOperations } from "./model";
import type { FindPaint, FindTextTarget, FindTextTargets } from "./text-targets.gpui";
import type { ChatFindProps } from "./types";

const REVEAL_TIMEOUT_MS = 5000;
/** How long the texts of a message must stay the same ones before they are counted. */
const STABLE_FRAMES = 2;

interface ViewportInput {
  getBindings(): Pick<ChatFindProps, "viewportRef" | "revealLoadedMessage" | "visibleMessageIds">;
  targets: FindTextTargets;
  getColors(): Pick<FindPaint, "background" | "color">;
  /** What the find bar covers at the top of the viewport. */
  getClearance(): number;
}

/** Text is painted on whole device pixels, with the odd one of its leading below it. */
function floorToPixel(value: number): number {
  return Math.floor(value * PixelRatio.get()) / PixelRatio.get();
}

function nextFrame(): Promise<void> {
  return new Promise((resolve) => requestAnimationFrame(() => resolve()));
}

/** Rejects `work` as soon as the search is cancelled; a text that unmounts never answers. */
function untilAborted<T>(work: Promise<T>, signal: AbortSignal): Promise<T> {
  return new Promise((resolve, reject) => {
    const abort = () => reject(new Error("Search cancelled"));
    if (signal.aborted) {
      abort();
      return;
    }
    signal.addEventListener("abort", abort, { once: true });
    work.then(resolve, reject).finally(() => signal.removeEventListener("abort", abort));
  });
}

export function createFindViewport({
  getBindings,
  targets,
  getColors,
  getClearance,
}: ViewportInput): Pick<ChatFindOperations, "reveal" | "clear"> {
  let painted: { target: FindTextTarget; query: string } | null = null;

  function clear() {
    void painted?.target.find(painted.query, null);
    painted = null;
  }

  function topOf(target: FindTextTarget): number | null {
    const view = target.getView();
    return view ? (getBindings().viewportRef.current?.measureViewTop?.(view) ?? null) : null;
  }

  /** The texts of the message in reading order, once its rows are mounted. */
  async function mountedTexts(messageId: string, signal: AbortSignal): Promise<FindTextTarget[]> {
    const deadline = performance.now() + REVEAL_TIMEOUT_MS;
    let started = false;
    let stableFrames = 0;
    let last: FindTextTarget[] = [];
    while (performance.now() < deadline) {
      const current = getBindings();
      if (!current.visibleMessageIds.has(messageId)) {
        current.revealLoadedMessage(messageId);
      } else if (!started) {
        current.viewportRef.current?.scrollToMessage?.(messageId);
        started = true;
      } else {
        const texts = targets.of(messageId);
        const isSame = texts.length === last.length && texts.every((text) => last.includes(text));
        stableFrames = isSame && texts.length > 0 ? stableFrames + 1 : 0;
        last = texts;
        if (stableFrames >= STABLE_FRAMES) {
          const placed = texts.map((text) => ({ text, top: topOf(text) ?? 0 }));
          return placed.sort((a, b) => a.top - b.top).map(({ text }) => text);
        }
      }
      await untilAborted(nextFrame(), signal);
    }
    throw new Error("Could not reveal this match; retry");
  }

  return {
    clear,
    // The source message owns navigation; the rendered occurrence owns its position.
    async reveal(messageId, query, occurrence, signal) {
      const texts = await mountedTexts(messageId, signal);
      const answers = await untilAborted(
        Promise.all(texts.map((text) => text.find(query, null))),
        signal,
      );
      const count = answers.reduce((total, answer) => total + answer.count, 0);
      if (count === 0) return { occurrence: 0, count };
      const index = occurrence < 0 ? count - 1 : Math.min(occurrence, count - 1);
      let inText = index;
      let textIndex = 0;
      while (inText >= answers[textIndex]!.count) {
        inText -= answers[textIndex]!.count;
        textIndex += 1;
      }
      const target = texts[textIndex]!;
      clear();
      painted = { target, query };
      const answer = await untilAborted(
        target.find(query, { occurrence: inText, ...getColors() }),
        signal,
      );
      getBindings().viewportRef.current?.scrollToMessage?.(messageId, {
        signal,
        targetTop() {
          const top = topOf(target);
          return top === null ? null : top + floorToPixel(answer.top) - getClearance();
        },
      });
      return { occurrence: index, count };
    },
  };
}
