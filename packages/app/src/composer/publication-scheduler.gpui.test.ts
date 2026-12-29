import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { publicationScheduler } from "./publication-scheduler.gpui";

describe("publications of one frame", () => {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ["requestAnimationFrame", "setTimeout"] });
    vi.stubGlobal("window", globalThis);
  });
  afterEach(() => {
    vi.runAllTimers();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it("run in one task after paint, in the order they were staged", () => {
    const ran: string[] = [];
    publicationScheduler.schedule(() => ran.push("text"));
    publicationScheduler.schedule(() => ran.push("caret"));
    expect(vi.getTimerCount()).toBe(1);

    vi.advanceTimersToNextFrame();
    expect(ran).toEqual([]);
    vi.advanceTimersToNextTimer();
    expect(ran).toEqual(["text", "caret"]);
  });

  it("leaves out what was cancelled and takes what is staged later", () => {
    const ran: string[] = [];
    const cancel = publicationScheduler.schedule(() => ran.push("text"));
    cancel();
    publicationScheduler.schedule(() => ran.push("caret"));
    vi.runAllTimers();
    expect(ran).toEqual(["caret"]);

    publicationScheduler.schedule(() => ran.push("next"));
    vi.runAllTimers();
    expect(ran).toEqual(["caret", "next"]);
  });
});
