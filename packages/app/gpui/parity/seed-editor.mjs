// Gives a fixture daemon's repository a `code` folder for the file editor: many
// languages, tabs, wide characters, wrapped Markdown, CRLF, a very long line, and
// files of 10,000 and 100,000 lines. Run it again to undo what a test edited. Run
// it against your own daemon, not the shared one.
//
//   PARITY_ROOT=<dir> node packages/app/gpui/parity/seed-editor.mjs
import { mkdir, rm, writeFile } from "node:fs/promises";
import path from "node:path";
import { readState } from "./paths.mjs";

if (!process.env.PARITY_ROOT) throw new Error("Set PARITY_ROOT to your own fixture daemon's root");
const { cwd } = await readState();
const lines = (count, line) => Array.from({ length: count }, (_, index) => line(index)).join("\n");

const HANDLER = (index) =>
  [
    `/** Loads item ${index}. */`,
    `export async function handle${index}(event: PointerEvent): Promise<number> {`,
    `  const items = await load("item-${index}", { limit: ${index * 10} });`,
    `  return items.filter((item) => item.id !== ${index} && item.kind === "selected").length;`,
    "}",
  ].join("\n");

const FILES = {
  "app.tsx": `import { useState, type ReactNode } from "react";

const LIMIT = 1_000;
const PATTERN = /([a-z]+)|([0-9]+)/gi;

interface Props {
  title: string;
  children?: ReactNode;
}

/** Shows a list, and says how long it is. */
export function List({ title, children }: Props) {
  const [open, setOpen] = useState<boolean>(false);
  // 한국어 주석과 日本語 그리고 이모지 🚀 👩‍💻 가 섞인 줄
  const label = \`\${title} (\${LIMIT})\`;
  if (!open) return null;
  return (
    <section className="list" onClick={() => setOpen((value) => !value)}>
      <h2>{label}</h2>
      {children ?? <p>Nothing here &amp; nowhere else</p>}
    </section>
  );
}

class Store<T extends object> {
  private items = new Map<string, T>();
  get(key: string): T | undefined {
    return this.items.get(key);
  }
}

export const store = new Store<{ name: string }>();
export const LONG_LINE = 'a line that is long enough to scroll sideways in every window that this fixture is opened in, so that the horizontal scrollbar and the sticky gutter both show up in the capture';
`,
  "crlf.txt": "first\r\nsecond\r\nthird\r\n",
  "data.json": `{\n  "name": "aurora",\n  "count": 12,\n  "nested": { "on": true, "off": null, "list": [1, 2.5, -3e2] }\n}\n`,
  "empty.ts": "",
  "main.py": `import os\nfrom dataclasses import dataclass\n\n\n@dataclass\nclass Item:\n    """One item."""\n\n    name: str\n    size: int = 0\n\n    def grow(self, by: int) -> "Item":\n        # 크기를 늘립니다\n        return Item(self.name, self.size + by)\n\n\nif __name__ == "__main__":\n    print(f"{Item('a').grow(3)!r}", os.getcwd())\n`,
  "minified.js": `${Array.from({ length: 4000 }, (_, index) => `function f${index}(a,b){return a+b*${index}}`).join(";")}\n`,
  "notes.md": `# Notes\n\nA paragraph that is long enough to wrap in every window that this fixture is opened in, because Markdown is the one kind of file whose lines wrap in Source, and the rows after the first start at the left edge of the text.\n\n- 긴 한국어 문장도 창의 너비에 맞추어 줄이 바뀌어야 하고, 낱말 사이가 아니라 글자 사이에서도 줄이 바뀔 수 있어서 이 문장을 충분히 길게 썼습니다.\n- **bold**, *emphasis*, \`code\`, [link](https://paseo.sh)\n\n\`\`\`ts\nconst value = 1;\n\`\`\`\n\n> A quote\n\nhttps://paseo.sh/a/very/long/path/that/has/no/spaces/at/all/and/so/has/to/break/somewhere/inside/of/itself/when/the/window/is/narrow/enough/for/that\n`,
  "page.html": `<!doctype html>\n<html lang="en">\n  <head>\n    <style>\n      body { color: #333; margin: 0 auto; }\n    </style>\n  </head>\n  <body>\n    <!-- a comment -->\n    <p class="lead">Hello <b>there</b></p>\n    <script>\n      const a = 1;\n    </script>\n  </body>\n</html>\n`,
  "server.go": `package main\n\nimport "fmt"\n\ntype Server struct {\n\tName\tstring\t// tabs align these\n\tPort\tint\t// 포트\n}\n\nfunc (s *Server) Start() error {\n\tif s.Port == 0 {\n\t\treturn fmt.Errorf("no port for %s", s.Name)\n\t}\n\tfor i := 0; i < 3; i++ {\n\t\tfmt.Println("starting", s.Name, i)\n\t}\n\treturn nil\n}\n`,
  "style.css": `:root {\n  --accent: #20744a;\n}\n\n.list > h2:hover {\n  color: var(--accent);\n  padding: 4px 8px;\n  transition: color 120ms ease-in-out;\n}\n`,
  "ten-thousand.ts": `${lines(2000, HANDLER)}\n`,
  "hundred-thousand.ts": `${lines(100_000, (index) => `f(${index % 1000});`)}\n`,
  "hundred-thousand-large.ts": `${lines(20_000, HANDLER)}\n`,
};

const folder = path.join(cwd, "code");
await rm(folder, { recursive: true, force: true });
await mkdir(folder, { recursive: true });
for (const [name, content] of Object.entries(FILES)) {
  await writeFile(path.join(folder, name), content);
}
console.log(`Wrote ${Object.keys(FILES).length} files to ${folder}`);
