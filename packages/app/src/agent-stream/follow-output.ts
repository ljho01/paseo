export interface FollowOutputGeometry {
  offsetY: number;
  contentHeight: number;
  viewportHeight: number;
}

/**
 * - `following`: the end pin keeps the end of the content in view.
 * - `detached`: the reader scrolled away; the rows they see stay where they are.
 * - `held`: a disclosure keeps one row in place until its change has been laid out.
 */
export type FollowOutputState = "following" | "detached" | "held";

export interface FollowOutput {
  state(): FollowOutputState;
  /** An explicit jump to the end. */
  follow(): void;
  detach(): void;
  hold(): void;
  release(input: { isAtEnd: boolean }): void;
  scrolled(geometry: FollowOutputGeometry, input: { isJumpSettling: boolean }): void;
}

// Within this distance the list counts as at its end, as on web (strategy-web.tsx).
export const FOLLOW_OUTPUT_END_PX = 1;
const ROUNDING_PX = 0.5;

export function distanceFromContentEnd(geometry: FollowOutputGeometry): number {
  return Math.max(0, geometry.contentHeight - geometry.viewportHeight - geometry.offsetY);
}

/**
 * Mirrors the end pin of a scroll view with `repinToEnd` from its scroll events. The scroll view
 * itself releases and takes the pin in the event that moves it, so a fast reply cannot scroll the
 * reader before JavaScript hears of the scroll.
 *
 * Every event a pinned scroll view sends is at its end, content growth and shrinkage included. One
 * that is short of the end and above where the end last was is the reader scrolling up.
 */
export function createFollowOutput(onChange: (state: FollowOutputState) => void): FollowOutput {
  let state: FollowOutputState = "following";
  let offsetY = 0;
  let endOffsetY = 0;

  const set = (next: FollowOutputState) => {
    if (next === state) return;
    state = next;
    onChange(next);
  };

  return {
    state: () => state,
    follow() {
      endOffsetY = offsetY;
      set("following");
    },
    detach: () => set("detached"),
    hold: () => set("held"),
    release({ isAtEnd }) {
      endOffsetY = offsetY;
      set(isAtEnd ? "following" : "detached");
    },
    scrolled(geometry, { isJumpSettling }) {
      const previousOffsetY = offsetY;
      offsetY = geometry.offsetY;
      const isAtEnd = distanceFromContentEnd(geometry) <= FOLLOW_OUTPUT_END_PX;
      if (state === "following") {
        if (isAtEnd) {
          endOffsetY = offsetY;
        } else if (offsetY < endOffsetY - ROUNDING_PX) {
          set("detached");
        } else {
          endOffsetY = Math.max(endOffsetY, offsetY);
        }
      } else if (state === "detached" && isAtEnd && !isJumpSettling && offsetY > previousOffsetY) {
        endOffsetY = offsetY;
        set("following");
      }
    },
  };
}
