import { describe, expect, it } from "vitest";
import { resolveResourceBudgets } from "./resource-budget-tables";
import * as gpuiBudget from "./resource-budget.gpui";

describe("resource budget per target", () => {
  it("resolves mobile and desktop resource budget limits for iOS, Android, web, and Electron", () => {
    expect(resolveResourceBudgets({ isNative: true })).toEqual({
      workspaceDeckRetentionLimit: 1,
      mountedTabsPerPane: 3,
      hiddenTimelineRetentionLimit: 6,
      sourceFileBudgets: { highlighted: 1024 * 1024, plain: 10 * 1024 * 1024 },
    });
    expect(resolveResourceBudgets({ isNative: false })).toEqual({
      workspaceDeckRetentionLimit: 10,
      mountedTabsPerPane: 3,
      hiddenTimelineRetentionLimit: 8,
      sourceFileBudgets: { highlighted: 10 * 1024 * 1024, plain: 50 * 1024 * 1024 },
    });
  });

  it("keeps as many workspaces and chats on GPUI as in Electron", () => {
    expect({
      workspaceDeckRetentionLimit: gpuiBudget.workspaceDeckRetentionLimit,
      mountedTabsPerPane: gpuiBudget.mountedTabsPerPane,
      hiddenTimelineRetentionLimit: gpuiBudget.hiddenTimelineRetentionLimit,
      sourceFileBudgets: gpuiBudget.sourceFileBudgets,
    }).toEqual({
      workspaceDeckRetentionLimit: 10,
      mountedTabsPerPane: 3,
      hiddenTimelineRetentionLimit: 8,
      sourceFileBudgets: { highlighted: 10 * 1024 * 1024, plain: 50 * 1024 * 1024 },
    });
    expect("resolveResourceBudgets" in gpuiBudget).toBe(false);
  });
});
