import * as FileSystem from "expo-file-system/legacy";
import {
  createExpoAttachmentFileSystem,
  type AttachmentFileSystem,
} from "@/attachments/attachment-file-system";
import { createLocalFileAttachmentStore } from "@/attachments/local-file-attachment-store";
import type { AttachmentStore } from "@/attachments/types";
import { appendFileName, pathToFileUri } from "@/attachments/utils";
import { createSharedAttachmentStore } from "@/gpui-desktop/attachments";

const DIRECTORY_NAME = "paseo-native-attachments";

export interface AttachmentPlaces {
  files: AttachmentFileSystem;
  /** The app's data folder, which only the app empties. */
  documentDirectory: string | null;
  /** Runs a command of the app's Rust services. */
  invoke(command: string, args: string): Promise<unknown>;
}

function appPlaces(): AttachmentPlaces {
  // Belongs to `packages/app/gpui`, whose dependencies the app's own type check does not load.
  const native: { invoke(command: string, args: string): Promise<string> } =
    require("../../../gpui/desktop/src/NativePaseoDesktop").default;
  return {
    files: createExpoAttachmentFileSystem(),
    documentDirectory: FileSystem.documentDirectory,
    invoke: (command, args) => native.invoke(command, args),
  };
}

async function moveFiles(files: AttachmentFileSystem, from: string, to: string): Promise<void> {
  const info = await files.getInfo(from);
  if (!info.exists) return;
  for (const name of await files.listDirectory(from)) {
    const source = appendFileName(from, name);
    await files.copy({ from: source, to: appendFileName(to, name) });
    await files.delete(source, { idempotent: true });
  }
  await files.delete(from, { idempotent: true });
}

/**
 * Drafts keep their attachments for as long as they last, and macOS may empty the caches folder at
 * any time, so the files are kept with the app's data. Files found in the caches folder are moved
 * there, and metadata that still names a file in the old place reads it from the new one.
 */
export async function createNativeFileAttachmentStore(
  { files, documentDirectory, invoke }: AttachmentPlaces = appPlaces(),
): Promise<AttachmentStore> {
  const from = `${files.cacheDirectory}${DIRECTORY_NAME}/`;
  const to = `${documentDirectory}${DIRECTORY_NAME}/`;
  try {
    await moveFiles(files, from, to);
  } catch (error) {
    console.warn("[Attachments] Failed to move files out of the caches folder:", error);
  }

  const current = (uri: string) => (uri.startsWith(from) ? `${to}${uri.slice(from.length)}` : uri);
  const store = createLocalFileAttachmentStore({
    storageType: "native-file",
    baseDirectoryName: DIRECTORY_NAME,
    fileSystem: {
      ...files,
      cacheDirectory: documentDirectory,
      getInfo: (uri) => files.getInfo(current(uri)),
      copy: (input) => files.copy({ from: current(input.from), to: input.to }),
      readAsBase64: (uri) => files.readAsBase64(current(uri)),
      readBytes: (uri) => files.readBytes(current(uri)),
      delete: (uri, options) => files.delete(current(uri), options),
    },
    resolvePreviewUrl: async (attachment) => current(pathToFileUri(attachment.storageKey)),
  });
  return createSharedAttachmentStore({ store, directoryUri: documentDirectory && to, invoke });
}
