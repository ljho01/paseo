// The Markdown the renderer is compared on: one chat message per area, short
// enough to fit the capture window, and one file that holds all of it.
// daemon.mjs seeds it when it is started with --markdown.
import sharp from "sharp";

const fence = (language, code) => `\`\`\`${language}\n${code}\n\`\`\``;

const TEXT = `# Heading one

Plain text with **strong**, *emphasis*, ***both***, ~~struck out~~, \`inline code\`, **\`strong code\`** and [a link](https://example.com/docs "The docs").
A hard soft break puts this on its own line.

## Heading two with \`code\`

A longer paragraph that has to wrap keeps \`npm run build:client\`, \`packages/app/src/components/markdown/renderer.tsx\` and [\`linked code\`](https://example.com/code) on the same line grid as the text around them, also where a chip itself has to break.

### Heading three

한국어와 English가 섞인 문장에 \`코드 조각\`과 **굵은 글씨**, [링크](https://example.com/ko)가 있습니다. 줄이 넘어가면 단어가 아니라 글자 사이에서도 줄이 바뀝니다. 日本語の文章も同じ段落に入ります。

#### Heading four

Bare https://example.com/path?query=1 link, a file at src/parser.ts:12 and \`src/tokenizer.ts\`.

---

After the rule.`;

const CODE = `Highlighted code:

${fence(
  "ts",
  `import { tokenize, type Token } from "./tokenizer";

/** Parses one source string. */
export async function parse(source: string, limit = 100): Promise<Token[]> {
  const tokens = tokenize(source).filter((token) => token.kind !== "unknown" && token.offset < limit);
  return tokens.length > 0 ? tokens : []; // 빈 배열
}`,
)}

${fence("python", 'def greet(name: str) -> str:\n    """Say hello."""\n    return f"Hello, {name}!"')}

${fence("", "no language, just text\n  indented 한글 텍스트")}

${fence("diff", "@@ -1,3 +1,3 @@\n context\n-const a = 1;\n+const a = 2;")}

${fence("bash", 'npm run build -- --watch "$HOME/dir" && echo done')}

Last line.`;

const LISTS = `- First bullet
- Second bullet with \`code\` and a longer text that has to wrap so that the second row lines up with the first one and not with the marker
  - Nested bullet
    - Third level
  - Nested again
- Last bullet

1. First step
2. Second step
   1. Inner step
   2. Inner step two

   A paragraph inside the second step.
3. Third step

   ${fence("sh", "echo inside\n\techo tabbed").replaceAll("\n", "\n   ")}

10. Ten

- [ ] Open task
- [x] Finished task with **strong** text
- [ ] 할 일 항목
  - [x] Nested finished task`;

const QUOTES = `> A quote with **strong** text and \`code\`.
>
> Second paragraph of the quote, long enough to wrap onto another row so that the bar can be compared along its whole height next to the text.

> Outer
>
> > Inner quote
>
> - A list in a quote

> [!NOTE]
> A note with a [link](https://example.com).

> [!TIP]
> A tip.

> [!IMPORTANT]
> Something important.

> [!WARNING]
> A warning with \`code\`.

> [!CAUTION]
> Careful.`;

const TABLES = `| Name | Kind | Count |
| :--- | :---: | ---: |
| alpha | \`word\` | 1 |
| beta | **number** | 23,456 |
| 감마 | unknown | 7 |

| Option | Description | Default |
| --- | --- | --- |
| \`limit\` | The highest number of tokens that one call returns before it stops, counted after filtering. | 100 |
| \`mode\` | short | \`strict\` |

| Column one with a long title | Column two with a long title | Column three with a long title | Column four with a long title | Column five with a long title | Column six |
| --- | --- | --- | --- | --- | --- |
| packages/app/src/components/markdown/renderer.tsx | packages/app/src/components/markdown/styles.ts | packages/app/src/components/markdown/images.ts | value | value | value |

| Picture | Text |
| --- | --- |
| ![Icon](docs/images/icon.png) | An image in a cell |`;

const IMAGES = `![Wide picture](docs/images/wide.png)

Inline ![icon](docs/images/icon.png) icon, ![badge](docs/images/badge.svg) badge and ![wide](docs/images/wide.png) wide picture in a line.

![Vector picture](docs/images/drawing.svg)

![Animated picture](docs/images/animated.gif)`;

const VIDEO = `A video:

![Screen recording](docs/images/clip.mp4)

A missing picture:

![Nothing here](docs/images/missing.png)

[![Linked picture](docs/images/icon.png)](https://example.com/linked)`;

const MATH = `Inline $E = mc^2$, a fraction $\\frac{a+b}{c}$ and a sum $\\sum_{i=0}^{n} x_i$ sit on the line. 한글 옆의 $\\alpha + \\beta \\le \\gamma$ 수식.

$$
\\int_{-\\infty}^{\\infty} e^{-x^2}\\,dx = \\sqrt{\\pi}
$$

$$
\\begin{aligned}
f(x) &= \\left( \\frac{x^2 + 1}{x - 1} \\right)^3 \\\\
\\mathbf{A} &= \\begin{bmatrix} 1 & 2 \\\\ 3 & 4 \\end{bmatrix}
\\end{aligned}
$$

$$
a_1 + a_2 + a_3 + a_4 + a_5 + a_6 + a_7 + a_8 + a_9 + a_{10} + a_{11} + a_{12} + a_{13} + a_{14} + a_{15} + a_{16} + a_{17} + a_{18} + a_{19} + a_{20} = \\sum_{i=1}^{20} a_i
$$

A broken formula $\\frac{a$ stays readable.`;

const diagram = (source, indent = "") =>
  ["```mermaid", ...source.split("\n"), "```"].map((line) => `${indent}${line}`).join("\n");

const DIAGRAMS = `1. First step
2. Second step with a diagram

${diagram("flowchart LR\n  A[Start] --> B[End]", "   ")}

   Text after the diagram, in the item.
3. Third step

> Quote before
>
${diagram("flowchart LR\n  C[In] --> D[Quote]", "> ")}
>
> Quote after

Between **bold** text.

${diagram("flowchart LR\n  E[Top] --> F[Level]")}

Last line.`;

const MESSAGES = {
  "Markdown text": TEXT,
  "Markdown code": CODE,
  "Markdown lists": LISTS,
  "Markdown quotes": QUOTES,
  "Markdown tables": TABLES,
  "Markdown images": IMAGES,
  "Markdown video": VIDEO,
  "Markdown math": MATH,
  "Markdown diagrams": DIAGRAMS,
};

export const MARKDOWN_AGENTS = Object.entries(MESSAGES).map(([title, response]) => ({
  title,
  prompt: title,
  providerOptions: { mockAssistantResponse: response },
}));

const svg = (width, height, body) =>
  `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}">${body}</svg>\n`;

const DRAWING = svg(
  320,
  120,
  '<rect width="320" height="120" rx="12" fill="#2f6feb"/><circle cx="60" cy="60" r="36" fill="#fff"/><path d="M120 90 L180 30 L240 90 Z" fill="#ffd33d"/>',
);
const BADGE = svg(
  90,
  20,
  '<rect width="90" height="20" rx="3" fill="#555"/><rect x="45" width="45" height="20" rx="3" fill="#4c1"/>',
);

const stripes = (width, height) =>
  sharp(
    Buffer.from(
      svg(
        width,
        height,
        `<rect width="${width}" height="${height}" fill="#c0392b"/><rect x="${width / 4}" width="${width / 2}" height="${height}" fill="#2980b9"/>`,
      ),
    ),
  )
    .png()
    .toBuffer();

async function animatedGif() {
  const [width, height] = [120, 80];
  const frames = [
    [220, 60, 60],
    [60, 180, 90],
    [60, 100, 220],
    [230, 180, 40],
  ];
  const pixels = Buffer.concat(
    frames.map((color) => Buffer.alloc(width * height * 3, Buffer.from(color))),
  );
  return sharp(pixels, {
    raw: { width, height: height * frames.length, channels: 3, pageHeight: height },
  })
    .gif({ delay: frames.map(() => 400), loop: 0 })
    .toBuffer();
}

/** Workspace files: the pictures the messages show, and every message as one document. */
export async function markdownFiles() {
  const images = {
    "wide.png": await stripes(640, 240),
    "icon.png": await stripes(48, 48),
    "badge.svg": BADGE,
    "drawing.svg": DRAWING,
    "animated.gif": await animatedGif(),
    // Too short to play. Both clients only have to show that a video is here.
    "clip.mp4": Buffer.from("AAAAHGZ0eXBpc29tAAACAGlzb21pc28ybXA0MQ==", "base64"),
  };
  const names = Object.keys(images).map((name) => [`docs/images/${name}`, images[name]]);
  const documents = Object.entries(MESSAGES).map(([title, text]) => [
    `docs/${title.toLowerCase().replace(" ", "-")}.md`,
    text.replaceAll("](docs/images/", "](images/"),
  ]);
  return Object.fromEntries([...names, ...documents]);
}
