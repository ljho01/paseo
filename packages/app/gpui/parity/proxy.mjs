// Checks that the pages of a remote host load through its daemon and nothing gets past the tunnel.
//
//   PARITY_ROOT=<own root> [RN_GPUI_TEST_HEADLESS=1] node packages/app/gpui/parity/proxy.mjs
//
// It needs the same daemon as automation.mjs. The app reaches it at an address that it does not take
// for this computer's, but that is: nothing here leaves the computer.
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { daemonLock, openBrowserTools, wait } from "./automation-client.mjs";
import { launchGpui } from "./launch.mjs";
import { parityRoot, readState } from "./paths.mjs";
import { serveForwarder, serveLoopback } from "./proxy-server.mjs";

const FORWARDER_PORT = 18795;
const PORT = 18796;
const CLOSED_PORT = 18797;
const PAGE = `http://localhost:${PORT}`;
// The names by which a page can ask for a loopback address, and what its servers see.
const LOOPBACK = {
  localhost: "localhost",
  "localhost.": "localhost",
  "127.0.0.1": "127.0.0.1",
  127.1: "127.0.0.1",
  "0.0.0.0": "0.0.0.0",
  "[::1]": "[::1]",
  "app.localhost": "app.localhost",
};
const MAPPED = "[::ffff:127.0.0.1]";

const routes = {
  "/": () => [
    { "set-cookie": ["plain=1", "secure=1; Secure", "domain=1; Domain=localhost"] },
    `<title>Remote</title><link rel="icon" href="${PAGE}/icon.png">
     <img src="http://127.0.0.1:${PORT}/image"><iframe src="${PAGE}/frame"></iframe>
     <a id="link" href="${PAGE}/link">link</a>
     <form action="${PAGE}/posted" method="post"><input name="a" value="1"><button id="post">Post</button></form>
     <form action="http://127.0.0.1:${PORT}/got"><input name="a" value="1"><button id="get">Get</button></form>`,
  ],
  "/moved": () => [{ location: `http://127.0.0.1:${PORT}/target` }, "", 302],
  "/icon.png": () => [{ "content-type": "image/png" }, "icon"],
};
for (const name of ["frame", "link", "posted", "got", "target", "located"]) {
  routes[`/${name}`] = () => [{}, `<title>${name}</title><link rel="icon" href="data:,">`];
}
routes["/data"] = () => [{ "access-control-allow-origin": "*" }, "data"];

let failures = 0;
function check(name, actual, expected) {
  const [got, wanted] = [JSON.stringify(actual), JSON.stringify(expected)];
  if (got === wanted) return console.log(`ok      ${name}`);
  failures += 1;
  console.log(`FAILED  ${name}\n  expected ${wanted}\n  got      ${got}`);
}

async function runChecks({ call, server, forwarder }) {
  const opened = await call("new_tab", { url: `${PAGE}/` });
  const browserId = opened.result?.browserId;
  const step = (tool, args) => call(tool, { browserId, ...args });
  const evaluate = async (source) => {
    const answer = await step("evaluate", { function: source });
    return answer.ok ? JSON.parse(answer.result.resultJson ?? "null") : answer.error;
  };
  const navigate = async (url) => {
    const answer = await step("navigate", { url });
    return answer.ok || answer.error.message;
  };
  const requested = (route) => server.requests.filter((request) => request.path === route);
  await wait(1500);

  check("the tab has the real address", opened.result?.url, `${PAGE}/`);
  for (const route of ["/", "/image", "/frame", "/icon.png"]) {
    check(`${route} came once`, requested(route).length, 1);
  }
  check("the server gets its own name", requested("/")[0]?.host, `localhost:${PORT}`);
  check("cookies", await evaluate("() => document.cookie.split('; ').sort()"), [
    "domain=1",
    "plain=1",
    "secure=1",
  ]);
  check("the page is trusted as localhost is", await evaluate("() => isSecureContext"), true);
  check(
    "no ways past the proxy",
    await evaluate(
      "() => [window, frames[0]].flatMap((at) => ['RTCPeerConnection', 'WebTransport', 'SharedWorker'].filter((name) => name in at)).concat('serviceWorker' in navigator ? 'serviceWorker' : [])",
    ),
    [],
  );

  for (const [host, seen] of Object.entries(LOOPBACK)) {
    const route = `/data?${encodeURIComponent(host)}`;
    const text = `() => fetch("http://${host}:${PORT}${route}").then((response) => response.text())`;
    check(`fetch from ${host}`, await evaluate(text), "data");
    check(`its server gets`, requested(route)[0]?.host, `${seen}:${PORT}`);
    const echo = `() => new Promise((done) => {
      const socket = new WebSocket("ws://${host}:${PORT}/socket");
      socket.onopen = () => socket.send("hello");
      socket.onmessage = ({ data }) => done(data);
      socket.onerror = () => done("error");
    })`;
    check(`web socket to ${host}`, await evaluate(echo), "echo hello");
  }
  const mapped = `() => fetch("http://${MAPPED}:${PORT}/data").then(() => "loaded", () => "blocked")`;
  check(`fetch from ${MAPPED}`, await evaluate(mapped), "blocked");

  const goes = { link: "link.click()", post: "post.click()", get: "get.click()" };
  goes.location = `location.href = "http://127.0.0.1:${PORT}/located"`;
  const ends = { link: "link", post: "posted", get: "got", location: "located" };
  for (const [name, source] of Object.entries(goes)) {
    await navigate(`${PAGE}/`);
    await evaluate(
      `() => { ${source.replace(/^(link|post|get)/, 'document.getElementById("$1")')} }`,
    );
    await wait(700);
    check(`a page goes on by ${name}`, await evaluate("() => document.title"), ends[name]);
  }
  check("a server redirects", await navigate(`${PAGE}/moved`), true);
  check("to", await evaluate("() => document.title"), "target");
  check(
    "a port without a server",
    await navigate(`http://localhost:${CLOSED_PORT}/`),
    `ERR_SOCKS_CONNECTION_FAILED (-120) loading 'http://localhost:${CLOSED_PORT}/'`,
  );

  for (let round = 0; round < 10; round++) {
    await navigate(`http://localhost:${CLOSED_PORT}/`);
    const answer = [await navigate(`${PAGE}/`), await evaluate("() => document.title")];
    check("a page opens right after one that did not", answer, [true, "Remote"]);
  }
  const socket = `() => { window.dropped = false; const socket = new WebSocket("ws://localhost:${PORT}/socket"); socket.onclose = () => { window.dropped = true; }; return new Promise((done) => { socket.onopen = () => done("open"); }); }`;
  check("a web socket is open", await evaluate(socket), "open");
  // The server takes a moment to find out whose connection it is.
  await wait(500);
  const connections = forwarder.connections();
  forwarder.cut();
  await wait(1000);
  forwarder.mend();
  let loaded = false;
  for (let attempt = 0; attempt < 30 && loaded !== true; attempt++) {
    loaded = await evaluate("() => window.dropped");
    if (loaded !== true) await wait(500);
  }
  check("the drop closes it, and the page stays", loaded, true);
  for (let attempt = 0; attempt < 30; attempt++) {
    loaded = await evaluate(
      `() => fetch("/data").then((response) => response.text(), () => "failed")`,
    );
    if (loaded === "data") break;
    await wait(500);
  }
  check("the page loads again after the drop", loaded, "data");
  check("over new connections", forwarder.connections() > connections, true);
  check(
    "nothing came past the tunnel",
    server.requests.filter((request) => request.from !== "tunnel"),
    [],
  );
}

const state = await readState();
// Not the daemon's home, or the app would take its host for this computer.
const home = path.join(parityRoot, "proxy-home");
await mkdir(home, { recursive: true });
const forwarder = await serveForwarder(FORWARDER_PORT, Number(state.endpoint.split(":")[1]));
const server = await serveLoopback(PORT, routes, (await daemonLock(state)).pid);
const { app } = await launchGpui({
  composited: !process.env.RN_GPUI_TEST_HEADLESS,
  dataDir: `gpui-proxy-data/${Date.now()}`,
  endpoint: `[::ffff:127.0.0.1]:${FORWARDER_PORT}`,
  env: { PASEO_HOME: home },
});
try {
  const tools = await openBrowserTools(state);
  await runChecks({ call: tools.call, server, forwarder });
  await tools.close();
} finally {
  await app.close({ force: true });
  server.close();
  forwarder.close();
}
console.log(failures === 0 ? "all ok" : `${failures} failed`);
process.exit(failures === 0 ? 0 : 1);
