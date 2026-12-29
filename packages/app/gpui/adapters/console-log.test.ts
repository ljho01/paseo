import { expect, test } from "vitest";
// @ts-expect-error -- The adapters are plain JavaScript.
import { copyConsole } from "./console-log-ops";

test("the log gets what the console prints, as text", () => {
  const printed: unknown[][] = [];
  const target = {
    log: (...values: unknown[]) => printed.push(values),
    error: (...values: unknown[]) => printed.push(values),
  };
  const lines: string[] = [];
  copyConsole(target, (level: string, message: string) => lines.push(`${level} ${message}`));
  const cycle: Record<string, unknown> = {};
  cycle.self = cycle;

  target.log("opened", 2, { id: "a", cause: new Error("gone") }, undefined);
  target.error("failed", new TypeError("no"));
  target.log(cycle);

  expect(printed).toHaveLength(3);
  expect(lines[0]).toBe('info opened 2 {"id":"a","cause":"Error: gone"} undefined');
  expect(lines[1]).toMatch(/^error failed TypeError: no\n\s+at /);
  expect(lines[2]).toBe("info [object Object]");
});
