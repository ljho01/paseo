import { parseInternalLink, type PaseoInternalLinkTarget } from "@getpaseo/protocol/internal-link";

/**
 * Projects and `paseo:` links that something outside opens in this window: the command line, a
 * second start of the app, another window, or a link in another app. What arrives before the app
 * can show it waits here, as it waits in Electron's main process.
 */

export interface OpenRequestDeps {
  invoke(command: string, args?: object): Promise<unknown>;
  /** The link that opened the window. It stays the same when the app loads again. */
  getInitialUrl(): Promise<string | null>;
  onUrl(handler: (url: string) => void): void;
  /** Brings the window back when it is closed or minimized, and to the front. */
  showWindow(): Promise<void>;
}

/** Hands each value to the handler, or keeps the latest one until it is taken or listened for. */
class Inbox<T> {
  private readonly handlers = new Set<(value: T) => void>();
  private waiting: T | null = null;

  public deliver(value: T): void {
    if (this.handlers.size === 0) this.waiting = value;
    for (const handler of this.handlers) handler(value);
  }

  public take(): T | null {
    const value = this.waiting;
    this.waiting = null;
    return value;
  }

  public listen(handler: (value: T) => void): () => void {
    this.handlers.add(handler);
    const waiting = this.take();
    if (waiting !== null) handler(waiting);
    return () => this.handlers.delete(handler);
  }
}

export interface OpenRequests {
  projects: Inbox<{ path: string }>;
  links: Inbox<PaseoInternalLinkTarget>;
  /** Resolves when what the window was opened with is in the inboxes. */
  launch: Promise<void>;
}

/** Create it while the app loads: a link that nobody listens to is lost. */
export function createOpenRequests(deps: OpenRequestDeps): OpenRequests {
  const projects = new Inbox<{ path: string }>();
  const links = new Inbox<PaseoInternalLinkTarget>();
  const warn = (error: unknown) => console.warn("[open] Could not open what was asked for", error);

  deps.onUrl((url) => {
    const target = parseInternalLink(url);
    if (!target) return;
    deps.showWindow().catch(warn);
    links.deliver(target);
  });

  async function readLaunch(): Promise<void> {
    const launch = (await deps.invoke("take_launch")) as { project: string | null } | null;
    // The app has loaded again, and what the window was opened with was opened then.
    if (!launch) return;
    if (launch.project) projects.deliver({ path: launch.project });
    const url = await deps.getInitialUrl();
    const target = url ? parseInternalLink(url) : null;
    if (target) links.deliver(target);
  }

  return { projects, links, launch: readLaunch().catch(warn) };
}
