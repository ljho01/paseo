import { describe, expect, it } from "vitest";
import { createFollowOutput, type FollowOutputState } from "./follow-output";

const VIEWPORT_HEIGHT = 500;

function setup() {
  const changes: FollowOutputState[] = [];
  const follow = createFollowOutput((state) => changes.push(state));
  const scrolled = (offsetY: number, contentHeight: number, isJumpSettling = false) =>
    follow.scrolled(
      { offsetY, contentHeight, viewportHeight: VIEWPORT_HEIGHT },
      { isJumpSettling },
    );
  return { follow, changes, scrolled };
}

describe("follow output", () => {
  it("keeps following while the end moves with the content", () => {
    const { follow, scrolled } = setup();
    scrolled(1500, 2000);
    scrolled(1900, 2400);
    scrolled(1200, 1700);
    expect(follow.state()).toBe("following");
  });

  it("detaches on a short scroll up, also when the content grew under it", () => {
    const { follow, scrolled } = setup();
    scrolled(1500, 2000);
    scrolled(1497, 2000);
    expect(follow.state()).toBe("detached");

    const streaming = setup();
    streaming.scrolled(1500, 2000);
    streaming.scrolled(1497, 2600);
    expect(streaming.follow.state()).toBe("detached");
  });

  it("adds up scrolls too short to leave the end on their own", () => {
    const { follow, scrolled } = setup();
    scrolled(1500, 2000);
    scrolled(1499.5, 2000);
    scrolled(1499.1, 2000);
    expect(follow.state()).toBe("following");
    scrolled(1498.4, 2000);
    expect(follow.state()).toBe("detached");
  });

  it("resumes at the end only when the reader scrolls down to it", () => {
    const { follow, changes, scrolled } = setup();
    scrolled(1500, 2000);
    scrolled(1200, 2000);
    scrolled(1400, 2000);
    expect(follow.state()).toBe("detached");
    scrolled(1500, 2000);
    expect(changes).toEqual(["detached", "following"]);

    // The content shrank to the reader, who did not scroll.
    scrolled(1100, 2000);
    scrolled(1100, 1600);
    expect(follow.state()).toBe("detached");
  });

  it("stays detached where a jump lands", () => {
    const { follow, scrolled } = setup();
    scrolled(1000, 2000);
    follow.detach();
    scrolled(1500, 2000, true);
    expect(follow.state()).toBe("detached");
  });

  it("does not take a jump to the end for a scroll up", () => {
    const { follow, scrolled } = setup();
    scrolled(1500, 2000);
    scrolled(300, 2000);
    follow.follow();
    scrolled(300, 2000);
    expect(follow.state()).toBe("following");
    scrolled(1500, 2000);
    expect(follow.state()).toBe("following");
  });

  it("ignores scrolls during a hold and resumes from its end", () => {
    const { follow, scrolled } = setup();
    scrolled(1500, 2000);
    follow.hold();
    scrolled(1400, 2000);
    expect(follow.state()).toBe("held");
    follow.release({ isAtEnd: false });
    expect(follow.state()).toBe("detached");
    follow.hold();
    follow.release({ isAtEnd: true });
    expect(follow.state()).toBe("following");
  });
});
