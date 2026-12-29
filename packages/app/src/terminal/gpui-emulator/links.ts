import type {
  TerminalLocalFileLinkSource,
  TerminalLocalFileLinkTarget,
} from "../../components/terminal-emulator-contract";
import { findLocalFileLinks } from "../local-links/terminal-local-link-search";

/** A link in a line of output, as offsets into its text. */
export interface TerminalTextLink {
  start: number;
  end: number;
  /** `aside` opens a file beside the terminal. */
  open(aside: boolean): void;
}

export interface TerminalLinkActions {
  openUrl(url: string): void;
  resolveFile(source: TerminalLocalFileLinkSource): Promise<TerminalLocalFileLinkTarget | null>;
  openFile(target: TerminalLocalFileLinkTarget, disposition: "main" | "side"): void;
}

// From @xterm/addon-web-links, so that the same text is a link in every Paseo app.
const WEB_LINK = /(https?|HTTPS?):[/]{2}[^\s"'!*(){}|\\^<>`]*[^\s"':,.!?{}|\\^~[\]`()<>]/g;

// The addon drops an address that `URL` does not take or rewrites: one with a word
// for a port, or a host that is not ASCII. React Native's `URL` takes anything.
const WEB_ADDRESS = /^https?:\/\/([^/?#@]*@)?(\[[\da-f:.]+\]|[\w.~%-]+)(:\d{1,5})?([/?#]|$)/i;

/**
 * Looks for links in a line of output. `report` gets the web links at once and,
 * if the line also names files, the web links and then the files.
 */
export async function findTerminalLinks(
  text: string,
  actions: TerminalLinkActions,
  report: (links: TerminalTextLink[]) => void,
): Promise<void> {
  const links: TerminalTextLink[] = [];
  for (const { 0: url, index } of text.matchAll(WEB_LINK)) {
    if (!WEB_ADDRESS.test(url)) continue;
    links.push({ start: index, end: index + url.length, open: () => actions.openUrl(url) });
  }
  if (links.length > 0) report(links);

  const files = await findLocalFileLinks(text, actions.resolveFile);
  if (files.length === 0) return;
  report([
    ...links,
    ...files.map(({ start, end, target }) => ({
      start,
      end,
      open: (aside: boolean) => actions.openFile(target, aside ? "side" : "main"),
    })),
  ]);
}
