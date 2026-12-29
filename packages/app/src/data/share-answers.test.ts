import { describe, expect, it } from "vitest";
import { shareAnswers } from "./share-answers";

describe("shareAnswers", () => {
  it("keeps the previous answer when only the request differs", () => {
    const previous = { requestId: "1", branch: "main", files: [{ path: "a" }] };

    expect(shareAnswers(previous, { requestId: "2", branch: "main", files: [{ path: "a" }] })).toBe(
      previous,
    );
  });

  it("looks into an answer that carries another one", () => {
    const previous = { requestId: "1", pr: { requestId: "2", title: "Fix" } };

    expect(shareAnswers(previous, { requestId: "3", pr: { requestId: "4", title: "Fix" } })).toBe(
      previous,
    );
    expect(
      shareAnswers(previous, { requestId: "3", pr: { requestId: "4", title: "Fix it" } }),
    ).toEqual({ requestId: "3", pr: { requestId: "4", title: "Fix it" } });
  });

  it("takes a changed answer and keeps the parts that did not change", () => {
    const previous = { requestId: "1", branch: "main", files: [{ path: "a" }] };
    const next = { requestId: "2", branch: "feature", files: [{ path: "a" }] };

    const shared = shareAnswers(previous, next) as typeof previous;

    expect(shared).toEqual(next);
    expect(shared.files).toBe(previous.files);
  });

  it("takes an answer that gained or lost a field", () => {
    const previous = { requestId: "1", branch: "main" };

    expect(shareAnswers(previous, { requestId: "2", branch: "main", dirty: true })).toEqual({
      requestId: "2",
      branch: "main",
      dirty: true,
    });
    expect(shareAnswers(previous, { requestId: "2" })).toEqual({ requestId: "2" });
  });

  it("shares data without a request id as before", () => {
    const previous = [{ id: 1 }, { id: 2 }];

    expect(shareAnswers(previous, [{ id: 1 }, { id: 2 }])).toBe(previous);
    expect(shareAnswers(undefined, previous)).toBe(previous);
  });
});
