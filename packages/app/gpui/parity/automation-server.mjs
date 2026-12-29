// Serves the pages that automation.mjs drives.
import { createServer } from "node:http";

const PAGE = `<!doctype html>
<html><head><title>Automation page</title><link rel="icon" href="data:,"><style>
body { margin: 0; height: 2400px; font: 14px sans-serif; background: linear-gradient(#fff, #8cf) }
.at { position: absolute; left: 20px; width: 200px; height: 30px; box-sizing: border-box }
#bottom { position: absolute; top: 2300px; left: 20px }
#menu { display: none } #menu.open { display: block }
</style></head><body>
<button id="go" class="at" style="top: 10px">Go</button>
<input id="name" class="at" style="top: 50px" aria-label="Name">
<textarea id="notes" class="at" style="top: 90px" aria-label="Notes"></textarea>
<div id="rich" class="at" style="top: 130px" contenteditable role="textbox" aria-label="Rich"></div>
<select id="size" class="at" style="top: 170px" aria-label="Size"><option value="s">Small</option><option value="l">Large</option></select>
<label class="at" style="top: 210px"><input id="agree" type="checkbox"> Agree</label>
<input id="file" class="at" style="top: 250px" type="file" aria-label="File">
<input id="files" style="display: none" type="file" multiple>
<button id="alerts" class="at" style="top: 290px" onclick="alert('Saved')">Alert</button>
<button id="confirms" class="at" style="top: 330px" onclick="this.dataset.answer = String(confirm('Sure?'))">Confirm</button>
<button id="prompts" class="at" style="top: 370px" onclick="this.dataset.answer = String(prompt('Your name?', 'Kim'))">Prompt</button>
<button id="moves" class="at" style="top: 410px" onclick="this.style.left = '40px'">Moves</button>
<button id="disabled" class="at" style="top: 450px" disabled>Disabled</button>
<div id="source" class="at" style="top: 490px; background: #fc8" role="button" tabindex="0">Drag source</div>
<div id="target" class="at" style="top: 490px; left: 300px; background: #8fc" role="button" tabindex="0">Drag target</div>
<div id="card" class="at" style="top: 530px; background: #fc8" role="button" draggable="true">Card</div>
<div id="slot" class="at" style="top: 530px; left: 300px; background: #8fc" role="button">Slot</div>
<div id="list" class="at" style="top: 570px; height: 60px; overflow: auto" role="button" aria-label="List"><div style="height: 600px">Rows</div></div>
<form id="form" onsubmit="event.preventDefault(); log('submitted=' + city.value)"><input id="city" class="at" style="top: 650px" aria-label="City"></form>
<a id="next" class="at" style="top: 690px" href="/next">Next page</a>
<input id="date" class="at" style="top: 730px" type="date" aria-label="Date">
<input id="secret" class="at" style="top: 770px" type="password" aria-label="Secret">
<div id="menu-button" class="at" style="top: 810px" role="button" onclick="menu.className = 'open'">Menu</div>
<div id="menu" class="at" style="top: 840px" role="menu"><div role="menuitem">Item</div></div>
<a id="popup" class="at" style="top: 880px" href="/next" target="_blank">New tab link</a>
<button id="wide" class="at" style="top: 920px" onclick="log('late')">Below the fold</button>
<p id="bottom">Bottom</p>
<script>
window.events = [];
window.log = (entry) => events.push(entry);
const name = (target) => target.id || target.nodeName;
for (const type of ["pointerdown", "mousedown", "pointerup", "mouseup", "click", "dblclick", "auxclick", "contextmenu", "mouseover", "mousemove", "keydown", "keypress", "beforeinput", "input", "change", "keyup", "focus", "blur", "wheel", "dragstart", "drag", "dragenter", "dragover", "drop", "dragend"]) {
  addEventListener(type, (event) => {
    let text = type + ":" + name(event.target);
    if (!event.isTrusted) text += ":untrusted";
    if (event.key !== undefined) text += ":" + event.key + ":" + event.code + ":" + event.keyCode + (event.repeat ? ":repeat" : "");
    if (event.inputType) text += ":" + event.inputType + ":" + event.data;
    if (/^(mouse(down|up)|click|dblclick|auxclick|contextmenu)$/.test(type)) text += ":b" + event.button + ":" + event.buttons + ":d" + event.detail;
    if (type === "wheel") text += ":" + event.deltaX + "," + event.deltaY + "," + event.deltaMode;
    const held = ["alt", "ctrl", "meta", "shift"].filter((key) => event[key + "Key"]);
    if (held.length) text += ":" + held.join("+");
    if (text !== events.at(-1)) log(text);
  }, { capture: true, passive: true });
}
slot.addEventListener("dragover", (event) => event.preventDefault());
slot.addEventListener("drop", (event) => { event.preventDefault(); log("dropped=" + event.dataTransfer.getData("text/plain")); });
card.addEventListener("dragstart", (event) => event.dataTransfer.setData("text/plain", "card"));
for (const input of [file, files]) input.addEventListener("change", () => log("chosen=" + [...input.files].map((each) => each.name + "/" + each.size)));
</script></body></html>`;

const NEXT = `<!doctype html><title>Next page</title><h1>Second page</h1><a href="/">Back home</a>`;
const LOGS = `<!doctype html><title>Logs</title><link rel="icon" href="data:,"><h1>Logs</h1>
<script>
console.log("plain", 1, true, null, undefined);
console.log("format %s and %d", "text", 3);
console.info({ a: 1 }, [1, [2, null]], new Date(0) instanceof Date);
console.warn("careful");
console.error(new Error("broken"));
console.debug("detail");
console.table([[1]]);
console.assert(false, "asserted");
setTimeout(() => { throw new TypeError("uncaught one") }, 0);
Promise.reject(new Error("rejected one"));
fetch("/missing.json");
</script><img src="/missing.png">`;
const PRISTINE = `<!doctype html><title>Stay</title><button id="b" style="position:absolute;left:20px;top:20px;width:100px;height:30px">Touch</button><script>addEventListener("beforeunload", (event) => { event.preventDefault(); event.returnValue = "x" })</script>`;
const EMPTY = `<!doctype html><title>Unpainted</title><style>body{display:none}</style>nothing`;
const TALL = `<!doctype html><title>Tall</title><style>body{margin:0}#hero{height:100vh;background:#e33}#rest{height:19000px;background:linear-gradient(#fff,#33e)}header{position:fixed;top:0;height:20px;width:100%;background:#3a3}</style><header></header><div id=hero></div><div id=rest></div><script>window.resizes=0;addEventListener("resize",()=>resizes++)</script>`;

const HTML = {
  "/": PAGE,
  "/next": NEXT,
  "/logs": LOGS,
  "/stay": PRISTINE,
  "/empty": EMPTY,
  "/tall": TALL,
};

export async function serveAutomationPages(port, onRequest = () => {}) {
  const server = createServer((request, response) => {
    const { pathname } = new URL(request.url, "http://localhost");
    onRequest(request);
    if (HTML[pathname]) {
      response.writeHead(200, { "Content-Type": "text/html; charset=utf-8" }).end(HTML[pathname]);
    } else if (pathname === "/moved") {
      response.writeHead(302, { Location: "/next" }).end();
    } else if (pathname === "/nothing") {
      response.writeHead(204).end();
    } else if (pathname === "/slow") {
      setTimeout(() => response.writeHead(200, { "Content-Type": "text/html" }).end(NEXT), 1500);
    } else if (pathname === "/hangs-up") {
      request.socket.destroy();
    } else {
      response.writeHead(404, { "Content-Type": "text/html" }).end("<title>Missing</title>404");
    }
  });
  await new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(port, "127.0.0.1", resolve);
  });
  return server;
}
