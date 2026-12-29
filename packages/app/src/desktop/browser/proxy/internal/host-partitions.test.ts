import { expect, it } from "vitest";
import { getBrowserPartition } from "../../../../../../desktop/src/features/browser-partition";
import { createHostPartitions } from "./host-partitions";

function createStorage(value: string | null = null) {
  const storage = {
    value,
    read: async () => storage.value,
    write: async (next: string) => {
      storage.value = next;
    },
  };
  return storage;
}

const partitionOf = (serverId: string, slug = "default") =>
  getBrowserPartition({ kind: "host", serverId }, slug);

it("knows the partitions of a profile on every host after a restart", async () => {
  const storage = createStorage();
  const partitions = createHostPartitions(storage);
  await partitions.remember("one");
  await partitions.remember("two");
  await partitions.remember("one", "work");
  await partitions.remember("one");

  const restarted = createHostPartitions(storage);
  expect(await restarted.of("default")).toEqual([partitionOf("one"), partitionOf("two")]);
  expect(await restarted.of("work")).toEqual([partitionOf("one", "work")]);

  await restarted.forget([partitionOf("one", "work")]);
  expect(await createHostPartitions(storage).of("work")).toEqual([]);
});

it("starts over when it cannot read its list", async () => {
  const storage = createStorage("{");
  const partitions = createHostPartitions(storage);
  expect(await partitions.of("default")).toEqual([]);
  await partitions.remember("one");
  expect(JSON.parse(storage.value ?? "")).toEqual([partitionOf("one")]);
});

it("ignores names that are not of a host's partition", async () => {
  const storage = createStorage(JSON.stringify(["persist:paseo-browser", 3, partitionOf("one")]));
  expect(await createHostPartitions(storage).of("default")).toEqual([partitionOf("one")]);
});
