import { beforeEach, describe, expect, it } from "vitest";
import { setTextHost } from "./dom/fonts";
import { setPageSize } from "./dom/geometry";
import { createHtmlDocument, type DomElement } from "./dom/nodes";
import { installWindow } from "./dom/window";
import { drawDiagram, viewOf } from "./isolate-drawing";

const page = createHtmlDocument();
installWindow(page);

/** Every character is half as wide as its font is large, and "p" has ink under the baseline. */
beforeEach(() => {
  setTextHost({
    pixelRatio: 2,
    measureText: (text, _families, size) => ({
      ascent: size * 0.8,
      descent: size * 0.2,
      xHeight: size * 0.5,
      offsets: Array.from({ length: text.length + 1 }, (_, index) => (index * size) / 2),
    }),
    inkBetween: (text, _families, size) =>
      [...text].flatMap((character, index) =>
        character === "p" ? [(index * size) / 2, ((index + 1) * size) / 2] : [],
      ),
    lineBreaks: (text) => [...text.matchAll(/ (?=\S)/g)].map(({ index }) => index + 1),
  });
});

function diagram(content: string, attributes = `viewBox="0 0 200 100"`): DomElement {
  setPageSize(200, 100);
  page.body!.innerHTML = `<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100" ${attributes}>${content}</svg>`;
  return page.querySelector("svg")!;
}

const draw = (content: string) => drawDiagram(diagram(content), 200, 100);
const label = (html: string, around = "") =>
  `<g ${around}><foreignObject x="10" y="20" width="150" height="40"><div xmlns="http://www.w3.org/1999/xhtml" style="font-size: 20px; line-height: 20px; color: #123456">${html}</div></foreignObject></g>`;

describe("the drawing of a diagram", () => {
  it("has the styles of the style sheet as attributes", () => {
    const [layer] = draw(
      `<style>.box { fill: #ff0000; stroke-width: 2px }</style><rect class="box" width="10" height="5"/>`,
    );

    expect(layer.svg).toContain(`<rect width="10" height="5" fill="#ff0000" stroke-width="2"/>`);
    expect(layer.svg).not.toContain("<style");
  });

  it("has text apart from the shapes, where the transforms around it put it", () => {
    const [layer] = draw(
      `<rect width="100" height="50"/><g transform="translate(10,20) scale(2)"><text x="5" y="8" font-size="10" fill="#00ff00">Hi</text></g>`,
    );

    expect(layer.svg).not.toContain("<text");
    expect(layer.texts).toMatchObject([
      { text: "Hi", x: 20, y: 36, width: 20, size: 20, color: "#00ff00", opacity: 1 },
    ]);
  });

  it("has turned text as outlines", () => {
    const [layer] = draw(`<text transform="rotate(90)" x="5" y="8">Up</text>`);

    expect(layer.texts).toEqual([]);
    expect(layer.outlines).toContain(">Up</text>");
  });

  it("starts a layer for a shape over text", () => {
    const layers = draw(
      `<text x="5" y="20">Under</text><rect x="100" width="10" height="10"/><rect width="50" height="50"/>`,
    );

    expect(layers).toHaveLength(2);
    expect(layers[0].texts).toHaveLength(1);
    expect(layers[0].svg).toContain(`x="100"`);
    expect(layers[1].texts).toHaveLength(0);
  });

  it("leaves out what is not shown", () => {
    const layers = draw(
      `<text style="display: none" x="5" y="8">A</text><text visibility="hidden" x="5" y="8">B</text>`,
    );

    expect(layers).toEqual([]);
  });

  it("breaks the lines of a label and gives each its color", () => {
    const [layer] = draw(label(`<b style="color: red">one two three</b> four`));

    // 150 wide, and a character is 10.
    expect(layer.texts.map(({ text, x, color }) => [text.trimEnd(), x, color])).toEqual([
      ["one two three", 10, "red"],
      ["four", 10, "#123456"],
    ]);
    expect(layer.texts[1].y - layer.texts[0].y).toBe(20);
  });

  it("applies text-transform before it measures", () => {
    const [layer] = draw(label(`<p style="text-transform: uppercase; margin: 0">straße</p>`));

    expect(layer.texts).toMatchObject([{ text: "STRASSE", width: 70 }]);
  });

  it("underlines a label in the color of what asks for it, with gaps for descenders", () => {
    const [layer] = draw(label("apa", `style="text-decoration: underline; color: blue"`));

    const lines = [
      ...layer.svg.matchAll(/<rect [^>]*? x="([\d.]+)"[^>]*? width="([\d.]+)"[^>]*?>/g),
    ];
    // The line is 2 thick, and ends as far from the "p" between 10 and 20.
    expect(lines.map(([, x, width]) => [Number(x), Number(width)])).toEqual([
      [0, 8],
      [22, 8],
    ]);
    for (const [line] of lines) expect(line).toContain(`fill="blue"`);
  });

  it("says how a filter around text brightens it", () => {
    const [layer] = draw(
      `<g style="filter: brightness(120%)"><text x="5" y="8">Lit</text></g><text x="50" y="8">Not</text>`,
    );

    expect(layer.texts.map(({ brightness }) => brightness)).toEqual([1.2, undefined]);
  });
});

describe("the view of a diagram", () => {
  it("is where the view box is among the whole pixels around it", () => {
    const [x, y, width, height] = viewOf(diagram("", `viewBox="0 0 200 99"`));

    expect([x, y, width, height]).toEqual([0, 0.5, 200, 99]);
  });

  it("is all of a diagram without a view box", () => {
    expect(viewOf(diagram("", ""))).toEqual([0, 0, 200, 100]);
  });
});
