// @vitest-environment jsdom

import { cleanup, render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { KeyedLine } from "@/utils/highlight-cache";
import { HighlightedLines } from "./highlighted-content";

// GPUI is a native platform with the desktop's presentation.
vi.mock("@/constants/platform", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/constants/platform")>()),
  isNative: true,
  isWeb: false,
}));
vi.mock("@/constants/presentation", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/constants/presentation")>()),
  usesDesktopPresentation: true,
}));

function line(key: string, ...texts: string[]): KeyedLine {
  return {
    key,
    tokens: texts.map((text, index) => ({ key: `${key}-${index}`, token: { text, style: null } })),
  };
}

function lineHeights(lines: KeyedLine[]): string[] {
  const { container } = render(<HighlightedLines lines={lines} />);
  const surface = container.firstElementChild!;
  return Array.from(surface.children, (row) => getComputedStyle(row).height);
}

describe("blank lines on GPUI", () => {
  afterEach(cleanup);

  it("take no height, as an empty text in a browser", () => {
    const [text, blank] = lineHeights([line("a", "const a = 1;"), line("b", "")]);

    expect(blank).toBe("0px");
    expect(text).not.toBe("0px");
  });

  it("keep their height where a zero-width space stands for them", () => {
    const [noTokens] = lineHeights([line("a")]);

    expect(noTokens).not.toBe("0px");
  });
});
