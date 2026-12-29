import { describe, expect, it } from "vitest";
import type { LocalDaemonTransportEvent } from "@/desktop/daemon/local-daemon-transport-rpc";
import { createGpuiTransportRpc, type GpuiTransportModule } from "./transport";

type TransportEvent = Parameters<Parameters<GpuiTransportModule["onTransportEvent"]>[0]>[0];

/** Records what the app asks for and lets a test play the daemon's side. */
function setup() {
  const calls: unknown[][] = [];
  const eventHandlers = new Set<(event: TransportEvent) => void>();
  const bytesHandlers = new Set<(framed: ArrayBuffer) => void>();
  const rpc = createGpuiTransportRpc({
    async invoke(command, args) {
      calls.push([command, JSON.parse(args)]);
      return "null";
    },
    async sendTransportText(sessionId, text) {
      calls.push(["text", sessionId, text]);
    },
    async sendTransportBinary(sessionId, bytes) {
      calls.push(["binary", sessionId, [...new Uint8Array(bytes)]]);
    },
    onTransportEvent(handler) {
      eventHandlers.add(handler);
      return { remove: () => eventHandlers.delete(handler) };
    },
    onTransportBytes(handler) {
      bytesHandlers.add(handler);
      return { remove: () => bytesHandlers.delete(handler) };
    },
  });
  return { rpc, calls, eventHandlers, bytesHandlers };
}

describe("GPUI daemon transport", () => {
  it("opens and closes a session through the services", async () => {
    const { rpc, calls } = setup();
    const target = { transportType: "ssh" as const, host: "box", sshPort: 2222 };
    await rpc.openSession({ sessionId: "one", target });
    await rpc.closeSession("one");
    expect(calls).toEqual([
      ["open_local_daemon_transport", { sessionId: "one", target }],
      ["close_local_daemon_transport", { sessionId: "one" }],
    ]);
  });

  it("sends only the part of a buffer that a view covers", async () => {
    const { rpc, calls } = setup();
    const bytes = new Uint8Array([1, 2, 3, 4]);
    await rpc.sendMessage({ sessionId: "one", text: "hello" });
    await rpc.sendBinary?.({ sessionId: "one", data: bytes.subarray(1, 3) });
    await rpc.sendBinary?.({ sessionId: "one", data: bytes.buffer });
    expect(calls).toEqual([
      ["text", "one", "hello"],
      ["binary", "one", [2, 3]],
      ["binary", "one", [1, 2, 3, 4]],
    ]);
  });

  it("delivers events and binary messages until the listener leaves", async () => {
    const { rpc, eventHandlers, bytesHandlers } = setup();
    const received: LocalDaemonTransportEvent[] = [];
    const leave = await rpc.listenToEvents((event) => received.push(event));
    for (const handler of eventHandlers) handler({ sessionId: "one", kind: "open" });
    const framed = new Uint8Array([3, ...Buffer.from("one"), 7, 8]);
    for (const handler of bytesHandlers) handler(framed.buffer);
    expect(received).toHaveLength(2);
    expect(received[1]).toMatchObject({ sessionId: "one", kind: "message" });
    expect([...(received[1]?.binary ?? [])]).toEqual([7, 8]);
    leave();
    expect(eventHandlers.size + bytesHandlers.size).toBe(0);
  });
});
