// What both clients cost, scenario by scenario, on a daemon with perf-fixture.mjs.
//
//   PARITY_ROOT=<dir> node packages/app/gpui/parity/perf.mjs [--app gpui|electron] [--runs 3] [scenario ...]
//
// Each run starts the app anew and offscreen, and the apps take turns. The numbers
// are millions of instructions, over all processes of the app; see perf-clients.mjs.
// The time in brackets is processor time, which depends on what else the Mac does.
// Only "colours" is a time on the clock: CodeMirror waits between two pieces of work.
// Electron's window is transparent then, so the window server draws nothing for it;
// neither app is charged for that.
//
// PARITY_GPUI_EXECUTABLE picks another GPUI build, and PARITY_ELECTRON_DIST another web export.
import { writeFile } from "node:fs/promises";
import path from "node:path";
import { parseArgs } from "node:util";
import { parityRoot } from "./paths.mjs";
import { openClient } from "./perf-clients.mjs";
import { daemon, SCENARIOS } from "./perf-scenarios.mjs";

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: { app: { type: "string" }, runs: { type: "string", default: "3" } },
});
const apps = values.app ? [values.app] : ["gpui", "electron"];

const median = (list) => list.toSorted((a, b) => a - b)[Math.floor(list.length / 2)];
function show({ unit, mega, cpuMs, megabytes, milliseconds }) {
  if (megabytes !== undefined) return `${megabytes.toFixed(0)} MB`;
  if (milliseconds !== undefined) return `${milliseconds.toFixed(0)} ms`;
  return `${mega.toFixed(mega < 100 ? 1 : 0)} M ${unit} (${cpuMs.toFixed(1)} ms)`;
}

const names = positionals.length ? positionals : Object.keys(SCENARIOS);
const unknown = names.find((name) => !SCENARIOS[name]);
if (unknown) throw new Error(`No scenario called ${unknown}`);
const results = {};

async function runOnce(name, kind) {
  const client = await openClient(kind);
  try {
    for (const [row, cost] of Object.entries(await SCENARIOS[name](client))) {
      ((results[row] ??= {})[kind] ??= []).push(cost);
      console.log(`${row} ${kind} ${show(cost)}`);
    }
  } finally {
    await client.close();
  }
}

try {
  for (const name of names) {
    for (let run = 0; run < Number(values.runs); run += 1) {
      for (const kind of apps) {
        await runOnce(name, kind).catch((error) => {
          process.exitCode = 1;
          console.log(`${name} ${kind} failed, not counted: ${error.message}`);
        });
      }
    }
  }
} finally {
  await daemon.close();
}

function medianCost(costs) {
  const [{ unit, ...numbers }] = costs;
  const result = { unit };
  for (const key of Object.keys(numbers)) result[key] = median(costs.map((cost) => cost[key]));
  return result;
}

for (const [row, byApp] of Object.entries(results)) {
  const columns = Object.entries(byApp).map(
    ([kind, costs]) => `${kind} ${show(medianCost(costs))}`,
  );
  console.log(`== ${row.padEnd(24)} ${columns.join("   ")}`);
}
await writeFile(
  path.join(parityRoot, "perf-results.json"),
  `${JSON.stringify(results, null, 1)}\n`,
);
