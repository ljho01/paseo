// Rust writes, because the app has a file for each key and its windows share them.
import { promises as fs, paths } from "@react-native-gpui/fs";
import Desktop from "../desktop/src/NativePaseoDesktop";

let writes = Promise.resolve();
const directory = () => `${paths.appData}/paseo-gpui/storage`;
const filename = (key) => `${directory()}/${Desktop.sha256(key)}.json`;
async function read(key) {
  try {
    return JSON.parse(await fs.readFile(filename(key), "utf8")).value;
  } catch (error) {
    if (error.code === "ENOENT") return null;
    throw error;
  }
}
function mutate(operation) {
  const result = writes.then(operation);
  writes = result.catch(() => {});
  return result;
}
/** Calls `listener` with what another window has stored under `key`, or null once it is removed. */
export function onStoredElsewhere(key, listener) {
  Desktop.onStorageChanged((change) => {
    if (change.key === key) listener(change.value);
  });
  Desktop.watchStorage(key);
}
/** Resolves when everything stored so far is on disk. */
export function writesSettled() {
  return writes;
}
async function keys() {
  let entries;
  try {
    entries = await fs.readdir(directory());
  } catch (error) {
    if (error.code === "ENOENT") return [];
    throw error;
  }
  return Promise.all(
    entries
      .filter((name) => name.endsWith(".json"))
      .map(async (name) => JSON.parse(await fs.readFile(`${directory()}/${name}`, "utf8")).key),
  );
}
const storage = {
  async getItem(key) {
    await writes;
    return read(key);
  },
  setItem(key, value) {
    return mutate(() => Desktop.store(key, value));
  },
  removeItem(key) {
    return mutate(() => Desktop.store(key, null));
  },
  async getAllKeys() {
    await writes;
    return keys();
  },
  async multiGet(items) {
    await writes;
    return Promise.all(items.map(async (key) => [key, await read(key)]));
  },
  multiSet(items) {
    return mutate(async () => {
      for (const [key, value] of items) await Desktop.store(key, value);
    });
  },
  multiRemove(items) {
    return mutate(async () => {
      for (const key of items) await Desktop.store(key, null);
    });
  },
  clear() {
    return mutate(() => Desktop.clearStorage());
  },
};
export default storage;
