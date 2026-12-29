import { afterPaintScheduler, type AfterPaintScheduler } from "@/utils/after-paint-scheduler";

const waiting = new Set<() => void>();
let isScheduled = false;

function runWaiting(): void {
  isScheduled = false;
  const callbacks = [...waiting];
  waiting.clear();
  for (const callback of callbacks) callback();
}

/**
 * Runs all that is staged for a frame in one task, so the text and the caret of a key press are one
 * React commit. The input paints the key itself; each further commit only costs power.
 */
export const publicationScheduler: AfterPaintScheduler = {
  schedule: (callback) => {
    const run = () => callback();
    waiting.add(run);
    if (!isScheduled) {
      isScheduled = true;
      afterPaintScheduler.schedule(runWaiting);
    }
    return () => {
      waiting.delete(run);
    };
  },
};
