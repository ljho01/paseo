// Startup time, memory and idle CPU of both clients on the parity daemon.
//
//   node packages/app/gpui/parity/measure.mjs [--runs 5] [electron|gpui]
//
// Startup runs from process spawn until the fixture workspace is in the sidebar.
// Memory is the physical footprint (what Activity Monitor shows), summed over
// every process of the client. Idle CPU is processor time over ten seconds.
import { execFile } from "node:child_process";
import { writeFile } from "node:fs/promises";
import path from "node:path";
import { parseArgs, promisify } from "node:util";
import { launchElectron, launchGpui } from "./launch.mjs";
import { parityRoot, readState } from "./paths.mjs";
import { agentTab, workspaceRow } from "./scenes.mjs";

const run = promisify(execFile);
const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: { runs: { type: "string", default: "5" } },
});
// An invisible window would cost Electron less than the one a person sees.
process.env.PARITY_ELECTRON_VISIBLE = "1";
const state = await readState();
const row = workspaceRow(state);
const chat = agentTab(state, "Refactor the parser");
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function processTree(root) {
  const { stdout } = await run("ps", ["-axo", "pid=,ppid="]);
  const pairs = stdout
    .trim()
    .split("\n")
    .map((line) => line.trim().split(/\s+/).map(Number));
  const found = [root];
  for (const pid of found) {
    for (const [child, parent] of pairs) if (parent === pid) found.push(child);
  }
  return found;
}

async function footprintMB(pids) {
  const { stdout } = await run("footprint", [
    "-f",
    "bytes",
    ...pids.flatMap((pid) => ["-p", String(pid)]),
  ]);
  const each = [...stdout.matchAll(/^.*\[(\d+)\].*Footprint: (\d+) B/gm)];
  if (each.length !== pids.length) throw new Error(`footprint read ${each.length}/${pids.length}`);
  return each.reduce((sum, [, , bytes]) => sum + Number(bytes), 0) / 1024 / 1024;
}

async function cpuSeconds(pids) {
  const { stdout } = await run("ps", ["-o", "time=", "-p", pids.join(",")]);
  return stdout
    .trim()
    .split("\n")
    .reduce((sum, line) => {
      const parts = line.trim().split(":").map(Number);
      return sum + parts.reduce((total, part) => total * 60 + part, 0);
    }, 0);
}

async function settled(pid) {
  await sleep(8_000);
  const pids = await processTree(pid);
  const before = await cpuSeconds(pids);
  await sleep(10_000);
  const cpuPercent = ((await cpuSeconds(pids)) - before) * 10;
  return { processes: pids.length, memoryMB: await footprintMB(pids), cpuPercent };
}

const clients = {
  electron: async () => {
    const { page, startedAt, pid, close } = await launchElectron(state);
    try {
      await page.locator(`[data-testid="${row}"]`).first().waitFor({ timeout: 60_000 });
      const startupMs = performance.now() - startedAt;
      await page.locator(`[data-testid="${row}"]`).first().click();
      await page.locator(`[data-testid="${chat}"]`).first().click();
      return { startupMs, ...(await settled(pid)) };
    } finally {
      await close();
    }
  },
  gpui: async () => {
    const { app, startedAt, pid } = await launchGpui({ headed: true });
    const find = async (testID) => {
      const deadline = Date.now() + 60_000;
      while (Date.now() < deadline) {
        const node = (await app.query("testID", testID, { exact: true })).find((it) => it.visible);
        if (node) return node.tag;
        await sleep(10);
      }
      throw new Error(`No ${testID}`);
    };
    try {
      await find(row);
      const startupMs = performance.now() - startedAt;
      await app.click(await find(row));
      await app.click(await find(chat));
      return { startupMs, ...(await settled(pid)) };
    } finally {
      await app.close({ force: true });
    }
  },
};

const median = (list) => list.toSorted((a, b) => a - b)[Math.floor(list.length / 2)];
const report = {};
for (const name of positionals.length ? positionals : Object.keys(clients)) {
  const results = [];
  for (let index = 0; index < Number(values.runs); index += 1) {
    results.push(await clients[name]());
    console.log(name, JSON.stringify(results.at(-1)));
  }
  report[name] = Object.fromEntries(
    Object.keys(results[0]).map((key) => [
      key,
      Math.round(median(results.map((result) => result[key])) * 10) / 10,
    ]),
  );
  console.log(`${name} median`, JSON.stringify(report[name]));
}
await writeFile(path.join(parityRoot, "measure.json"), `${JSON.stringify(report, null, 1)}\n`);
