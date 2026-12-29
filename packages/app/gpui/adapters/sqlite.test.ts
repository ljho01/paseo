import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { runReplicaRowStoreContract } from "../../src/runtime/replica-cache/row-store.contract";
import { createReplicaRowStore } from "../../src/runtime/replica-cache/row-store.native";
import { openDatabaseAsync } from "./sqlite";

type Statement = [sql: string, values: (string | number | null)[] | null];

const NAME = "paseo-replica-row-store.db";

const native = vi.hoisted(() => ({
  writer: null as DatabaseSync | null,
  reader: null as DatabaseSync | null,
  jobs: [] as string[][],
  schemaVersion: 1,
}));

vi.mock("expo-sqlite", () => import("./sqlite"));
vi.mock("../../src/runtime/replica-cache/row-store-schema", async (original) => ({
  ...(await original<object>()),
  get REPLICA_ROW_STORE_SCHEMA_VERSION() {
    return native.schemaVersion;
  },
}));
// Stands in for the Rust module: a connection that writes and a second one that reads.
vi.mock("../desktop/src/NativePaseoReplicaDatabase", () => ({
  default: {
    async execute(statements: Statement[]) {
      native.jobs.push(statements.map(([sql]) => sql));
      const writer = native.writer!;
      let rows: unknown[] = [];
      try {
        for (const [sql, values] of statements) {
          if (values) rows = writer.prepare(sql).all(...values);
          else writer.exec(sql);
        }
        return rows;
      } catch (error) {
        try {
          writer.exec("ROLLBACK");
        } catch {
          // No transaction was open.
        }
        throw error;
      }
    },
    read: (sql: string, values: (string | number | null)[]) =>
      native.reader!.prepare(sql).all(...values),
    async close() {},
  },
}));

let folder: string;

beforeEach(() => {
  folder = mkdtempSync(join(tmpdir(), "paseo-gpui-sqlite-"));
  native.writer = new DatabaseSync(join(folder, "replica.db"));
  native.reader = new DatabaseSync(join(folder, "replica.db"));
  native.jobs = [];
  native.schemaVersion = 1;
});

afterEach(() => {
  native.writer?.close();
  native.reader?.close();
  rmSync(folder, { recursive: true, force: true });
});

runReplicaRowStoreContract("GPUI", async () => ({
  store: createReplicaRowStore(),
  async openWithSchemaVersion(schemaVersion) {
    native.schemaVersion = schemaVersion;
    const store = createReplicaRowStore();
    await store.open();
    return store;
  },
}));

describe("the GPUI database", () => {
  async function openWithTable() {
    const database = await openDatabaseAsync(NAME);
    await database.execAsync("CREATE TABLE rows (key TEXT PRIMARY KEY, value)");
    native.jobs = [];
    return database;
  }

  it("reads the rows of a chat without waiting", async () => {
    const store = createReplicaRowStore();
    await store.open();
    const chat = { serverId: "host", kind: "timeline", id: "agent", payload: "{}" } as const;
    await store.apply({ upserts: [chat], deletes: [] });
    expect(store.readSync?.("host", ["timeline"], ["agent"])).toEqual([chat]);
  });

  it("hands a transaction over as one job, and a query inside it sees its writes", async () => {
    const database = await openWithTable();
    await database.withExclusiveTransactionAsync(async (transaction) => {
      await transaction.runAsync("INSERT INTO rows VALUES (?, ?)", ["a", 1]);
      await transaction.runAsync("INSERT INTO rows VALUES (?, ?)", ["b", 2]);
    });
    expect(native.jobs).toEqual([
      [
        "BEGIN IMMEDIATE",
        "INSERT INTO rows VALUES (?, ?)",
        "INSERT INTO rows VALUES (?, ?)",
        "COMMIT",
      ],
    ]);
    await database.withExclusiveTransactionAsync(async (transaction) => {
      await transaction.runAsync("DELETE FROM rows WHERE key = ?", ["a"]);
      expect(await transaction.getAllAsync("SELECT key FROM rows")).toEqual([{ key: "b" }]);
    });
    expect(database.getAllSync("SELECT key FROM rows")).toEqual([{ key: "b" }]);
  });

  it("undoes a transaction that fails, wherever it fails", async () => {
    const database = await openWithTable();
    await expect(
      database.withExclusiveTransactionAsync(async (transaction) => {
        await transaction.runAsync("INSERT INTO rows VALUES (?, ?)", ["a", 1]);
        await transaction.getAllAsync("SELECT key FROM rows");
        throw new Error("the caller gave up");
      }),
    ).rejects.toThrow("the caller gave up");
    await expect(
      database.withExclusiveTransactionAsync(async (transaction) => {
        await transaction.runAsync("INSERT INTO rows VALUES (?, ?)", ["a", 1]);
        await transaction.runAsync("INSERT INTO rows VALUES (?, ?)", ["a", 2]);
      }),
    ).rejects.toThrow("UNIQUE");
    expect(await database.getFirstAsync("SELECT key FROM rows")).toBeNull();
    await database.runAsync("INSERT INTO rows VALUES (?, ?)", ["b", 1]);
    expect(await database.getFirstAsync("SELECT key FROM rows")).toEqual({ key: "b" });
  });

  it("keeps other statements out of a transaction", async () => {
    const database = await openWithTable();
    const transaction = database.withExclusiveTransactionAsync(async (connection) => {
      await connection.getAllAsync("SELECT 1");
      await connection.runAsync("INSERT INTO rows VALUES (?, ?)", ["a", 1]);
    });
    const count = database.getFirstAsync("SELECT count(*) AS n FROM rows");
    await transaction;
    expect(await count).toEqual({ n: 1 });
    expect(native.jobs.at(-1)).toEqual(["SELECT count(*) AS n FROM rows"]);
  });
});
