import type { PluginClientContext } from "@getpaseo/plugin/client";

export interface Passage {
  agentId: string;
  quote: string;
  anchorText: string;
  anchor: { messageId: string; role: "assistant" | "user" | "other" } | null;
  code: { language: string | null } | null;
  comment: string;
}

export interface Annotation extends Passage {
  id: string;
  status: "pending" | "sent";
  updatedAt: string;
}

export interface AnnotationStore {
  loading: Promise<void> | null;
  subscribe(listener: () => void): () => void;
  get(agentId: string): readonly Annotation[];
  pending(agentId: string): Annotation[];
  add(input: Passage): Promise<Annotation>;
  setComment(item: Annotation, comment: string): Promise<void>;
  remove(agentId: string, ids: string[]): Promise<void>;
  markSent(agentId: string, ids: string[]): Promise<void>;
}

export interface Binding {
  client: PluginClientContext;
  store: AnnotationStore;
  agents: { has(agentId: string): boolean };
  formatAnnotations(notes: Annotation[]): string;
  paragraphAfter(text: string, block: string): string;
  startNewChat(
    paseo: PluginClientContext["paseo"],
    input: { sourceAgentId: string; anchorText: string; comment: string },
  ): Promise<{ agentId: string; workspaceId: string }>;
}

export interface Delivery {
  text: string;
  accepted(): void;
  release(): void;
}
