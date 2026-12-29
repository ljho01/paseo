// The part of expo-sqlite that the replica row store uses, on the app's one database. Writes run in
// Rust on a thread of their own; synchronous reads use a second connection, which never waits for
// them.
import Database from "../desktop/src/NativePaseoReplicaDatabase";

// Statements run in the order they were asked for, and none comes between those of a transaction.
let pending = Promise.resolve();
function enqueue(operation) {
  const result = pending.then(operation);
  pending = result.catch(() => {});
  return result;
}

const writer = {
  async execAsync(sql) {
    await Database.execute([[sql, null]]);
  },
  async runAsync(sql, params = []) {
    await Database.execute([[sql, params]]);
  },
  getAllAsync: (sql, params = []) => Database.execute([[sql, params]]),
  getFirstAsync: async (sql, params = []) => (await writer.getAllAsync(sql, params))[0] ?? null,
};

// Collects the statements of a transaction and hands them over together. A query needs the ones
// before it, so it sends what there is and leaves the transaction open.
function createTransaction() {
  let statements = [["BEGIN IMMEDIATE", null]];
  let open = false;
  const flush = async (statement) => {
    const batch = [...statements, statement];
    statements = [];
    open = true;
    try {
      return await Database.execute(batch);
    } catch (error) {
      // The database has undone the transaction.
      open = false;
      throw error;
    }
  };
  return {
    connection: {
      async execAsync(sql) {
        statements.push([sql, null]);
      },
      async runAsync(sql, params = []) {
        statements.push([sql, params]);
      },
      getAllAsync: (sql, params = []) => flush([sql, params]),
      getFirstAsync: async (sql, params = []) => (await flush([sql, params]))[0] ?? null,
    },
    commit: () => flush(["COMMIT", null]),
    async rollback() {
      if (open) await Database.execute([["ROLLBACK", null]]);
    },
  };
}

async function runTransaction(operation) {
  const transaction = createTransaction();
  try {
    await operation(transaction.connection);
    await transaction.commit();
  } catch (error) {
    await transaction.rollback();
    throw error;
  }
}

const getAllSync = (sql, params = []) => Database.read(sql, params);

export async function openDatabaseAsync(name, options) {
  if (name !== "paseo-replica-row-store.db") throw new Error(`Unknown GPUI database: ${name}`);
  if (options?.useNewConnection) {
    return {
      execAsync: async (sql) => void Database.read(sql, []),
      getAllSync,
      // Closed together with the connection that writes.
      closeAsync: async () => {},
    };
  }
  return {
    execAsync: (...args) => enqueue(() => writer.execAsync(...args)),
    runAsync: (...args) => enqueue(() => writer.runAsync(...args)),
    getAllAsync: (...args) => enqueue(() => writer.getAllAsync(...args)),
    getFirstAsync: (...args) => enqueue(() => writer.getFirstAsync(...args)),
    getAllSync,
    withExclusiveTransactionAsync: (operation) => enqueue(() => runTransaction(operation)),
    closeAsync: () => enqueue(() => Database.close()),
  };
}
