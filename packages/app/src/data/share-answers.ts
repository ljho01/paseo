import { replaceEqualDeep } from "@tanstack/react-query";

/**
 * Structural sharing for what hosts answer. Every answer has a request id of its own, so without
 * this a status that was read again and says the same would render everything that shows it.
 */
export function shareAnswers(previous: unknown, next: unknown): unknown {
  const shared = replaceEqualDeep(previous, next);
  return saysTheSame(previous, shared) ? previous : shared;
}

/** `shared` holds the very parts of `previous` that did not change. */
function saysTheSame(previous: unknown, shared: unknown): boolean {
  if (previous === shared) return true;
  if (!isAnswer(previous) || !isAnswer(shared)) return false;
  const keys = Object.keys(shared);
  return (
    keys.length === Object.keys(previous).length &&
    keys.every((key) => key === "requestId" || saysTheSame(previous[key], shared[key]))
  );
}

function isAnswer(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && "requestId" in value;
}
