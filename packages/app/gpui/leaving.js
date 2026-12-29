import { TurboModuleRegistry } from "react-native";
import { reloadActiveBrowser } from "../src/desktop/browser/host.gpui";
import { applyPersistedDraftStorageUpdate, saveDraftsNow } from "../src/stores/draft-store";
import { onStoredElsewhere, writesSettled } from "./adapters/async-storage";
import Desktop from "./desktop/src/NativePaseoDesktop";

/** Saves the words typed last, and waits for what is already on its way to the disk. */
async function save() {
  await saveDraftsNow();
  await writesSettled();
}

/** Shows what is typed in another window, as the draft store does in a browser. */
export function shareDrafts() {
  onStoredElsewhere("paseo-drafts", applyPersistedDraftStorageUpdate);
}

/** For the end of the app, and of this window. */
export function saveOnQuit() {
  Desktop.onWillQuit(() => {
    void save().finally(() => Desktop.readyToQuit());
  });
  Desktop.waitForSavingOnQuit();
}

/** Electron's Reload: the page of the focused browser tab, or else the whole app. */
export async function reload({ ignoreCache }) {
  if (reloadActiveBrowser({ ignoreCache })) return;
  await save();
  TurboModuleRegistry.getEnforcing("DevMenu").reload();
}
