// Installs the fixture plugin and the example plugins with client code in a fixture of your own,
// and adds what their scenes open. The shared fixture has no plugins, and other captures rely on that.
// state.json says that there are plugins, which is what the scenes in scenes/plugins.mjs wait for.
//
//   PARITY_ROOT=<folder> node packages/app/gpui/parity/daemon.mjs --port 6770 --root <folder>
//   PARITY_ROOT=<folder> node packages/app/gpui/parity/seed-plugins.mjs [--only-fixture]
import { randomUUID } from "node:crypto";
import { existsSync } from "node:fs";
import { copyFile, readdir, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import path from "node:path";
import { pathToFileURL } from "node:url";
import sharp from "sharp";
import { parityRoot, readState, repoRoot } from "./paths.mjs";

const { WebSocket } = createRequire(path.join(repoRoot, "packages/client/package.json"))("ws");
const { DaemonClient } = await import(
  pathToFileURL(path.join(repoRoot, "packages/client/dist/daemon-client.js")).href
);
const { version } = createRequire(import.meta.url)("../../package.json");

const fixtures = path.join(import.meta.dirname, "plugins");
const examples = path.join(repoRoot, "plugin-examples");

async function withClientCode(folder) {
  const names = (await readdir(folder, { withFileTypes: true })).filter((entry) =>
    entry.isDirectory(),
  );
  return names
    .map(({ name }) => path.join(folder, name))
    .filter((directory) =>
      ["index.client.tsx", "index.client.ts"].some((file) =>
        existsSync(path.join(directory, file)),
      ),
    );
}

const state = await readState();
if (state.endpoint === "127.0.0.1:6790") throw new Error("Use a fixture daemon of your own");
await writeFile(path.join(state.cwd, "today.note"), "A note for the plugin.\n\n두 번째 줄\n");
await sharp({ create: { width: 320, height: 200, channels: 3, background: "#22c55e" } })
  .png()
  .toFile(path.join(state.cwd, "green.png"));
await copyFile(
  path.join(import.meta.dirname, "pages/two-pages.pdf"),
  path.join(state.cwd, "two-pages.pdf"),
);

const client = new DaemonClient({
  url: `ws://${state.endpoint}/ws`,
  clientId: `parity-${randomUUID()}`,
  clientType: "cli",
  appVersion: version,
  webSocketFactory: (url, options) => new WebSocket(url, { headers: options?.headers }),
});
await client.connect();
await client.patchDaemonConfig({ pluginsEnabled: true });
const directories = [
  ...(await withClientCode(fixtures)),
  ...(process.argv.includes("--only-fixture") ? [] : await withClientCode(examples)),
];
const installed = new Set((await client.listPlugins()).map(({ id }) => id));
for (const directory of directories) {
  const { id } = await client.inspectDirectoryPlugin(directory);
  try {
    const plugin = installed.has(id)
      ? await client.reloadPlugin(id)
      : await client.installDirectoryPlugin(directory);
    console.log(`${id}: ${plugin.status}${plugin.error ? `, ${plugin.error}` : ""}`);
  } catch (error) {
    // An example whose own packages are not installed here does not build.
    console.log(`${id}: left out, ${error.message}`);
  }
}
if (!state.plugins) {
  const { id: agentId } = state.agents.find(({ title }) => title === "Two code blocks");
  const label = "The parser passes every check";
  await client.invokePluginRpc("everywhere", "append-card", { agentId, label });
}
await client.close();
await writeFile(
  path.join(parityRoot, "state.json"),
  `${JSON.stringify({ ...state, plugins: true }, null, 2)}\n`,
);
