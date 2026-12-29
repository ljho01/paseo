import type { ReplicaSqliteTransaction } from "./row-store-sqlite";
import type { ReplicaRow, ReplicaRowChanges, ReplicaRowKind } from "./row-store";
import { REPLICA_SINGLETON_ROW_ID } from "./row-store-schema";

const DIRECTORY_KINDS: readonly ReplicaRowKind[] = ["agent", "workspace", "project", "checkpoint"];
const KEY_PREFIX = "directory_revision:";

const READ_REVISIONS_SQL = `
  SELECT rows.server_id AS server_id, meta.value AS revision FROM rows
  LEFT JOIN meta ON meta.key = '${KEY_PREFIX}' || rows.server_id
  WHERE rows.kind = 'checkpoint' AND rows.id = '${REPLICA_SINGLETON_ROW_ID}'
`;

export interface StoredDirectoryRevision {
  server_id: string;
  revision: string | null;
}

export interface SharedDirectory {
  /**
   * What tells the revision that a whole directory was read at, or null when the kinds are not a
   * whole one. Read it before the rows: rows that are newer than their revision are safe.
   */
  revisionQuery(
    serverId: string,
    kinds: readonly ReplicaRowKind[],
  ): { sql: string; params: string[] } | null;
  observe(serverId: string, stored: readonly StoredDirectoryRevision[]): void;
  /** Rejects what another window's writes have overtaken, and marks the rest as a new revision. */
  prepareWrite(
    transaction: ReplicaSqliteTransaction,
    changes: ReplicaRowChanges,
    baselines: ReadonlySet<string>,
  ): Promise<{ accepted: ReplicaRowChanges; commit: () => void }>;
  renameHost(
    transaction: ReplicaSqliteTransaction,
    oldServerId: string,
    newServerId: string,
  ): Promise<void>;
}

/**
 * Keeps the windows of one app from publishing a directory that lacks what another one wrote. The
 * rule is the one of the IndexedDB store, which the tabs of a browser share: `row-store.web.ts`.
 */
export function createSharedDirectory(): SharedDirectory {
  const observed = new Map<string, string>();

  function setObserved(serverId: string, revision: string | undefined): void {
    if (revision === undefined) observed.delete(serverId);
    else observed.set(serverId, revision);
  }

  async function storeRevision(
    transaction: ReplicaSqliteTransaction,
    serverId: string,
    revision: string,
  ): Promise<void> {
    await transaction.run(
      `INSERT INTO meta (key, value) VALUES (?, ?)
       ON CONFLICT (key) DO UPDATE SET value = excluded.value`,
      [`${KEY_PREFIX}${serverId}`, revision],
    );
  }

  return {
    revisionQuery(serverId, kinds) {
      if (!DIRECTORY_KINDS.every((kind) => kinds.includes(kind))) return null;
      return { sql: `${READ_REVISIONS_SQL} AND rows.server_id = ?`, params: [serverId] };
    },

    observe(serverId, stored) {
      setObserved(serverId, stored[0]?.revision ?? undefined);
    },

    async prepareWrite(transaction, changes, baselines) {
      const isOfDirectory = (row: { kind: ReplicaRowKind }) => row.kind !== "timeline";
      const hosts = new Set(baselines);
      const checkpoints = new Set<string>();
      for (const row of changes.upserts) {
        if (isOfDirectory(row)) hosts.add(row.serverId);
        if (row.kind === "checkpoint") checkpoints.add(row.serverId);
      }
      for (const row of changes.deletes) {
        if (isOfDirectory(row)) hosts.add(row.serverId);
      }
      if (hosts.size === 0) return { accepted: changes, commit: () => {} };

      const stored = new Map(
        (await transaction.all<StoredDirectoryRevision>(READ_REVISIONS_SQL)).map((row) => [
          row.server_id,
          row.revision ?? undefined,
        ]),
      );
      const staleHosts = new Set<string>();
      const unbasedHosts = new Set<string>();
      const next = new Map<string, string | undefined>();
      for (const serverId of hosts) {
        if (baselines.has(serverId)) {
          // Another window may have added directory rows since this one indexed the cache.
          await transaction.run("DELETE FROM rows WHERE server_id = ? AND kind <> 'timeline'", [
            serverId,
          ]);
          const revision = checkpoints.has(serverId) ? globalThis.crypto.randomUUID() : undefined;
          if (revision) await storeRevision(transaction, serverId, revision);
          next.set(serverId, revision);
          continue;
        }
        const current = stored.get(serverId);
        if (current !== observed.get(serverId)) {
          staleHosts.add(serverId);
        } else if (current === undefined) {
          // Targeted lookups can still use these rows, but they do not form a baseline.
          unbasedHosts.add(serverId);
        } else {
          // Rotate the revision even on row-only writes. A window that missed those changes must
          // not publish a checkpoint over them.
          const revision = globalThis.crypto.randomUUID();
          await storeRevision(transaction, serverId, revision);
          next.set(serverId, revision);
        }
      }

      const isAccepted = (row: ReplicaRow) =>
        !isOfDirectory(row) ||
        (!staleHosts.has(row.serverId) &&
          (row.kind !== "checkpoint" || !unbasedHosts.has(row.serverId)));
      const accepted =
        staleHosts.size === 0 && unbasedHosts.size === 0
          ? changes
          : {
              deletes: changes.deletes.filter(
                (row) => !isOfDirectory(row) || !staleHosts.has(row.serverId),
              ),
              upserts: changes.upserts.filter(isAccepted),
            };
      return {
        accepted,
        commit() {
          for (const [serverId, revision] of next) setObserved(serverId, revision);
        },
      };
    },

    async renameHost(transaction, oldServerId, newServerId) {
      const [from, to] = [`${KEY_PREFIX}${oldServerId}`, `${KEY_PREFIX}${newServerId}`];
      await transaction.run("DELETE FROM meta WHERE key = ?", [to]);
      await transaction.run("UPDATE meta SET key = ? WHERE key = ?", [to, from]);
      setObserved(newServerId, observed.get(oldServerId));
      observed.delete(oldServerId);
    },
  };
}
