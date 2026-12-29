// The servers of the browser proxy's checks: what a remote host has on its loopback addresses, and
// a way to its daemon that can be cut. All of it runs on this computer, so a server asks the system
// which process each connection comes from: the daemon's are through the tunnel, others are leaks.
import { execFile } from "node:child_process";
import { createServer } from "node:http";
import { connect, createServer as createTcpServer } from "node:net";
import { promisify } from "node:util";
import WebSocket from "ws";

const run = promisify(execFile);

async function listen(server, port, host) {
  await new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(port, host, resolve);
  });
}

/** The processes under `pid`, and itself. */
async function processTree(pid) {
  const { stdout } = await run("ps", ["-axo", "pid=,ppid="]);
  const parents = stdout
    .trim()
    .split("\n")
    .map((line) => line.trim().split(/\s+/).map(Number));
  const tree = new Set([pid]);
  for (let size = 0; size !== tree.size; ) {
    size = tree.size;
    for (const [child, parent] of parents) if (tree.has(parent)) tree.add(child);
  }
  return tree;
}

/** Who has the other end of a connection to `port` from `peerPort`. */
async function ownerOf(port, peerPort) {
  const { stdout } = await run("/usr/sbin/lsof", ["-nP", `-iTCP:${peerPort}`, "-Fpcn"]).catch(
    (error) => error,
  );
  let owner = { pid: 0, command: "gone" };
  for (const line of (stdout ?? "").split("\n")) {
    if (line.startsWith("p")) owner = { pid: Number(line.slice(1)) };
    if (line.startsWith("c")) owner.command = line.slice(1);
    if (line.startsWith("n") && line.includes(`:${peerPort}->`) && line.endsWith(`:${port}`))
      return owner;
  }
  return { pid: 0, command: "gone" };
}

/**
 * Serves `routes` on `port` of every loopback address. `requests` is what came, with where from.
 * A route is a function of the request that returns `[headers, body, status]`.
 */
export async function serveLoopback(port, routes, daemonPid) {
  const tree = await processTree(daemonPid);
  const requests = [];
  const owners = new WeakMap();
  const handle = async (request, response) => {
    const chunks = [];
    for await (const chunk of request) chunks.push(chunk);
    const { pathname } = new URL(request.url, "http://localhost");
    const owner = await owners.get(request.socket);
    const { host, origin, referer, cookie } = request.headers;
    requests.push({
      method: request.method,
      path: request.url,
      body: Buffer.concat(chunks).toString(),
      from: tree.has(owner.pid) ? "tunnel" : `leak (${owner.command})`,
      host,
      ...(origin ? { origin } : {}),
      ...(referer ? { referer } : {}),
      ...(cookie ? { cookie } : {}),
    });
    const [headers, body, status = 200] = routes[pathname]?.(request) ?? [{}, "", 404];
    response.writeHead(status, {
      "content-type": "text/html; charset=utf-8",
      "cache-control": "no-store",
      ...headers,
    });
    response.end(body);
  };
  const servers = [];
  for (const address of ["127.0.0.1", "::1"]) {
    const server = createServer(handle);
    server.on("connection", (socket) => {
      owners.set(socket, ownerOf(port, socket.remotePort));
      socket.on("error", () => {});
    });
    new WebSocket.Server({ server }).on("connection", async (socket, request) => {
      socket.on("error", () => {});
      socket.on("message", (data, isBinary) => socket.send(isBinary ? data : `echo ${data}`));
      const owner = await owners.get(request.socket);
      requests.push({
        method: "WS",
        path: request.url,
        from: tree.has(owner.pid) ? "tunnel" : `leak (${owner.command})`,
        host: request.headers.host,
        origin: request.headers.origin,
      });
    });
    await listen(server, port, address);
    servers.push(server);
  }
  return {
    requests,
    close: () => {
      for (const server of servers) {
        server.closeAllConnections();
        server.close();
      }
    },
  };
}

/** Forwards `port` to `target` until it is cut, and again after it is mended. */
export async function serveForwarder(port, target) {
  const sockets = new Set();
  let isCut = false;
  let connections = 0;
  const server = createTcpServer((client) => {
    client.on("error", () => {});
    if (isCut) return client.destroy();
    connections += 1;
    const upstream = connect(target, "127.0.0.1");
    upstream.on("error", () => client.destroy());
    for (const socket of [client, upstream]) {
      sockets.add(socket);
      socket.on("close", () => sockets.delete(socket));
    }
    client.on("close", () => upstream.destroy());
    upstream.on("close", () => client.destroy());
    client.pipe(upstream).pipe(client);
  });
  await listen(server, port, "127.0.0.1");
  const drop = () => {
    for (const socket of sockets) socket.destroy();
  };
  return {
    connections: () => connections,
    drop,
    cut: () => {
      isCut = true;
      drop();
    },
    mend: () => {
      isCut = false;
    },
    close: () => {
      drop();
      server.close();
    },
  };
}
