import { useMemo } from "react";
import { useTranslation } from "react-i18next";

interface BrowserErrorLabels {
  failedToLoad: string;
  invalidUrl: string;
  unsupportedProtocol: (protocol: string) => string;
}

const ALLOWED_BROWSER_PROTOCOLS = new Set(["http:", "https:"]);

/** Why the browser refuses to open `url`, or null when it opens it. */
export function getUnsafeNavigationMessage(
  url: string,
  labels: Omit<BrowserErrorLabels, "failedToLoad">,
): string | null {
  try {
    const parsed = new URL(url);
    if (ALLOWED_BROWSER_PROTOCOLS.has(parsed.protocol) || parsed.href === "about:blank") {
      return null;
    }
    return labels.unsupportedProtocol(parsed.protocol);
  } catch {
    return labels.invalidUrl;
  }
}

export function useBrowserErrorLabels(): BrowserErrorLabels {
  const { t } = useTranslation();
  return useMemo(
    () => ({
      failedToLoad: t("workspace.browser.errors.failedToLoad"),
      invalidUrl: t("workspace.browser.errors.invalidUrl"),
      unsupportedProtocol: (protocol: string) =>
        t("workspace.browser.errors.unsupportedProtocol", { protocol }),
    }),
    [t],
  );
}
