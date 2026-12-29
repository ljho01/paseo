import type { PageState } from "../../../../../paseo-browser/src";
import { normalizeBrowserUrl, type BrowserRecordPatch } from "../store/state";

/** What Electron puts before the reason when its main process cannot load a page for the pane. */
const REJECTION_PREFIX = "Error invoking remote method 'GUEST_VIEW_MANAGER_CALL': Error: ";

/** The browser module's own reason, where there is no page that could load anything. */
const PAGE_IS_CLOSED = "The page is closed";

/** The last address that came from the URL bar, for as long as the page is not there. */
export interface TypedAddress {
  /** The address as it was typed, which is what Electron's URL bar goes on showing. */
  url: string;
  href: string;
  /** Set while the page is not on its way there anymore. */
  failure: TypedAddressFailure | null;
}

interface TypedAddressFailure {
  /** A page that stays, or a newer load, is nothing to tell the user. */
  error: string | null;
  /** Where the page stayed, once it said so. */
  stayedAt?: string;
}

/**
 * `reason` is Chromium's text for why the load ended, with the address as the page spells it. A page
 * that is closed, or not open yet, did not fail: it goes to the address when it opens.
 */
export function failTypedAddress(typed: TypedAddress, reason: string): void {
  if (reason === PAGE_IS_CLOSED) return;
  const isSilent = reason.includes("ERR_ABORTED") || reason.includes("ERR_BLOCKED_BY_CLIENT");
  typed.failure = { error: isSilent ? null : REJECTION_PREFIX + reason };
  typed.href = /loading '(.*)'$/.exec(reason)?.[1] ?? typed.href;
}

/** Forgets the failure once the page goes somewhere, which one that stayed can do without a load. */
export function followPage(typed: TypedAddress, state: PageState): void {
  const { failure } = typed;
  if (!failure) return;
  if (failure.error === null) failure.stayedAt ??= state.url;
  if (state.loading || (failure.stayedAt ?? state.url) !== state.url) typed.failure = null;
}

/**
 * What the pane stores of a page in this state. `errorTitle` is the title of the page that stood
 * for one that did not load, which still has it while it loads once more.
 */
export function browserOfPage(
  state: PageState,
  typed: TypedAddress | null,
  errorTitle: string | null = null,
): Omit<BrowserRecordPatch, "faviconUrl"> & { url: string } {
  const isErrorPage = state.loading
    ? state.title === errorTitle
    : Boolean(state.error || typed?.failure?.error);
  const page = {
    url: normalizeBrowserUrl(state.url || "about:blank"),
    // The last page's title stays until another page has one.
    ...(isErrorPage || !state.title ? null : { title: state.title }),
    isLoading: state.loading,
    canGoBack: state.canGoBack,
    canGoForward: state.canGoForward,
  };
  if (typed?.failure && !state.loading) {
    return { ...page, url: typed.url, lastError: typed.failure.error };
  }
  const isThere = !state.loading && !state.error;
  return {
    ...page,
    url: typed && !isThere && state.url === typed.href ? typed.url : page.url,
    lastError: state.error ? `${state.error}: ${page.url}` : null,
  };
}
