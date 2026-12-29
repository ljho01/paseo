import { DaemonConnectionError } from "@getpaseo/client/internal/daemon-client";

import { retainAttachmentForGarbageCollection } from "@/attachments/gc-retention";
import { i18n } from "@/i18n/i18next";
import type { Delivery as AnnotationDelivery } from "@/plugins/annotations/contract";

export type AgentInputSubmitResult = "noop" | "queued" | "submitted" | "failed";

function collectManagedAttachmentIds(attachments: readonly unknown[]): string[] {
  const ids: string[] = [];
  for (const attachment of attachments) {
    if (typeof attachment !== "object" || attachment === null || !("kind" in attachment)) {
      continue;
    }
    if (
      attachment.kind === "image" &&
      "metadata" in attachment &&
      typeof attachment.metadata === "object" &&
      attachment.metadata !== null &&
      "id" in attachment.metadata &&
      typeof attachment.metadata.id === "string"
    ) {
      ids.push(attachment.metadata.id);
      continue;
    }
    if (
      attachment.kind === "browser_element" &&
      "attachment" in attachment &&
      typeof attachment.attachment === "object" &&
      attachment.attachment !== null &&
      "screenshot" in attachment.attachment &&
      typeof attachment.attachment.screenshot === "object" &&
      attachment.attachment.screenshot !== null &&
      "id" in attachment.attachment.screenshot &&
      typeof attachment.attachment.screenshot.id === "string"
    ) {
      ids.push(attachment.attachment.screenshot.id);
    }
  }
  return ids;
}

export interface AgentInputSubmitActionInput<TAttachment> {
  message: string;
  attachments: TAttachment[];
  hasExternalContent?: boolean;
  allowEmptySubmit?: boolean;
  submitBehavior?: "clear" | "preserve-and-lock";
  forceSend?: boolean;
  isAgentRunning: boolean;
  canSubmit: boolean;
  /** Only the manual chat path supplies this. The draft never owns the appended text. */
  prepareAnnotations?: (text: string) => AnnotationDelivery | null;
  /** Resolves once the host has the message in its queue. */
  queueMessage: (input: { message: string; attachments: TAttachment[] }) => Promise<void>;
  submitMessage: (input: { message: string; attachments: TAttachment[] }) => Promise<void>;
  clearDraft: (lifecycle: "sent" | "abandoned") => void;
  setUserInput: (text: string) => void;
  setAttachments: (attachments: TAttachment[]) => void;
  getDraftRevision: () => number;
  setSendError: (message: string | null) => void;
  setIsProcessing: (isProcessing: boolean) => void;
  onSubmitError?: (error: unknown) => void;
  failedToSendMessage?: string;
}

export async function submitAgentInput<TAttachment>(
  input: AgentInputSubmitActionInput<TAttachment>,
): Promise<AgentInputSubmitResult> {
  const trimmedMessage = input.message.trim();
  if (
    !trimmedMessage &&
    input.attachments.length === 0 &&
    !input.hasExternalContent &&
    !input.allowEmptySubmit
  ) {
    return "noop";
  }

  if (!input.canSubmit) {
    return "noop";
  }

  // Retain local attachment files before clearing the draft so scheduled GC cannot
  // delete them while delivery is in flight (especially queued sends that add no
  // timeline row) or before a failed send restores them to the composer.
  const releaseAttachments = collectManagedAttachmentIds(input.attachments).map((id) =>
    retainAttachmentForGarbageCollection(id),
  );

  try {
    return await deliverAgentInput(input, trimmedMessage);
  } finally {
    for (const release of releaseAttachments) {
      release();
    }
  }
}

async function deliverAgentInput<TAttachment>(
  input: AgentInputSubmitActionInput<TAttachment>,
  trimmedMessage: string,
): Promise<AgentInputSubmitResult> {
  const attachments = input.attachments;
  const shouldQueue = input.isAgentRunning && !input.forceSend;
  const shouldClearOnSubmit = input.submitBehavior !== "preserve-and-lock";

  // Clear immediately so the submitted timeline row and composer state stay in sync.
  if (shouldClearOnSubmit) {
    input.setUserInput("");
    input.setAttachments([]);
  }
  const submittedRevision = shouldClearOnSubmit ? input.getDraftRevision() : null;
  input.setSendError(null);
  input.setIsProcessing(true);

  let annotations: AnnotationDelivery | null = null;
  try {
    const deliver = shouldQueue ? input.queueMessage : input.submitMessage;
    if (input.prepareAnnotations && trimmedMessage && !trimmedMessage.startsWith("/")) {
      annotations = input.prepareAnnotations(trimmedMessage);
    }
    await deliver({ message: annotations?.text ?? trimmedMessage, attachments });
    if (!shouldClearOnSubmit || input.getDraftRevision() === submittedRevision) {
      input.clearDraft("sent");
    }
    input.setIsProcessing(false);
  } catch (error) {
    annotations?.release();
    input.onSubmitError?.(error);
    if (shouldClearOnSubmit && input.getDraftRevision() === submittedRevision) {
      input.setUserInput(annotations ? input.message : trimmedMessage);
      input.setAttachments(attachments);
    }
    input.setSendError(describeSendError(error, input.failedToSendMessage));
    input.setIsProcessing(false);
    return "failed";
  }
  annotations?.accepted();
  return shouldQueue ? "queued" : "submitted";
}

function describeSendError(error: unknown, fallback?: string): string {
  if (error instanceof DaemonConnectionError && error.code === "DAEMON_CONNECTION_LOST") {
    return i18n.t("composer.errors.sendConnectionLost");
  }
  return error instanceof Error
    ? error.message
    : (fallback ?? i18n.t("composer.errors.failedToSend"));
}
