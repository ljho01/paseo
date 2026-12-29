import { describe, expect, it } from "vitest";
import { createTestAttachmentFileSystem } from "@/attachments/test-attachment-file-system";
import { createNativeFileAttachmentStore } from "./native-file-attachment-store.gpui";

const FORMER = "file:///Caches/paseo-native-attachments/";
const KEPT = "file:///Application Support/paseo-native-attachments/";
const PNG = new Uint8Array([1, 2, 3]);

function createPlaces() {
  return {
    files: createTestAttachmentFileSystem({ cacheDirectory: "file:///Caches/" }),
    documentDirectory: "file:///Application Support/",
    invoke: async () => null,
  };
}

describe("native file attachment store (GPUI)", () => {
  it("keeps files with the app's data", async () => {
    const places = createPlaces();
    const store = await createNativeFileAttachmentStore(places);

    const attachment = await store.save({
      id: "image",
      fileName: "image.png",
      source: { kind: "bytes", bytes: PNG },
    });

    expect([...places.files.files.keys()]).toEqual([`${KEPT}image.png`]);
    await expect(store.resolvePreviewUrl({ attachment })).resolves.toBe(`${KEPT}image.png`);
  });

  it("moves files out of the caches folder and still finds them for an older draft", async () => {
    const places = createPlaces();
    places.files.setDirectory(FORMER);
    places.files.setFile(`${FORMER}100%25.png`, PNG);
    const store = await createNativeFileAttachmentStore(places);

    expect([...places.files.files.keys()]).toEqual([`${KEPT}100%25.png`]);
    const attachment = await store.find?.({
      id: "100%",
      mimeType: "image/png",
      storageKey: "/Caches/paseo-native-attachments/100%.png",
    });
    expect(attachment).toMatchObject({ byteSize: PNG.byteLength });
    await expect(store.readBytes({ attachment: attachment! })).resolves.toEqual(PNG);
    await expect(store.resolvePreviewUrl({ attachment: attachment! })).resolves.toBe(
      `${KEPT}100%25.png`,
    );
  });

  it("works when the files cannot be moved", async () => {
    const places = createPlaces();
    places.files.setDirectory(FORMER);
    places.files.setFile(`${FORMER}image.png`, PNG);
    const store = await createNativeFileAttachmentStore({
      ...places,
      files: {
        ...places.files,
        async copy() {
          throw new Error("disk full");
        },
      },
    });

    await expect(
      store.save({ id: "new", fileName: "new.png", source: { kind: "bytes", bytes: PNG } }),
    ).resolves.toMatchObject({ id: "new" });
  });
});
