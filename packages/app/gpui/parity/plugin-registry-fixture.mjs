// A plugin registry of our own: its listings, its pictures and the Git repositories it installs
// from. Nothing in it comes from paseo.sh. `POST /publish/<version>/<name>` lists another version of
// a plugin, counted from 0, so an installed one has an update.
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import path from "node:path";
import { pathToFileURL } from "node:url";
import sharp from "sharp";

const AUTHOR = { github: "paseo-parity-fixture", name: "Parity Fixture" };
const DATE = "2026-01-15T09:00:00Z";

function manifest(id, name, paseo = ">=0.8.0") {
  const description = `The ${name} plugin.`;
  return JSON.stringify({ id, name, description, requirements: { paseo } }, null, 2);
}

function client(greeting) {
  return `import type { PluginClientContext, PluginSurfaceProps } from "@getpaseo/plugin/client";
import { SettingsCard, SettingsRow, SettingsSection } from "@getpaseo/plugin/client/ui";
import { Text } from "react-native";

function Settings({ theme }: PluginSurfaceProps) {
  return (
    <SettingsSection title="Clock">
      <SettingsCard>
        <SettingsRow label="Greeting">
          <Text style={{ color: theme.colors.foregroundMuted }}>${greeting}</Text>
        </SettingsRow>
      </SettingsCard>
    </SettingsSection>
  );
}

export default function contribute(client: PluginClientContext) {
  client.addSettingsScreen({ id: "clock", title: "Clock", icon: "Clock", Component: Settings });
  return () => {};
}
`;
}

/** Each version is one commit. */
const PLUGINS = {
  clock: [
    { "paseo-plugin.json": manifest("clock", "Clock"), "index.client.tsx": client("Hello") },
    { "paseo-plugin.json": manifest("clock", "Clock"), "index.client.tsx": client("Good day") },
  ],
  // The daemon cannot build it.
  unbuildable: [
    {
      "paseo-plugin.json": manifest("unbuildable", "Unbuildable"),
      "index.client.tsx": 'import { missing } from "./not-there";\nexport default () => missing;\n',
    },
  ],
  // The app cannot start it.
  crashing: [
    {
      "paseo-plugin.json": manifest("crashing", "Crashing"),
      "index.client.tsx":
        'export default function contribute() {\n  throw new Error("The clockwork is stuck");\n}\n',
    },
  ],
  // The daemon cannot start it.
  "crashing-server": [
    {
      "paseo-plugin.json": manifest("crashing-server", "Crashing server"),
      "index.server.ts":
        'export default function contribute() {\n  throw new Error("The server has no springs");\n}\n',
    },
  ],
  "from-the-future": [
    {
      "paseo-plugin.json": manifest("from-the-future", "From the future", ">=99.0.0"),
      "index.client.tsx": client("Later"),
    },
  ],
  // Its next version does not build, so the update fails.
  fragile: [
    { "paseo-plugin.json": manifest("fragile", "Fragile"), "index.client.tsx": client("Careful") },
    {
      "paseo-plugin.json": manifest("fragile", "Fragile"),
      "index.client.tsx": 'import "./not-there";\n',
    },
  ],
};

const README = `# Clock

Shows the time in **every** time zone, with \`UTC\` first.

- Follows the system's format
- 한국어와 日本語도 됩니다
- Links open [the documentation](https://paseo.sh/docs)

## Use it

\`\`\`ts
export const zones = ["Asia/Seoul", "Europe/Berlin"];
\`\`\`

| Zone | Offset |
| --- | --- |
| Seoul | +9 |
| Berlin | +1 |

> A plugin runs with your permissions.

1. Install it.
2. Open its settings.
`;

const FILLERS = [
  ["abacus", "Abacus", "Counts beads.", ["productivity"], 12],
  ["barometer", "Barometer", "Reads the pressure of the build queue.", ["monitoring"], 380],
  ["compass", "Compass", "Points at the file you were in before this one.", ["editor"], 1240],
  ["drum", "Drum", "Beats when an agent finishes.", ["productivity"], 45],
  [
    "encyclopedia",
    "Encyclopedia of everything that was ever written down",
    "A description that is long enough to need a second line in the list and a third one in a card, so that both apps have to cut it at the same word.",
    ["editor", "productivity", "monitoring"],
    52_300,
  ],
  ["한글", "한글 이름", "한국어 설명이 있는 항목입니다.", ["editor"], 7],
];

function git(cwd, ...args) {
  return execFileSync("git", args, {
    cwd,
    encoding: "utf8",
    stdio: ["ignore", "pipe", "ignore"],
    env: {
      ...process.env,
      GIT_AUTHOR_DATE: DATE,
      GIT_COMMITTER_DATE: DATE,
      GIT_CONFIG_GLOBAL: "/dev/null",
    },
  }).trim();
}

/** Writes a plugin's repository and returns its commits, oldest first. */
async function repository(folder, versions) {
  if (!existsSync(path.join(folder, ".git"))) {
    await mkdir(folder, { recursive: true });
    git(folder, "init", "-b", "main");
    git(folder, "config", "user.name", "Parity Fixture");
    git(folder, "config", "user.email", "parity@paseo.test");
    git(folder, "config", "commit.gpgsign", "false");
    for (const [index, files] of versions.entries()) {
      for (const [file, content] of Object.entries(files)) {
        await writeFile(path.join(folder, file), content);
      }
      git(folder, "add", ".");
      git(folder, "commit", "-m", `Version ${index + 1}`);
    }
  }
  return git(folder, "rev-list", "--reverse", "HEAD").split("\n");
}

function drawing(width, height, from, to, label) {
  return Buffer.from(
    `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}">
      <defs><linearGradient id="g" x2="1" y2="1"><stop stop-color="${from}"/><stop offset="1" stop-color="${to}"/></linearGradient></defs>
      <rect width="100%" height="100%" fill="url(#g)"/>
      <circle cx="${width / 2}" cy="${height / 2}" r="${height / 3}" fill="none" stroke="white" stroke-width="${height / 20}"/>
      <path d="M${width / 2} ${height / 2}v-${height / 5}M${width / 2} ${height / 2}h${height / 7}" stroke="white" stroke-width="${height / 20}" stroke-linecap="round"/>
      <text x="16" y="${height - 16}" font-family="Helvetica" font-size="${height / 16}" fill="white">${label}</text>
    </svg>`,
  );
}

async function pictures() {
  const icon = sharp(drawing(128, 128, "#0ea5e9", "#6366f1", ""));
  const wide = sharp(drawing(1280, 720, "#0f766e", "#84cc16", "Zones"));
  const tall = sharp(drawing(720, 1280, "#be123c", "#f59e0b", "Tall"));
  return {
    "clock.png": ["image/png", await icon.png().toBuffer()],
    "zones.png": ["image/png", await wide.clone().png().toBuffer()],
    "zones.webp": ["image/webp", await wide.clone().webp().toBuffer()],
    "tall.jpg": ["image/jpeg", await tall.jpeg().toBuffer()],
  };
}

const review = {
  status: "approved",
  score: 3,
  reviewedAt: DATE,
  reviewUrl: "https://paseo.sh/review",
  policyUrl: "https://paseo.sh/policy",
  platforms: ["macos", "linux"],
  notes: [
    {
      id: "network",
      label: "Asks a time server",
      summary: "It reads the time from a server once an hour.",
      details: "The request carries no data about you.",
    },
  ],
  passed: [
    { id: "source", label: "Source matches the package", summary: "Built from the listed commit." },
    { id: "secrets", label: "No secrets", summary: "Nothing in the repository looks like one." },
  ],
  capabilities: [{ id: "settings", label: "Adds a settings page", summary: "One screen." }],
};

const health = {
  grade: "good",
  summary: "Looked after.",
  signals: [
    { id: "hygiene", summary: "Has a license and a changelog." },
    { id: "maintenance", summary: "Last change two weeks ago." },
    { id: "responsiveness", summary: "Answers within three days." },
    { id: "adoption", summary: "1,900 installs." },
  ],
};

/** Serves the registry, with its repositories under `folder`, and returns its address. */
export async function startPluginRegistry(folder, port) {
  const images = await pictures();
  const commits = {};
  for (const [name, versions] of Object.entries(PLUGINS)) {
    commits[name] = await repository(path.join(folder, name), versions);
  }
  const published = Object.fromEntries(Object.keys(PLUGINS).map((name) => [name, 0]));

  const listing = (origin, name) => {
    const [first] = PLUGINS[name];
    const { name: title, description } = JSON.parse(first["paseo-plugin.json"]);
    const remote = pathToFileURL(path.join(folder, name)).href;
    const commit = commits[name][published[name]];
    return {
      id: `parity/${name}`,
      name: title,
      description,
      categories: ["productivity"],
      author: AUTHOR,
      repository: { url: "https://example.com/plugins", commit },
      artifact: { kind: "git", remote, commit },
      media: [],
      submittedAt: DATE,
      reviewedAt: DATE,
      updatedAt: DATE,
      publishedAt: DATE,
      installs: 3,
      ...(name === "clock" && {
        description: "Shows the time in every time zone.",
        license: "MIT",
        icon: `${origin}/pictures/clock.png`,
        media: ["zones.png", "tall.jpg", "zones.webp", "missing.png"].map(
          (file) => `${origin}/pictures/${file}`,
        ),
        requirements: { paseo: ">=0.8.0" },
        links: [
          { label: "Website", url: "https://example.com/clock", icon: "globe" },
          { label: "Changelog", url: "https://example.com/changelog", icon: "changelog" },
        ],
        funding: [{ url: "https://github.com/sponsors/paseo-parity-fixture" }],
        installs: 1_900,
        scorecardSummary: {
          health: { grade: "good" },
          review: { status: "approved", score: 3, noteCount: 1 },
        },
      }),
    };
  };
  const filler = ([slug, name, description, categories, installs], index) => ({
    id: `parity/${/^[a-z]+$/.test(slug) ? slug : `filler-${index}`}`,
    name,
    description,
    categories,
    author: index % 2 ? AUTHOR : { github: "paseo-parity-other", name: "Someone Else" },
    repository: { url: "https://example.com/plugins" },
    artifact: {
      kind: "npm",
      package: `parity-${index}`,
      version: `1.${index}.0`,
      resolved: "https://example.com/plugin.tgz",
      integrity: "sha512-AA==",
    },
    media: [],
    submittedAt: DATE,
    reviewedAt: DATE,
    updatedAt: `2026-01-${10 + index}T09:00:00Z`,
    publishedAt: DATE,
    installs,
  });
  const detail = (origin, name) => ({
    ...listing(origin, name),
    readme: name === "clock" ? README : `# ${name}\n\nA plugin of the fixture.\n`,
    ...(name === "clock" && {
      health,
      review,
      history: commits.clock
        .slice(0, published.clock + 1)
        .toReversed()
        .map((commit, index, all) => ({
          label: `v1.${all.length - index - 1}.0`,
          kind: "git",
          commit,
          publishedAt: DATE,
          url: "https://example.com/release",
          reviewUrl: "https://example.com/review",
        })),
    }),
  });

  const server = createServer((request, response) => {
    const origin = `http://${request.headers.host}`;
    const [, kind, ...rest] = decodeURIComponent(new URL(request.url, origin).pathname).split("/");
    const name = rest.at(-1)?.replace(/\.json$/, "");
    const json = (value) => {
      response.setHeader("content-type", "application/json");
      response.end(JSON.stringify(value));
    };
    if (kind === "index.json") {
      return json({
        schemaVersion: 1,
        registry: { name: "Parity", url: origin, reviewPolicyUrl: "https://example.com/policy" },
        categories: [
          { slug: "productivity", label: "Productivity" },
          { slug: "monitoring", label: "Monitoring" },
          { slug: "editor", label: "Editor" },
        ],
        plugins: [
          ...Object.keys(PLUGINS).map((key) => listing(origin, key)),
          ...FILLERS.map(filler),
        ],
        featured: ["parity/clock", "parity/compass", "parity/encyclopedia"],
        generatedAt: DATE,
      });
    }
    if (kind === "plugins" && PLUGINS[name]) return json(detail(origin, name));
    if (kind === "plugins") {
      const known = FILLERS.map(filler).find(({ id }) => id === `parity/${name}`);
      if (known) return json({ ...known, readme: `# ${known.name}\n\n${known.description}\n` });
    }
    if (kind === "publish" && request.method === "POST" && commits[name]) {
      published[name] = Math.min(Number(rest[0]), commits[name].length - 1);
      return json({ commit: commits[name][published[name]] });
    }
    if (kind === "pictures" && images[name]) {
      response.setHeader("content-type", images[name][0]);
      return response.end(images[name][1]);
    }
    response.statusCode = 404;
    return response.end();
  });
  await new Promise((resolve) => server.listen(port, "127.0.0.1", resolve));
  server.unref();
  return `http://127.0.0.1:${port}`;
}
