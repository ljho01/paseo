// What the terminal scenes show: every kind of character and style a program can
// print, the same in every run. It then waits, so no prompt or exit message follows.
//
//   node terminal-card.mjs [card | scrollback | images]
//
// The images come once something is typed: a terminal that is opened later is told
// the text on the screen, and not the images.
const sgr = (codes, text) => `\x1b[${codes}m${text}\x1b[0m`;
const range = (count, draw) => Array.from({ length: count }, (_, index) => draw(index)).join("");

const COLORS = [
  range(8, (color) => sgr(30 + color, " text ")) + range(8, (color) => sgr(90 + color, " text ")),
  range(8, (color) => sgr(40 + color, " fill ")) + range(8, (color) => sgr(100 + color, " fill ")),
  range(8, (color) => sgr(`1;${30 + color}`, " bold ")),
  range(72, (step) => sgr(`48;5;${16 + step * 3}`, " ")),
  range(72, (step) => sgr(`48;2;${step * 3};${120 - step};${255 - step * 3}`, " ")),
];

const STYLES = [
  [1, "bold"],
  [2, "faint"],
  [3, "italic"],
  ["1;3", "bold italic"],
  [4, "underline"],
  ["4:2", "double"],
  ["4:3", "curly"],
  ["4:4", "dotted"],
  ["4:5", "dashed"],
  ["4;58;5;1", "colored"],
  [7, "inverse"],
  [9, "strike"],
  [53, "overline"],
]
  .map(([codes, name]) => sgr(codes, name))
  .join(" ");

const CARD = [
  "ABCDEFGHIJKLMNOPQRSTUVWXYZ abcdefghijklmnopqrstuvwxyz 0123456789",
  "() [] {} <> /\\ | !? @#$%^&* ~`'\" +-=_ ,.:; -> => != === <= >= // /* */ www",
  "The quick brown fox jumps over the lazy dog. iiiiiiiiii||||||||||mmmmmmmmmm",
  "",
  ...COLORS,
  "",
  STYLES,
  "",
  "┌──────┬──────┐ ╔══════╦══════╗ ╭──────┬──────╮ ┏━━━━━━┳━━━━━━┓ ┄┄┄┄ ┅┅┅┅ ╌╌╌╌",
  "│ 한글 │ abcd │ ║ 漢字 ║ abcd ║ │ かな │ abcd │ ┃ wide ┃ abcd ┃ ╱╲╳  ╱╲╳  ╎╎╎╎",
  "├──────┼──────┤ ╠══════╬══════╣ ├──────┼──────┤ ┣━━━━━━╋━━━━━━┫ ▁▂▃▄▅▆▇█▉▊▋▌▍▎▏",
  "└──────┴──────┘ ╚══════╩══════╝ ╰──────┴──────╯ ┗━━━━━━┻━━━━━━┛ ░░▒▒▓▓██▖▗▘▝▞▚",
  "⠁⠃⠇⠏⠟⠿⡿⣿ ▲▼◀▶ ●○◆◇■□ ✓✗ → ← ↑ ↓ ⎿ ⏺ … · •",
  "",
  "한국어 문장이 섞인 줄입니다. 日本語の行です。 中文字符。 １２３ ＡＢＣ",
  "🚀 👩‍💻 👨‍👩‍👧‍👦 🇰🇷 👍🏽 ❤️ ☂️ é ñ ก็",
  "",
  "https://example.test/docs?q=1#top and (https://example.test/a) and src/parser.ts:12:3",
  "\x1b]8;;https://example.test/hidden\x1b\\a hyperlink\x1b]8;;\x1b\\ and plain text",
  "",
  "needle one, Needle two, NEEDLE three",
];

const SCROLLBACK = Array.from({ length: 400 }, (_, line) =>
  line % 40 === 7 ? `line ${line} with a needle in it` : `line ${line}`,
);

/** An image in the Kitty graphics protocol, with a gradient in it. */
function image(width, height, control = "") {
  const pixels = Buffer.alloc(width * height * 4);
  for (let index = 0; index < width * height; index += 1) {
    const [x, y] = [index % width, Math.floor(index / width)];
    const onEdge = x === 0 || y === 0 || x === width - 1 || y === height - 1;
    const alpha = (x - width / 2) ** 2 + (y - height / 2) ** 2 < 64 ? 0 : 255;
    pixels.set(onEdge ? [255, 0, 0, 255] : [(x * 4) % 256, (y * 4) % 256, 160, alpha], index * 4);
  }
  const chunks = pixels.toString("base64").match(/.{1,4096}/g);
  return chunks
    .map((chunk, index) => {
      const more = index < chunks.length - 1 ? 1 : 0;
      const keys =
        index === 0 ? `a=T,q=2,f=32,s=${width},v=${height},${control}m=${more}` : `m=${more}`;
      return `\x1b_G${keys};${chunk}\x1b\\`;
    })
    .join("");
}

const IMAGES = [
  `its own size ${image(120, 68)} after`,
  `in ten columns and three rows ${image(120, 68, "c=10,r=3,")} after`,
  `in twenty columns ${image(120, 68, "c=20,")} after`,
  `a part of one ${image(120, 68, "x=20,y=17,w=60,h=34,")} after`,
];

const write = (lines) => process.stdout.write(`${lines.join("\r\n")}\r\n$ `);
// A bar that does not blink.
process.stdout.write("\x1b[6 q");
if (process.argv[2] === "images") {
  process.stdin.setRawMode(true);
  process.stdin.once("data", () => write(IMAGES));
} else {
  write(process.argv[2] === "scrollback" ? SCROLLBACK : CARD);
}
process.stdin.resume();
