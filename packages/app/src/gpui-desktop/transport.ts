import type {
  LocalDaemonTransportEvent,
  LocalDaemonTransportRpc,
} from "@/desktop/daemon/local-daemon-transport-rpc";

interface Subscription {
  remove(): void;
}

/** The part of the app's native module that carries messages to and from a daemon. */
export interface GpuiTransportModule {
  invoke(command: string, args: string): Promise<string>;
  sendTransportText(sessionId: string, text: string): Promise<void>;
  sendTransportBinary(sessionId: string, bytes: ArrayBuffer): Promise<void>;
  onTransportEvent(
    handler: (event: Omit<LocalDaemonTransportEvent, "binary" | "binaryBase64">) => void,
  ): Subscription;
  /** A binary message behind the length and the characters of its session ID. */
  onTransportBytes(handler: (framed: ArrayBuffer) => void): Subscription;
}

function readFramedMessage(framed: ArrayBuffer): LocalDaemonTransportEvent {
  const bytes = new Uint8Array(framed);
  const start = 1 + (bytes[0] ?? 0);
  return {
    sessionId: String.fromCharCode(...bytes.subarray(1, start)),
    kind: "message",
    binary: bytes.subarray(start),
  };
}

function wholeBuffer(data: Uint8Array | ArrayBuffer): ArrayBuffer {
  if (data instanceof ArrayBuffer) return data;
  return data.byteLength === data.buffer.byteLength && data.buffer instanceof ArrayBuffer
    ? data.buffer
    : data.slice().buffer;
}

/**
 * Connections to a daemon through the app's Rust services. Messages do not go through `invoke`,
 * which runs every command on a thread of its own and so does not keep their order.
 */
export function createGpuiTransportRpc(native: GpuiTransportModule): LocalDaemonTransportRpc {
  return {
    async openSession(input) {
      await native.invoke("open_local_daemon_transport", JSON.stringify(input));
    },
    async listenToEvents(handler) {
      const events = native.onTransportEvent(handler);
      const bytes = native.onTransportBytes((framed) => handler(readFramedMessage(framed)));
      return () => {
        events.remove();
        bytes.remove();
      };
    },
    async sendMessage({ sessionId, text }) {
      if (text) await native.sendTransportText(sessionId, text);
    },
    sendBinary: ({ sessionId, data }) => native.sendTransportBinary(sessionId, wholeBuffer(data)),
    async closeSession(sessionId) {
      await native.invoke("close_local_daemon_transport", JSON.stringify({ sessionId }));
    },
  };
}
