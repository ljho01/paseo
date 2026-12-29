import { resolveResourceBudgets } from "./resource-budget-tables";

// The same as in Electron: a hidden workspace with two long chats holds about 10 MB here, and
// `onMemoryWarning` drops the hidden ones when memory runs low.
const RESOURCE_BUDGETS = resolveResourceBudgets({ isNative: false });

export const workspaceDeckRetentionLimit = RESOURCE_BUDGETS.workspaceDeckRetentionLimit;
export const mountedTabsPerPane = RESOURCE_BUDGETS.mountedTabsPerPane;
export const hiddenTimelineRetentionLimit = RESOURCE_BUDGETS.hiddenTimelineRetentionLimit;
export const sourceFileBudgets = RESOURCE_BUDGETS.sourceFileBudgets;
