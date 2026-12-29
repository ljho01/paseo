import path from "node:path";
import { describe, expect, it } from "vitest";
import { isAbsolute, relative, resolve } from "./node-path.js";

const PATHS = ["/", "/a", "/a/b", "/a/b/", "/a/../c", "/a/./b/../b/d", "/ab", "/a//b", "/../x"];

describe("node-path", () => {
  it("answers as Node does", () => {
    for (const from of PATHS) {
      expect(isAbsolute(from)).toBe(true);
      for (const to of [...PATHS, "b", "../b", "./b/c/..", ".", ""]) {
        expect(resolve(from, to), `${from} ${to}`).toBe(path.posix.resolve(from, to));
        const target = path.posix.resolve(from, to);
        expect(relative(from, target), `${from} ${to}`).toBe(path.posix.relative(from, target));
      }
    }
    expect(isAbsolute("a/b")).toBe(false);
  });
});
