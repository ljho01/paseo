import type { DesktopDialogBridge } from "@/desktop/host";
import { RASTER_IMAGE_FILE_EXTENSIONS, resolveRasterImageMimeType } from "@/attachments/file-types";
import { getFileNameFromPath } from "@/attachments/utils";
import { i18n } from "@/i18n/i18next";
import type { PickedImageAttachmentInput } from "./image-attachment-picker";

function normalizeDesktopDialogSelection(selection: string | string[] | null): string[] {
  if (!selection) {
    return [];
  }
  return Array.isArray(selection) ? selection : [selection];
}

export async function pickImagesWithDesktopDialog(
  dialog: DesktopDialogBridge | null | undefined,
): Promise<PickedImageAttachmentInput[]> {
  const options = {
    directory: false,
    multiple: true,
    filters: [
      {
        name: i18n.t("imageAttachmentPicker.dialogFilterName"),
        extensions: RASTER_IMAGE_FILE_EXTENSIONS,
      },
    ],
    title: i18n.t("imageAttachmentPicker.dialogTitle"),
  };

  const dialogOpen = dialog?.open;
  if (typeof dialogOpen !== "function") {
    throw new Error("Desktop dialog API is not available.");
  }

  return normalizeDesktopDialogSelection(await dialogOpen(options)).map((path) => {
    const mimeType = resolveRasterImageMimeType({ path });
    if (!mimeType) {
      throw new Error(`Unsupported image type for '${path}'.`);
    }
    return {
      source: { kind: "file_uri" as const, uri: path },
      mimeType,
      fileName: getFileNameFromPath(path),
    };
  });
}
