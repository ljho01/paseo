import { expect, it } from "vitest";
import type { AttachmentMetadata, AttachmentStore } from "@/attachments/types";
import { createSharedAttachmentStore } from "./attachments";

const IMAGE: AttachmentMetadata = {
  id: "image",
  mimeType: "image/png",
  storageType: "native-file",
  storageKey: "/cache/attachments/image.png",
  createdAt: 0,
};

function setup() {
  const log: string[] = [];
  const store: AttachmentStore = {
    storageType: "native-file",
    async save({ id = "none" }) {
      log.push(`save ${id}`);
      if (id === "fails") throw new Error("The disk is full");
      return { ...IMAGE, id };
    },
    async find({ id }) {
      log.push(`find ${id}`);
      return null;
    },
    encodeBase64: async () => "",
    async readBytes({ attachment }) {
      log.push(`read ${attachment.id}`);
      return new Uint8Array();
    },
    resolvePreviewUrl: async () => "",
    async delete({ attachment }) {
      log.push(`delete ${attachment.id}`);
    },
    garbageCollect: async () => void log.push("collect here"),
  };
  const shared = createSharedAttachmentStore({
    store,
    directoryUri: "file:///cache/my%20attachments/",
    invoke: async (command, args) => void log.push(`${command} ${args}`),
  });
  return { shared, log };
}

it("tells which files the window uses before it uses them", async () => {
  const { shared, log } = setup();

  await shared.save({ id: "image", source: { kind: "bytes", bytes: new Uint8Array(1) } });
  await shared.readBytes({ attachment: IMAGE });
  await shared.delete({ attachment: IMAGE });

  expect(log).toEqual([
    'attachment_write_started {"id":"image","order":1}',
    "save image",
    'attachment_write_ended {"id":"image","order":2}',
    'attachment_used {"id":"image","order":3}',
    "read image",
    'attachment_deleted {"id":"image","order":4}',
    "delete image",
  ]);
});

it("tells the end of a write that failed", async () => {
  const { shared, log } = setup();

  const save = shared.save({ id: "fails", source: { kind: "file_uri", uri: "/a.png" } });

  await expect(save).rejects.toThrow("The disk is full");
  expect(log.at(-1)).toBe('attachment_write_ended {"id":"fails","order":2}');
});

it("leaves it to the app which files no window needs", async () => {
  const { shared, log } = setup();

  await shared.garbageCollect({ referencedIds: new Set(["a", "b"]) });

  expect(log).toEqual([
    'attachments_collect {"directory":"/cache/my attachments/","referencedIds":["a","b"],"order":1}',
  ]);
});
