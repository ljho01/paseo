// Gives a fixture daemon's repository a larger set of changes: every kind of file
// change, tabs, long lines, wide characters. `--large` adds a 10,000 line file, a
// minified line and many small files, for measuring scrolling. Run it against your
// own daemon, not the shared one.
//
//   PARITY_ROOT=<dir> node packages/app/gpui/parity/seed-changes.mjs [--large]
import { execFileSync } from "node:child_process";
import { mkdir, rm, writeFile } from "node:fs/promises";
import path from "node:path";
import { readState } from "./paths.mjs";

if (!process.env.PARITY_ROOT) throw new Error("Set PARITY_ROOT to your own fixture daemon's root");
const { cwd } = await readState();
const large = process.argv.includes("--large");

const git = (...args) =>
  execFileSync("git", args, {
    cwd,
    encoding: "utf8",
    env: {
      ...process.env,
      GIT_AUTHOR_DATE: "2026-01-15T10:00:00Z",
      GIT_COMMITTER_DATE: "2026-01-15T10:00:00Z",
      GIT_CONFIG_GLOBAL: "/dev/null",
    },
  });
const lines = (count, line) => Array.from({ length: count }, (_, index) => line(index));

async function write(file, content) {
  const target = path.join(cwd, file);
  await mkdir(path.dirname(target), { recursive: true });
  await writeFile(target, content);
}

const HANDLERS = lines(60, (index) =>
  [
    `export async function handle${index}(event: PointerEvent): Promise<number> {`,
    `  const items = await load("item-${index}", { limit: ${index * 10} });`,
    `  return items.filter((item) => item.id !== ${index} && item.kind === "selected").length;`,
    "}",
    "",
  ].join("\n"),
).join("\n");
const SERVER = `package main

import "fmt"

type Server struct {
	Name	string	// tabs align these
	Port	int	// 포트
}

func (s *Server) Start() error {
	if s.Port == 0 {
		return fmt.Errorf("no port for %s", s.Name)
	}
	for i := 0; i < 3; i++ {
		fmt.Println("starting", s.Name, i)
	}
	return nil
}
`;
const GUIDE = `# 파서 사용 안내

이 문서는 파서를 어떻게 쓰는지 설명합니다. 입력 문자열을 받아 토큰으로 나누고, 알 수 없는 문자는 오류로 모읍니다.

- 한글과 English가 한 줄에 섞여 있습니다.
- 日本語の行と emoji 🚀 👩‍💻 が続きます。
`;
const pixel = (value) =>
  Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, value, 0, 1, 2, 3]);

const BASE = {
  "assets/logo.png": pixel(1),
  "docs/guide.md": GUIDE,
  "server/main.go": SERVER,
  "src/handlers.ts": HANDLERS,
  "src/legacy.ts": "export const legacy = true;\nexport const version = 1;\n",
  "src/old-name.ts": lines(12, (index) => `export const value${index} = ${index};\n`).join(""),
};

if (!git("log", "--format=%s").includes("Add more files")) {
  for (const [file, content] of Object.entries(BASE)) await write(file, content);
  git("add", "--", ...Object.keys(BASE));
  git("commit", "-m", "Add more files");
}

await write("assets/logo.png", pixel(2));
await write(
  "docs/guide.md",
  GUIDE.replace("설명합니다", "자세히 설명합니다").concat(
    "- 새로 추가한 줄입니다. 이 줄은 좁은 열에서 줄바꿈이나 가로 스크롤이 필요할 만큼 충분히 길어야 하므로 문장을 조금 더 이어서 씁니다.\n",
  ),
);
await write(
  "server/main.go",
  SERVER.replace("i < 3", "i < 5").replace(
    "	return nil\n",
    '	defer func() {\n		fmt.Println("stopped",	s.Name)\n	}()\n	return nil\n',
  ),
);
await write(
  "src/handlers.ts",
  HANDLERS.replace('load("item-2"', 'loadCached("item-2"')
    .replace(
      "limit: 300",
      "limit: 300, order: { field: 'updatedAt', direction: 'descending' }, include: ['owner', 'labels']",
    )
    .replace("handle50(event: PointerEvent)", "handle50(event: PointerEvent | KeyboardEvent)"),
);
await rm(path.join(cwd, "src/legacy.ts"), { force: true });
if (git("ls-files", "src/old-name.ts")) git("mv", "src/old-name.ts", "src/renamed.ts");
await write(
  "src/renamed.ts",
  lines(12, (index) => `export const value${index} = ${index === 6 ? 600 : index};\n`).join(""),
);
await write("src/empty.ts", "");

const LARGE = {
  "zz-large/generated.ts": lines(10_000, (index) =>
    index % 25 === 24
      ? `const long${index} = compose(${lines(12, (n) => `step${index}_${n}`).join(", ")}, (event) => event.id !== ${index}); // a much longer line than the others\n`
      : `const handler${index} = (event) => event.id !== ${index} && run("${index}");\n`,
  ).join(""),
  "zz-large/bundle.min.js": `${lines(6_000, (index) => `function f${index}(a,b){return a===b?${index}:a+b}`).join(";")}\n`,
  ...Object.fromEntries(
    lines(150, (index) => [
      `zz-large/many/file-${String(index).padStart(3, "0")}.ts`,
      lines(8, (line) => `export const item${line} = "${index}-${line}";\n`).join(""),
    ]),
  ),
};
if (large) for (const [file, content] of Object.entries(LARGE)) await write(file, content);
else await rm(path.join(cwd, "zz-large"), { recursive: true, force: true });
