// Starts an isolated daemon with fixed fixture data, so the Electron and GPUI
// clients can be pointed at the same state and compared. It never touches the
// user's daemon: its own PASEO_HOME, its own port, mock providers only.
//
//   node packages/app/gpui/parity/daemon.mjs [--fresh] [--markdown] [--mermaid] [--voice] [--plugins] [--port 6790] [--root <dir>]
//
// --markdown also seeds markdown-fixture.mjs, and --mermaid mermaid-fixture.mjs, after the agents
// every scene shares.
// --voice turns voice mode and dictation on, with the speech service and the agent of
// voice-fixture.mjs. Recordings end up in <root>/voice.
// --plugins gives the plugin gallery the registry of plugin-registry-fixture.mjs, 1000 ports above
// the daemon's: an installed plugin remembers its registry's address.
import { execFileSync, spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { existsSync } from "node:fs";
import { mkdir, readFile, realpath, rm, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { parseArgs } from "node:util";
import { MARKDOWN_AGENTS, markdownFiles } from "./markdown-fixture.mjs";
import { MERMAID_AGENTS, mermaidFiles } from "./mermaid-fixture.mjs";
import { startPluginRegistry } from "./plugin-registry-fixture.mjs";
import {
  startSpeechServer,
  VOICE_AGENTS,
  VOICE_FEATURES,
  VOICE_PROVIDER,
  voiceEnvironment,
} from "./voice-fixture.mjs";

const repoRoot = fileURLToPath(new URL("../../../..", import.meta.url));
// `ws` next to this file is React Native's 6.x; the client needs the current one.
const { WebSocket } = createRequire(path.join(repoRoot, "packages/client/package.json"))("ws");
const USER_DAEMON_PORTS = new Set([6767, 6768]);

const { values } = parseArgs({
  options: {
    fresh: { type: "boolean", default: false },
    markdown: { type: "boolean", default: false },
    mermaid: { type: "boolean", default: false },
    plugins: { type: "boolean", default: false },
    port: { type: "string", default: "6790" },
    root: { type: "string", default: path.join(repoRoot, ".artifacts/gpui/parity") },
    voice: { type: "boolean", default: false },
  },
});

const port = Number(values.port);
if (!Number.isInteger(port) || USER_DAEMON_PORTS.has(port)) {
  throw new Error(`Refusing port ${values.port}: pick one the user's daemon does not use`);
}

const root = path.resolve(values.root);
const paseoHome = path.join(root, "home");
// A daemon installs its skills in the home folder at start. The user's belong to their own Paseo.
const userHome = path.join(root, "user-home");
const reposDir = path.join(root, "repos");
const statePath = path.join(root, "state.json");
const serverDir = path.join(repoRoot, "packages/server");
const SERVER_ID = "srv_gpui_parity";
const FIXED_DATE = "2026-01-15T09:00:00Z";

const REAL_PROVIDERS = ["claude", "codex", "opencode", "copilot", "pi", "antigravity", "muse"];

const FILES = {
  "README.md":
    "# Aurora\n\nA small parser used as fixture data.\n\n- 한국어 문장이 섞인 줄입니다.\n- 日本語の行です。\n- Emoji: 🚀 👩‍💻\n",
  "src/parser.ts": `import { tokenize, type Token } from "./tokenizer";

export interface ParseResult {
  tokens: Token[];
  errors: string[];
}

/** Parses one source string and collects errors instead of throwing. */
export function parse(source: string): ParseResult {
  const errors: string[] = [];
  const tokens = tokenize(source);
  for (const token of tokens) {
    if (token.kind === "unknown") {
      errors.push(\`Unexpected "\${token.text}" at \${token.offset}\`);
    }
  }
  return { tokens, errors };
}
`,
  "src/tokenizer.ts": `export interface Token {
  kind: "word" | "number" | "unknown";
  text: string;
  offset: number;
}

export function tokenize(source: string): Token[] {
  const tokens: Token[] = [];
  const pattern = /([a-z]+)|([0-9]+)|(\\S)/gi;
  for (const match of source.matchAll(pattern)) {
    const kind = match[1] ? "word" : match[2] ? "number" : "unknown";
    tokens.push({ kind, text: match[0], offset: match.index });
  }
  return tokens;
}
`,
  "src/lib.rs":
    'pub fn greet(name: &str) -> String {\n    // 인사말을 만듭니다.\n    format!("Hello, {name}!")\n}\n',
  "package.json": '{\n  "name": "aurora",\n  "version": "1.0.0",\n  "type": "module"\n}\n',
};

const EDITS = {
  "src/parser.ts": FILES["src/parser.ts"]
    .replace("collects errors instead of throwing", "returns every error it finds")
    .replace("  const tokens = tokenize(source);\n", "  const tokens = tokenize(source.trim());\n")
    .replace("  return { tokens, errors };\n", "  errors.sort();\n  return { tokens, errors };\n"),
  "src/new-file.ts":
    "// 새로 추가된 파일\nexport const DEFAULT_LIMIT = 100;\nexport const LONG_LINE = 'a line that is long enough to need wrapping or horizontal scrolling in a narrow diff column';\n",
};

const AGENTS = [
  { title: "Refactor the parser", prompt: "Refactor the parser and explain what changed." },
  { title: "한국어 제목이 있는 작업", prompt: "파서를 정리하고 바뀐 점을 설명해 줘." },
  { title: "Two code blocks", prompt: "Stream a code block with a split closing fence" },
  { title: "Waiting for answers", prompt: "Emit synthetic questions", settles: false },
  { title: "Plan to approve", prompt: "Emit a synthetic plan approval", settles: false },
  { title: "Failed turn", prompt: "Emit a synthetic turn failure" },
];

function git(cwd, ...args) {
  execFileSync("git", args, {
    cwd,
    stdio: "ignore",
    env: {
      ...process.env,
      GIT_AUTHOR_DATE: FIXED_DATE,
      GIT_COMMITTER_DATE: FIXED_DATE,
      GIT_CONFIG_GLOBAL: "/dev/null",
    },
  });
}

async function writeTree(cwd, files) {
  for (const [file, content] of Object.entries(files)) {
    const target = path.join(cwd, file);
    await mkdir(path.dirname(target), { recursive: true });
    await writeFile(target, content);
  }
}

async function createRepo() {
  const cwd = path.join(reposDir, "aurora");
  await mkdir(cwd, { recursive: true });
  git(cwd, "init", "-b", "main");
  git(cwd, "config", "user.name", "Parity Fixture");
  git(cwd, "config", "user.email", "parity@paseo.test");
  git(cwd, "config", "commit.gpgsign", "false");
  await writeTree(cwd, FILES);
  if (values.markdown) await writeTree(cwd, await markdownFiles());
  if (values.mermaid) await writeTree(cwd, mermaidFiles());
  git(cwd, "add", ".");
  git(cwd, "commit", "-m", "Initial commit");
  await writeTree(cwd, EDITS);
  return realpath(cwd);
}

function daemonEnvironment(extra) {
  const env = { ...process.env };
  for (const key of Object.keys(env)) {
    if (key.startsWith("PASEO_")) delete env[key];
  }
  return {
    ...env,
    HOME: userHome,
    PASEO_HOME: paseoHome,
    PASEO_SERVER_ID: SERVER_ID,
    PASEO_LISTEN: `127.0.0.1:${port}`,
    PASEO_CORS_ORIGINS: "*",
    PASEO_RELAY_ENABLED: "0",
    PASEO_NODE_ENV: "development",
    NODE_ENV: "development",
    PASEO_DICTATION_ENABLED: "0",
    PASEO_VOICE_MODE_ENABLED: "0",
    PASEO_DICTATION_STT_PROVIDER: "openai",
    PASEO_VOICE_TURN_DETECTION_PROVIDER: "openai",
    PASEO_VOICE_STT_PROVIDER: "openai",
    PASEO_VOICE_TTS_PROVIDER: "openai",
    ...extra,
  };
}

async function startVoice() {
  if (!values.voice) return {};
  const recordings = path.join(root, "voice");
  await mkdir(recordings, { recursive: true });
  return voiceEnvironment(await startSpeechServer(recordings));
}

async function startRegistry() {
  if (!values.plugins) return {};
  return {
    PASEO_PLUGIN_REGISTRY: await startPluginRegistry(path.join(root, "registry"), port + 1000),
  };
}

async function connect() {
  const { DaemonClient } = await import(
    pathToFileURL(path.join(repoRoot, "packages/client/dist/daemon-client.js")).href
  );
  const { version } = JSON.parse(
    await readFile(path.join(repoRoot, "packages/app/package.json"), "utf8"),
  );
  const client = new DaemonClient({
    url: `ws://127.0.0.1:${port}/ws`,
    clientId: `parity-${randomUUID()}`,
    clientType: "cli",
    appVersion: version,
    webSocketFactory: (url, options) => new WebSocket(url, { headers: options?.headers }),
  });
  await client.connect();
  return client;
}

async function connectWhenReady(daemon) {
  const deadline = Date.now() + 90_000;
  let lastError;
  while (Date.now() < deadline) {
    if (daemon.exitCode !== null) throw new Error(`Daemon exited with code ${daemon.exitCode}`);
    try {
      return await connect();
    } catch (error) {
      lastError = error;
      await new Promise((resolve) => setTimeout(resolve, 250));
    }
  }
  throw new Error(`Daemon did not accept a client on port ${port}`, { cause: lastError });
}

async function seed(client) {
  const cwd = await createRepo();
  const created = await client.createWorkspace({
    source: { kind: "directory", path: cwd },
    title: "Parser cleanup",
  });
  if (!created.workspace) throw new Error(created.error ?? "Workspace was not created");
  const workspaceId = created.workspace.id;
  const agents = [];
  const seeded = [
    ...AGENTS,
    ...(values.markdown ? MARKDOWN_AGENTS : []),
    ...(values.mermaid ? MERMAID_AGENTS : []),
    ...(values.voice ? VOICE_AGENTS : []),
  ];
  const mock = { provider: "mock", modeId: "load-test", model: "e2e-fast-stream" };
  for (const { title, prompt, settles = true, providerOptions, provider } of seeded) {
    const agent = await client.createAgent({
      ...(provider ? { provider } : mock),
      cwd,
      workspaceId,
      title,
      initialPrompt: prompt,
      providerOptions,
    });
    if (settles) await client.waitForFinish(agent.id, 30_000);
    agents.push({ id: agent.id, title });
  }
  return { cwd, workspaceId, agents };
}

if (values.fresh) await rm(root, { recursive: true, force: true });
await mkdir(paseoHome, { recursive: true });
await mkdir(userHome, { recursive: true });
const configPath = path.join(paseoHome, "config.json");
if (!existsSync(configPath)) {
  const providers = {
    ...Object.fromEntries(REAL_PROVIDERS.map((id) => [id, { enabled: false }])),
    ...(values.voice ? VOICE_PROVIDER : {}),
  };
  const features = values.voice ? { features: VOICE_FEATURES } : {};
  await writeFile(
    configPath,
    `${JSON.stringify({ version: 1, agents: { providers }, ...features }, null, 2)}\n`,
  );
}

const registry = await startRegistry();
const daemon = spawn(process.execPath, ["dist/scripts/supervisor-entrypoint.js"], {
  cwd: serverDir,
  env: daemonEnvironment({ ...(await startVoice()), ...registry }),
  stdio: ["ignore", "inherit", "inherit"],
});
for (const signal of ["SIGINT", "SIGTERM"]) process.on(signal, () => daemon.kill(signal));
daemon.on("exit", (code) => process.exit(code ?? 1));

const client = await connectWhenReady(daemon);
if (!existsSync(statePath)) {
  const fixture = await seed(client);
  const state = { endpoint: `127.0.0.1:${port}`, serverId: SERVER_ID, paseoHome, ...fixture };
  await writeFile(statePath, `${JSON.stringify(state, null, 2)}\n`);
}
await client.close();
process.stdout.write(`PARITY READY ${await readFile(statePath, "utf8")}`);
