import { describe, expect, it } from "vitest";
import { CHAT_OUTLINE_GUTTER_INSET } from "@/agent-stream/chat-outline/geometry";
import {
  CHAT_COLUMN_BASE_GUTTER,
  resolveChatColumnGutters,
  resolveMeasuredChatColumnGutters,
} from "./gutters";
import {
  CHAT_COLUMN_RAIL_DATASET as NATIVE_CHAT_COLUMN_RAIL_DATASET,
  ChatColumnRailSurface as NativeChatColumnRailSurface,
  useChatOutlineRail as useNativeChatOutlineRail,
} from "./index.native";
import { CHAT_COLUMN_RAIL_DATASET as WEB_CHAT_COLUMN_RAIL_DATASET } from "./index.web";

describe("resolveChatColumnGutters", () => {
  it("uses symmetric base gutters when no outline inset is reserved", () => {
    expect(
      resolveChatColumnGutters({
        gutter: CHAT_COLUMN_BASE_GUTTER,
        outlineInset: 0,
        contentMaxWidth: 820,
      }),
    ).toEqual({ paddingLeft: 16, paddingRight: 16 });

    expect(
      resolveChatColumnGutters({
        gutter: CHAT_COLUMN_BASE_GUTTER,
        outlineInset: 0,
        contentMaxWidth: undefined,
      }),
    ).toEqual({ paddingLeft: 16, paddingRight: 16 });
  });

  it("reserves only the left outline gutter when content width is Full", () => {
    expect(
      resolveChatColumnGutters({
        gutter: CHAT_COLUMN_BASE_GUTTER,
        outlineInset: CHAT_OUTLINE_GUTTER_INSET,
        contentMaxWidth: undefined,
      }),
    ).toEqual({ paddingLeft: 60, paddingRight: 16 });
  });

  it("balances capped columns with a clamped right gutter from the remaining width", () => {
    expect(
      resolveChatColumnGutters({
        gutter: CHAT_COLUMN_BASE_GUTTER,
        outlineInset: CHAT_OUTLINE_GUTTER_INSET,
        contentMaxWidth: 820,
      }),
    ).toEqual({
      paddingLeft: 60,
      paddingRight: "clamp(16px, calc(100% - 880px), 60px)",
    });

    expect(
      resolveChatColumnGutters({
        gutter: CHAT_COLUMN_BASE_GUTTER,
        outlineInset: CHAT_OUTLINE_GUTTER_INSET,
        contentMaxWidth: 1200,
      }),
    ).toEqual({
      paddingLeft: 60,
      paddingRight: "clamp(16px, calc(100% - 1260px), 60px)",
    });
  });
});

describe("resolveMeasuredChatColumnGutters", () => {
  it.each([
    { name: "wide pane", paneWidth: 1200, paddingRight: 60 },
    { name: "pane without room for both gutters", paneWidth: 918, paddingRight: 38 },
    { name: "tight pane", paneWidth: 700, paddingRight: 16 },
  ])("resolves the same clamp from the measured width: $name", ({ paneWidth, paddingRight }) => {
    expect(
      resolveMeasuredChatColumnGutters({
        gutter: CHAT_COLUMN_BASE_GUTTER,
        outlineInset: CHAT_OUTLINE_GUTTER_INSET,
        contentMaxWidth: 820,
        paneWidth,
      }),
    ).toEqual({ paddingLeft: 60, paddingRight });
  });

  it("keeps the base gutter on the right without an outline or a width cap", () => {
    const base = { gutter: CHAT_COLUMN_BASE_GUTTER, paneWidth: 1200 };
    expect(
      resolveMeasuredChatColumnGutters({ ...base, outlineInset: 0, contentMaxWidth: 820 }),
    ).toEqual({ paddingLeft: 16, paddingRight: 16 });
    expect(
      resolveMeasuredChatColumnGutters({
        ...base,
        outlineInset: CHAT_OUTLINE_GUTTER_INSET,
        contentMaxWidth: undefined,
      }),
    ).toEqual({ paddingLeft: 60, paddingRight: 16 });
  });
});

describe("native and web chat-rail boundaries", () => {
  it("keeps native as a zero-overhead pass-through with no dataset or outline inset", () => {
    const sentinel = "child";
    expect(NATIVE_CHAT_COLUMN_RAIL_DATASET).toBeUndefined();
    expect(useNativeChatOutlineRail()).toEqual({ enabled: false, inset: 0 });
    expect(NativeChatColumnRailSurface({ serverId: "srv-1", children: sentinel })).toBe(sentinel);
  });

  it("tags web rail lanes with a frozen dataset reference", () => {
    expect(WEB_CHAT_COLUMN_RAIL_DATASET).toEqual({ chatRailLane: "true" });
    expect(Object.isFrozen(WEB_CHAT_COLUMN_RAIL_DATASET)).toBe(true);
  });
});
