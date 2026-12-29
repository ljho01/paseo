// Runs one sequence of browser commands of an agent against a client, through the daemon, and writes
// what each answered. Run it for both clients, then compare.
//
//   PARITY_ROOT=<own root> node packages/app/gpui/parity/automation.mjs electron|gpui|compare
//
// It needs a daemon of its own (daemon.mjs --port ... --root ...) whose config.json turns on
// daemon.tools with its browser group. It opens tabs, so do not point it at the shared one.
import { mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { openBrowserTools, wait } from "./automation-client.mjs";
import { serveAutomationPages } from "./automation-server.mjs";
import { launchElectron, launchGpui } from "./launch.mjs";
import { parityRoot, readState } from "./paths.mjs";

const PORT = 18791;
const PAGES = `http://localhost:${PORT}`;
const [client] = process.argv.slice(2);
const outDir = path.join(parityRoot, "automation");
const state = await readState();

/** Every step's name and answer, in order. */
async function runSteps(call, record) {
  let browserId;
  const refs = {};
  const step = async (name, tool, args = {}) => {
    const answer = await call(tool, { browserId, ...args });
    record(name, answer);
    return answer;
  };
  const evaluate = async (source) => {
    const answer = await call("evaluate", { browserId, function: source });
    return answer.ok ? JSON.parse(answer.result.resultJson) : answer.error;
  };
  const events = async (name) => {
    await wait(150);
    record(`${name}: events`, await evaluate("() => events.splice(0)"));
  };
  const look = async () => {
    const answer = await call("snapshot", { browserId });
    for (const [, label, ref] of (answer.result?.snapshot ?? "").matchAll(
      /"([^"\n]*)"[^"\n]*?\bref=(@e\d+)\]/g,
    )) {
      refs[label] ??= ref;
    }
    return answer;
  };
  const relook = async () => {
    for (const key of Object.keys(refs)) delete refs[key];
    return look();
  };

  record("tabs before", await call("list_tabs", {}));
  const opened = await call("new_tab", { url: `${PAGES}/` });
  record("new tab", opened);
  browserId = opened.result?.browserId;
  await step("wait for text", "wait", { text: "Bottom", timeoutMs: 8000 });
  record("tabs", await call("list_tabs", {}));
  record("snapshot", await look());
  record(
    "page",
    await evaluate(
      "() => [innerWidth, innerHeight, devicePixelRatio, document.visibilityState, document.hasFocus()]",
    ),
  );
  await evaluate("() => { events.length = 0 }");

  for (const [name, args] of Object.entries({
    click: {},
    "double click": { doubleClick: true },
    "right click": { button: "right" },
    "middle click": { button: "middle" },
    "shift click": { modifiers: ["Shift"] },
  })) {
    await step(name, "click", { ref: refs.Go, ...args });
    await events(name);
  }
  await step("click field", "click", { ref: refs.Name });
  await events("click field");
  await step("type", "type", { ref: refs.Name, text: "Hello 한국어 😀" });
  await events("type");
  for (const key of [
    "a",
    "A",
    "1",
    "!",
    " ",
    "Space",
    "Enter",
    "Tab",
    "Backspace",
    "Delete",
    "ArrowLeft",
    "ArrowDown",
    "Home",
    "End",
    "PageDown",
    "Escape",
    "F5",
    "Control",
    "한",
    "Nope",
    "ㄱ",
  ]) {
    await step(`key ${key}`, "keypress", { ref: refs.Name, key });
    await events(`key ${key}`);
  }
  record("field", await evaluate("() => name.value ?? document.getElementById('name').value"));
  await step("type lines", "type", { ref: refs.Notes, text: "one\ntwo" });
  record("notes", await evaluate("() => notes.value"));
  await step("key in notes", "keypress", { ref: refs.Notes, key: "Enter" });
  record("notes after Enter", await evaluate("() => notes.value"));
  await step("type rich", "type", { ref: refs.Rich, text: "bold" });
  record("rich", await evaluate("() => rich.innerHTML"));
  await step("type without a ref", "type", { text: "er" });
  record("rich again", await evaluate("() => rich.innerHTML"));
  await step("type secret", "type", { ref: refs.Secret, text: "pw" });
  record("secret", await evaluate("() => secret.value"));
  await events("typing");
  await step("submit", "keypress", { ref: refs.City, key: "Enter" });
  await events("submit");
  await step("fill", "fill", { ref: refs.City, value: "Seoul" });
  await events("fill");
  await step("select", "select", { ref: refs.Size, value: "l" });
  await events("select");
  await step("select label", "select", { ref: refs.Size, value: "Small" });
  await events("select label");
  await step("hover", "hover", { ref: refs["Drag target"] });
  await events("hover");
  await step("drag", "drag", { sourceRef: refs["Drag source"], targetRef: refs["Drag target"] });
  await events("drag");
  if (client === "gpui") {
    // Chromium starts a drag of the system here, which would show on the user's screen.
    await step("drop", "drag", { sourceRef: refs.Card, targetRef: refs.Slot });
    await events("drop");
    await step("click after a drop", "click", { ref: refs.Go });
    await events("click after a drop");
  }
  await evaluate("() => scrollTo(0, 0)");
  await step("scroll", "scroll", { deltaX: 0, deltaY: 300 });
  await wait(500);
  record("scrolled", await evaluate("() => [scrollX, scrollY]"));
  await events("scroll");
  await evaluate("() => scrollTo(0, 0)");
  await step("scroll list", "scroll", { ref: refs.List, deltaX: 0, deltaY: 120 });
  await wait(500);
  record("list scrolled", await evaluate("() => [list.scrollTop, scrollY]"));
  await evaluate("() => scrollTo(0, 0)");
  await step("click below the fold", "click", { ref: refs["Below the fold"] });
  await events("click below the fold");
  await evaluate("() => scrollTo(0, 0)");
  await step("click moves", "click", { ref: refs.Moves });
  await step("alert", "click", { ref: refs.Alert });
  await step("confirm", "click", { ref: refs.Confirm });
  await step("prompt", "click", { ref: refs.Prompt });
  record("answers", await evaluate("() => [confirms.dataset.answer, prompts.dataset.answer]"));
  await step("alert in evaluate", "evaluate", {
    function: "() => { alert('from a script'); return 1 }",
  });
  await step("stale ref", "click", { ref: "@e999" });
  await step("type in a button", "type", { ref: refs.Go, text: "x" });

  await step("upload", "upload", { ref: refs.File, filePaths: ["README.md"] });
  await events("upload");
  await step("upload two into one", "upload", {
    ref: refs.File,
    filePaths: ["README.md", "package.json"],
  });
  await events("upload two into one");
  await step("upload elsewhere", "upload", { ref: refs.File, filePaths: ["/etc/hosts"] });
  await step("upload missing", "upload", { ref: refs.File, filePaths: ["nope.txt"] });
  await step("upload into a button", "upload", { ref: refs.Go, filePaths: ["README.md"] });

  for (const [name, source] of Object.entries({
    value: "() => ({ a: [1, null, undefined], b: undefined, c: 'é' })",
    promise: "async () => { await new Promise((r) => setTimeout(r, 20)); return 'later' }",
    nothing: "() => undefined",
    throws: "() => { throw new Error('boom') }",
    rejects: "async () => { throw 'text' }",
    "syntax error": "() => {",
    "not a function": "1 + 1",
    big: "() => 'x'.repeat(90000)",
    circular: "() => { const a = {}; a.a = a; return a }",
  })) {
    const answer = await call("evaluate", { browserId, function: source });
    if (name === "big" && answer.ok)
      answer.result.resultJson = String(answer.result.resultJson.length);
    record(`evaluate ${name}`, answer);
  }
  await step("evaluate with a ref", "evaluate", {
    ref: refs.Go,
    function: "(element) => element.id",
  });

  await step("resize", "resize", { width: 900, height: 700 });
  record("resized", await evaluate("() => [innerWidth, innerHeight]"));
  for (const fullPage of [false, true]) {
    const answer = await call("screenshot", { browserId, fullPage });
    record(`screenshot ${fullPage ? "full" : "view"}`, answer);
  }
  record("after the screenshots", await evaluate("() => [innerWidth, innerHeight, scrollY]"));

  await step("click a link", "click", { ref: refs["Next page"] });
  await step("wait for url", "wait", { url: "/next", timeoutMs: 5000 });
  await wait(500);
  record("tabs after the link", await call("list_tabs", {}));
  await step("old ref", "click", { ref: refs.Go });
  await step("back", "back");
  await wait(700);
  await step("forward", "forward");
  await wait(700);
  await step("forward again", "forward");
  await step("reload", "reload");
  await wait(700);
  for (const [name, url] of Object.entries({
    redirect: `${PAGES}/moved`,
    "same page": `${PAGES}/next#part`,
    missing: `${PAGES}/gone`,
    "no content": `${PAGES}/nothing`,
    "hung up": `${PAGES}/hangs-up`,
    refused: "http://localhost:18799/",
    "bad port": "http://localhost:6000/",
    "other scheme": "file:///etc/hosts",
    slow: `${PAGES}/slow`,
  })) {
    await step(`navigate ${name}`, "navigate", { url });
    const tabs = await call("list_tabs", {});
    record(
      `tab after ${name}`,
      tabs.result?.tabs.find((tab) => tab.browserId === browserId),
    );
  }
  await step("wait too long", "wait", { text: "never there", timeoutMs: 300 });
  await step("wait for nothing", "wait", {});

  await step("logs page", "navigate", { url: `${PAGES}/logs` });
  await wait(800);
  const logs = await call("logs", { browserId });
  // Electron warns about the page itself when it is not packaged.
  if (logs.ok)
    logs.result.console = logs.result.console.filter(
      ({ message }) => !message.includes("Electron Security Warning"),
    );
  record("logs", logs);

  await step("empty page", "navigate", { url: `${PAGES}/empty` });
  record("empty tab", (await call("list_tabs", {})).result?.tabs[0]);
  await step("screenshot of nothing", "screenshot", {});
  await step("tall page", "navigate", { url: `${PAGES}/tall` });
  await evaluate("() => scrollTo(0, 500)");
  await step("tall screenshot", "screenshot", { fullPage: true });
  record("tall page after", await evaluate("() => [innerWidth, innerHeight, scrollY, resizes]"));

  await step("stay page", "navigate", { url: `${PAGES}/stay` });
  await relook();
  await step("touch", "click", { ref: refs.Touch });
  await step("leave", "navigate", { url: `${PAGES}/next` });
  record("left", await evaluate("() => location.pathname"));
  await step("reload stay", "reload");
  await wait(300);

  await step("close", "close_tab");
  await step("closed", "snapshot");
  record("tabs at the end", await call("list_tabs", {}));
}

function normalized(text) {
  return text
    .replace(/"timestamp":\s*[\d.]+/g, '"timestamp":0')
    .replace(/"(startTime|duration|transferSize)":\s*[\d.]+/g, '"$1":0')
    .replace(/Error invoking remote method '[^']+': (Error: )?/g, "")
    .replace(/"browserHost":\{[^}]*\}/g, '"browserHost":{}')
    .replace(
      /browser_[0-9a-f-]{8,}|[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/g,
      "<id>",
    );
}

async function run() {
  await mkdir(outDir, { recursive: true });
  const server = await serveAutomationPages(PORT);
  const launched =
    client === "electron"
      ? await launchElectron(state)
      : await launchGpui({ composited: !process.env.RN_GPUI_TEST_HEADLESS });
  // Playwright would answer a page's dialogs itself.
  if (client === "electron") launched.desktop.context().on("dialog", () => {});
  const answers = [];
  try {
    let images = 0;
    const tools = await openBrowserTools(state, async (image) => {
      const file = `${client}-${++images}.png`;
      await writeFile(path.join(outDir, file), image);
      return `<${file}>`;
    });
    await runSteps(tools.call, (name, answer) => {
      const line = `${name}\t${normalized(JSON.stringify(answer) ?? "undefined")}`;
      answers.push(line);
      if (process.env.VERBOSE) console.log(line.slice(0, 2000));
    });
    await tools.close();
  } finally {
    await writeFile(path.join(outDir, `${client}.txt`), `${answers.join("\n")}\n`);
    if (client === "electron") {
      // After these steps Playwright waits forever for Electron to quit.
      launched.desktop.process().kill("SIGKILL");
      await launched.close();
    } else await launched.app.close({ force: true });
    server.close();
  }
}

async function compare() {
  const read = async (name) =>
    new Map(
      (await readFile(path.join(outDir, `${name}.txt`), "utf8"))
        .trim()
        .split("\n")
        .map((line) => line.split(/\t(.*)/s)),
    );
  const [electron, gpui] = [await read("electron"), await read("gpui")];
  let same = 0;
  for (const name of new Set([...electron.keys(), ...gpui.keys()])) {
    if (electron.get(name) === gpui.get(name)) {
      same++;
      continue;
    }
    console.log(
      `${name}\n  electron ${electron.get(name)?.slice(0, 3000)}\n  gpui     ${gpui.get(name)?.slice(0, 3000)}`,
    );
  }
  console.log(`${same} answers are the same`);
}

await (client === "compare" ? compare() : run());
process.exit(0);
