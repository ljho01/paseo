import { Buffer } from "buffer/";

/** As much as Node keeps for a socket before `write` asks to wait for `drain`. */
const HIGH_WATER_MARK = 64 * 1024;
const LOOPBACK = "127.0.0.1";

function createEmitter() {
  const listeners = new Map();
  const add = (event, listener, isOnce) => {
    listeners.set(event, [...(listeners.get(event) ?? []), { listener, isOnce }]);
  };
  const remove = (event, listener) => {
    const all = listeners.get(event) ?? [];
    const at = all.findLastIndex((entry) => entry.listener === listener);
    if (at !== -1) listeners.set(event, all.toSpliced(at, 1));
  };
  return {
    add,
    remove,
    has: (event) => (listeners.get(event) ?? []).length > 0,
    emit(event, ...values) {
      for (const { listener, isOnce } of listeners.get(event) ?? []) {
        if (isOnce) remove(event, listener);
        listener(...values);
      }
    },
  };
}

/** Gives `target` the methods that Node's emitters have, over `emitter`. */
function withEvents(target, emitter) {
  return Object.assign(target, {
    on(event, listener) {
      emitter.add(event, listener, false);
      return target;
    },
    once(event, listener) {
      emitter.add(event, listener, true);
      return target;
    },
    off(event, listener) {
      emitter.remove(event, listener);
      return target;
    },
  });
}

/**
 * The part of Node's `net` that Electron's browser proxy uses, over the sockets of the native
 * browser proxy: servers on a free port of this computer, and the connections to them. Those are
 * only of the browser's pages, because the native side turns away everyone else.
 */
export function createNet(sockets) {
  const servers = new Map();
  const connections = new Map();

  function createSocket(connection, remotePort) {
    const emitter = createEmitter();
    let received = [];
    const flow = { isPaused: false };
    let isEnded = false;
    let hasEmittedEnd = false;
    let isReading = true;
    let unwritten = 0;
    let needsDrain = false;

    const setReading = (reading) => {
      if (isReading === reading || socket.destroyed) return;
      isReading = reading;
      sockets.setReading(connection, reading);
    };
    // Node loses what comes while nobody listens. Here it waits.
    const deliver = () => {
      while (received.length > 0 && !flow.isPaused && !socket.destroyed && emitter.has("data")) {
        emitter.emit("data", received.shift());
      }
      if (received.length > 0 || flow.isPaused || socket.destroyed || !isEnded || hasEmittedEnd)
        return;
      hasEmittedEnd = true;
      emitter.emit("end");
      socket.end();
    };
    const close = () => {
      if (socket.destroyed) return;
      socket.destroyed = true;
      socket.writable = false;
      connections.delete(connection);
      received = [];
      queueMicrotask(() => emitter.emit("close", false));
    };

    const socket = withEvents(
      {
        destroyed: false,
        writable: true,
        remoteAddress: LOOPBACK,
        remotePort,
        pause() {
          flow.isPaused = true;
          setReading(false);
          return socket;
        },
        resume() {
          flow.isPaused = false;
          setReading(true);
          queueMicrotask(deliver);
          return socket;
        },
        write(bytes) {
          if (!socket.writable) return false;
          unwritten += bytes.byteLength;
          // The bytes leave this thread, so they are a copy of their own.
          sockets.write(connection, new Uint8Array(bytes).buffer);
          needsDrain ||= unwritten >= HIGH_WATER_MARK;
          return unwritten < HIGH_WATER_MARK;
        },
        end() {
          if (!socket.writable) return socket;
          socket.writable = false;
          sockets.end(connection);
          return socket;
        },
        destroy() {
          if (socket.destroyed) return socket;
          sockets.closeConnection(connection);
          close();
          return socket;
        },
      },
      emitter,
    );
    const { on } = socket;
    socket.on = (event, listener) => {
      on(event, listener);
      if (event === "data") queueMicrotask(deliver);
      return socket;
    };
    connections.set(connection, {
      close,
      receive(bytes) {
        received.push(bytes);
        deliver();
      },
      receiveEnd() {
        isEnded = true;
        deliver();
      },
      drain(bytes) {
        unwritten -= bytes;
        if (unwritten > 0 || !needsDrain) return;
        needsDrain = false;
        emitter.emit("drain");
      },
    });
    return socket;
  }

  sockets.onConnection(({ connection, port, peerPort }) => {
    const accept = servers.get(port);
    if (accept) accept(createSocket(connection, peerPort));
    else sockets.closeConnection(connection);
  });
  sockets.onBytes((framed) => {
    const connection = new DataView(framed).getUint32(0, true);
    connections.get(connection)?.receive(Buffer.from(framed, 4));
  });
  sockets.onDrained(({ connection, bytes }) => connections.get(connection)?.drain(bytes));
  sockets.onEnded(({ connection }) => connections.get(connection)?.receiveEnd());
  sockets.onClosed(({ connection }) => connections.get(connection)?.close());

  function createServer(accept) {
    const emitter = createEmitter();
    let port = null;
    let isClosed = false;
    const server = withEvents(
      {
        listen(requestedPort, host, onListening) {
          if (requestedPort !== 0 || host !== LOOPBACK) {
            throw new Error("A server gets a free port of this computer");
          }
          sockets.listen().then(
            (opened) => {
              if (isClosed) return sockets.close(opened);
              port = opened;
              servers.set(port, accept);
              return onListening?.();
            },
            (error) => emitter.emit("error", error),
          );
          return server;
        },
        address: () => (port === null ? null : { address: LOOPBACK, family: "IPv4", port }),
        close(onClosed) {
          isClosed = true;
          if (port !== null) {
            servers.delete(port);
            sockets.close(port);
          }
          queueMicrotask(() => onClosed?.());
          return server;
        },
      },
      emitter,
    );
    return server;
  }

  return { createServer };
}
