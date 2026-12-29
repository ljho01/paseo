import { createReplicaRowStore as createNativeRowStore } from "./row-store.native";
import type { ReplicaRowStore } from "./row-store";
import { createSharedDirectory } from "./shared-directory";

/** The windows of the app share the database. */
export function createReplicaRowStore(): ReplicaRowStore {
  return createNativeRowStore(createSharedDirectory());
}
