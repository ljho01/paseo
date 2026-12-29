import { readFileSync } from "node:fs";
import path from "node:path";
import vm from "node:vm";
import { describe, expect, it } from "vitest";
import { DIAGRAMS } from "../../../../../../gpui/parity/mermaid-fixture.mjs";
import type { DiagramAnswer } from "./isolate-page";

const SCRIPT = path.join(
  import.meta.dirname,
  "../../../../../../../paseo-mermaid/desktop/src/runtime.gen.js",
);

/** The script in a context with nothing but the language, as the engine of the desktop app has it. */
function startRuntime() {
  const answers: DiagramAnswer[] = [];
  const context = vm.createContext(
    {
      hostMeasureText: (text: string, _families: string, size: number) => [
        size * 0.8,
        size * 0.2,
        size * 0.5,
        ...Array.from({ length: text.length + 1 }, (_, index) => (index * size) / 2),
      ],
      hostInkBetween: () => [],
      hostLineBreaks: (text: string) =>
        [...text.matchAll(/ (?=\S)/g)].map(({ index }) => index + 1),
      hostPost: (json: string) => answers.push(JSON.parse(json)),
    },
    { microtaskMode: "afterEvaluate" },
  );
  vm.runInContext(readFileSync(SCRIPT, "utf8"), context);
  return (source: string, colorScheme: "light" | "dark" = "light"): DiagramAnswer | undefined => {
    answers.length = 0;
    const request = { source, colorScheme, frameWidth: 772, screenWidth: 1512, pixelRatio: 2 };
    const json = JSON.stringify({ ...request, thinGanttLabels: true });
    vm.runInContext(`renderDiagram(${JSON.stringify(json)})`, context);
    for (let turn = 0; answers.length === 0 && turn < 5000; turn += 1) {
      vm.runInContext("advanceTimers()", context);
    }
    return answers[0];
  };
}

const render = startRuntime();

describe("the Mermaid script of the desktop app", () => {
  it.each(Object.entries(DIAGRAMS))("draws the %s diagram", (_name, source) => {
    const answer = render(source);

    expect(answer).toMatchObject({ width: expect.any(Number), height: expect.any(Number) });
    const layers = answer && "layers" in answer ? answer.layers : [];
    expect(layers.length).toBeGreaterThan(0);
    const drawn = JSON.stringify(layers);
    expect(drawn).not.toMatch(/NaN|undefined|Infinity/);
  });

  it("says that it cannot draw what Mermaid does not understand, and goes on", () => {
    expect(render("flowchart LR\n  A[unclosed --> B")).toEqual({ failed: true });
    expect(render("flowchart LR\n  A --> B")).toMatchObject({ layers: expect.any(Array) });
  });

  it("draws in the colors of the color scheme", () => {
    const source = "flowchart LR\n  A --> B";

    expect(render(source, "dark")).not.toEqual(render(source, "light"));
  });
});
