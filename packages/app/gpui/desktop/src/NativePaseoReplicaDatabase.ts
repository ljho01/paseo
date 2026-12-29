import { TurboModuleRegistry, type CodegenTypes, type TurboModule } from "react-native";
/**
 * The cached copy of the hosts' data. `services/replica_database.rs` holds one connection that
 * writes, on the module's own thread, and one that only reads, on the calling thread. A value is a
 * string, a number or null, and a row is an object with a value for each column.
 */
export interface Spec extends TurboModule {
  /**
   * Runs statements, each `[sql, values]`, in order. A `sql` with null for values may hold several
   * statements. Resolves to the rows of the last one. When one fails, an open transaction ends
   * without a change.
   */
  execute(statements: CodegenTypes.UnsafeObject): Promise<CodegenTypes.UnsafeObject>;
  /** Rows of a query, without waiting for a write in progress. */
  read(sql: string, values: CodegenTypes.UnsafeObject): CodegenTypes.UnsafeObject;
  close(): Promise<void>;
}
export default TurboModuleRegistry.getEnforcing<Spec>("PaseoReplicaDatabase");
