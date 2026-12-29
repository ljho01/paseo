import type { AttachmentStore } from "@/attachments/types";
import { fileUriToPath, generateAttachmentId } from "@/attachments/utils";

/**
 * The attachments of a window that shares their folder with others. The app's Rust services know
 * what each window needs, and delete a file only when none does: `services/attachments.rs`.
 */
export function createSharedAttachmentStore(input: {
  /** Keeps the files. */
  store: AttachmentStore;
  directoryUri: string | null;
  invoke(command: string, args: string): Promise<unknown>;
}): AttachmentStore {
  const { store, directoryUri } = input;
  let order = 0;

  async function tell(command: string, args: object): Promise<void> {
    order += 1;
    await input.invoke(command, JSON.stringify({ ...args, order }));
  }
  const markUsed = (id: string) => tell("attachment_used", { id });

  return {
    ...store,
    async save(attachment) {
      const id = attachment.id ?? generateAttachmentId();
      await tell("attachment_write_started", { id });
      try {
        return await store.save({ ...attachment, id });
      } finally {
        await tell("attachment_write_ended", { id });
      }
    },
    async find(attachment) {
      await markUsed(attachment.id);
      return (await store.find?.(attachment)) ?? null;
    },
    async encodeBase64(request) {
      await markUsed(request.attachment.id);
      return store.encodeBase64(request);
    },
    async readBytes(request) {
      await markUsed(request.attachment.id);
      return store.readBytes(request);
    },
    async resolvePreviewUrl(request) {
      await markUsed(request.attachment.id);
      return store.resolvePreviewUrl(request);
    },
    async delete(request) {
      await tell("attachment_deleted", { id: request.attachment.id });
      await store.delete(request);
    },
    async garbageCollect({ referencedIds }) {
      if (!directoryUri) return;
      await tell("attachments_collect", {
        directory: fileUriToPath(directoryUri),
        referencedIds: [...referencedIds],
      });
    },
  };
}
