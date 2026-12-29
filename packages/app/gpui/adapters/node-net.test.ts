import { expect, it, vi } from "vitest";
import { createNet } from "./node-net-ops.js";

/** The native sockets, with a page behind each connection that a test speaks for. */
function createSockets() {
  const handlers: Record<string, (value: never) => void> = {};
  const emit = (event: string, value: unknown) => handlers[event]?.(value as never);
  const calls: unknown[][] = [];
  const record =
    (name: string) =>
    (...values: unknown[]) => {
      calls.push([name, ...values.map(readable)]);
    };
  const readable = (value: unknown) =>
    value instanceof ArrayBuffer ? new TextDecoder().decode(value) : value;
  const on = (event: string) => (handler: (value: never) => void) => {
    handlers[event] = handler;
  };
  return {
    calls,
    connect: (connection: number) =>
      emit("connection", { connection, port: 4000, peerPort: 5000 + connection }),
    send(connection: number, text: string) {
      const framed = new Uint8Array([connection, 0, 0, 0, ...new TextEncoder().encode(text)]);
      emit("bytes", framed.buffer);
    },
    endPage: (connection: number) => emit("ended", { connection }),
    drain: (connection: number, bytes: number) => emit("drained", { connection, bytes }),
    closePage: (connection: number) => emit("closed", { connection }),
    native: {
      listen: async () => 4000,
      close: record("close"),
      write: record("write"),
      setReading: record("setReading"),
      end: record("end"),
      closeConnection: record("closeConnection"),
      onConnection: on("connection"),
      onBytes: on("bytes"),
      onDrained: on("drained"),
      onEnded: on("ended"),
      onClosed: on("closed"),
    },
  };
}

type Socket = ReturnType<typeof listeners>["accepted"][number];

function listeners() {
  const accepted: {
    destroyed: boolean;
    writable: boolean;
    remoteAddress: string;
    remotePort: number;
    on(event: string, listener: (value: never) => void): unknown;
    off(event: string, listener: (value: never) => void): unknown;
    pause(): void;
    resume(): void;
    write(bytes: Uint8Array): boolean;
    end(): void;
    destroy(): void;
  }[] = [];
  return { accepted };
}

async function serve() {
  const sockets = createSockets();
  const { accepted } = listeners();
  const server = createNet(sockets.native).createServer((socket: Socket) => accepted.push(socket));
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  return { sockets, accepted, server };
}

function hear(socket: Socket) {
  const heard: string[] = [];
  socket.on("data", (bytes: Uint8Array) => heard.push(new TextDecoder().decode(bytes)));
  for (const event of ["end", "drain", "close"]) socket.on(event, () => heard.push(event));
  return heard;
}

it("hands over what a page sends, and what it sent before anyone listened", async () => {
  const { sockets, accepted, server } = await serve();
  expect(server.address()).toMatchObject({ address: "127.0.0.1", port: 4000 });
  sockets.connect(1);
  const socket = accepted[0]!;
  expect(socket).toMatchObject({ remoteAddress: "127.0.0.1", remotePort: 5001, destroyed: false });

  socket.pause();
  sockets.send(1, "early");
  const heard = hear(socket);
  await Promise.resolve();
  expect(heard).toEqual([]);

  socket.resume();
  await Promise.resolve();
  sockets.send(1, "late");
  expect(heard).toEqual(["early", "late"]);
  expect(sockets.calls).toEqual([
    ["setReading", 1, false],
    ["setReading", 1, true],
  ]);
});

it("keeps what comes between two listeners", async () => {
  const { sockets, accepted } = await serve();
  sockets.connect(1);
  const socket = accepted[0]!;
  const first = vi.fn();
  socket.on("data", first);
  socket.off("data", first);
  sockets.send(1, "between");
  const heard = hear(socket);
  await Promise.resolve();
  expect(first).not.toHaveBeenCalled();
  expect(heard).toEqual(["between"]);
});

it("asks to wait while the page takes no more", async () => {
  const { sockets, accepted } = await serve();
  sockets.connect(1);
  const heard = hear(accepted[0]!);
  const half = new Uint8Array(40 * 1024);
  expect(accepted[0]!.write(half)).toBe(true);
  expect(accepted[0]!.write(half)).toBe(false);
  sockets.drain(1, half.length);
  expect(heard).toEqual([]);
  sockets.drain(1, half.length);
  expect(heard).toEqual(["drain"]);
});

it("ends its side after the page has ended its own", async () => {
  const { sockets, accepted } = await serve();
  sockets.connect(1);
  const socket = accepted[0]!;
  const heard = hear(socket);
  socket.pause();
  sockets.send(1, "last");
  sockets.endPage(1);
  expect(heard).toEqual([]);
  socket.resume();
  await Promise.resolve();
  expect(heard).toEqual(["last", "end"]);
  expect(sockets.calls.at(-1)).toEqual(["end", 1]);
  expect(socket.writable).toBe(false);
  expect(socket.write(new Uint8Array(1))).toBe(false);

  sockets.closePage(1);
  await Promise.resolve();
  expect(socket.destroyed).toBe(true);
  expect(heard).toEqual(["last", "end", "close"]);
});

it("closes connections and the port", async () => {
  const { sockets, accepted, server } = await serve();
  sockets.connect(1);
  const heard = hear(accepted[0]!);
  accepted[0]!.destroy();
  accepted[0]!.destroy();
  await Promise.resolve();
  expect(heard).toEqual(["close"]);
  await new Promise<void>((resolve) => server.close(resolve));
  sockets.connect(2);
  expect(accepted).toHaveLength(1);
  expect(sockets.calls).toEqual([
    ["closeConnection", 1],
    ["close", 4000],
    ["closeConnection", 2],
  ]);
});
