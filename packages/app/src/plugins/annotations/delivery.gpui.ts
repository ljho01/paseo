import { getBinding } from "./session";
import type { Annotation, AnnotationStore, Delivery } from "./contract";

// An extra Return while an acknowledgement is in flight must not attach the same notes twice.
const claimed = new WeakMap<AnnotationStore, Set<Annotation>>();

export function prepareAnnotations(
  serverId: string,
  agentId: string | null | undefined,
  text: string,
): Delivery | null {
  const binding = getBinding(serverId);
  if (
    !agentId ||
    !binding ||
    !text.trim() ||
    text.trimStart().startsWith("/") ||
    !binding.agents.has(agentId)
  )
    return null;
  const { store, formatAnnotations, paragraphAfter } = binding;
  const held = claimed.get(store) ?? new Set<Annotation>();
  const notes = store
    .pending(agentId)
    .filter((note) => note.agentId === agentId && !held.has(note));
  if (notes.length === 0) return null;
  const outgoing = text + paragraphAfter(text, formatAnnotations(notes));
  claimed.set(store, held);
  for (const note of notes) held.add(note);
  let settled = false;
  const release = () => {
    if (settled) return;
    settled = true;
    for (const note of notes) held.delete(note);
  };
  return {
    text: outgoing,
    release,
    accepted() {
      if (settled) return;
      release();
      if (getBinding(serverId) !== binding) return;
      const pending = new Set(store.pending(agentId));
      const ids = notes.filter((note) => pending.has(note)).map((note) => note.id);
      if (ids.length)
        void store
          .markSent(agentId, ids)
          .catch(() => console.warn("[annotations] Could not mark delivered annotations sent"));
    },
  };
}
