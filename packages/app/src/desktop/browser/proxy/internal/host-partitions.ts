import {
  getBrowserPartition,
  parseBrowserPartition,
} from "../../../../../../desktop/src/features/browser-partition";
import { DEFAULT_BROWSER_PROFILE_SLUG } from "@/desktop/browser/profiles";

/** Where the list keeps its one value. `read` resolves with null before the first `write`. */
export interface HostPartitionsStorage {
  read(): Promise<string | null>;
  write(value: string): Promise<void>;
}

/**
 * The partitions that pages of remote hosts have used. A profile that is cleared or removed takes
 * those along, of hosts that are gone too, and WebKit cannot name the ones it has.
 */
export function createHostPartitions(storage: HostPartitionsStorage) {
  let known: Promise<Set<string>> | null = null;

  async function read(): Promise<Set<string>> {
    const value: unknown = JSON.parse((await storage.read()) ?? "[]");
    const names = Array.isArray(value) ? value : [];
    return new Set(names.filter((name) => parseBrowserPartition(name)?.route === "host"));
  }

  async function load(): Promise<Set<string>> {
    known ??= read().catch(() => new Set<string>());
    return await known;
  }

  return {
    async of(profileSlug: string): Promise<string[]> {
      const partitions = [...(await load())];
      return partitions.filter((name) => parseBrowserPartition(name)?.profileSlug === profileSlug);
    },
    async remember(serverId: string, profileSlug = DEFAULT_BROWSER_PROFILE_SLUG): Promise<void> {
      const partition = getBrowserPartition({ kind: "host", serverId }, profileSlug);
      const partitions = await load();
      if (partitions.has(partition)) return;
      partitions.add(partition);
      await storage.write(JSON.stringify([...partitions]));
    },
    async forget(removed: readonly string[]): Promise<void> {
      const partitions = await load();
      for (const partition of removed) partitions.delete(partition);
      await storage.write(JSON.stringify([...partitions]));
    },
  };
}
