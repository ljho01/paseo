import type {
  BrowserProfileCatalogEntry,
  BrowserProfileColor,
  BrowserProfileMutationResult,
  BrowserProfileRemoveResult,
} from "@/desktop/host";
import {
  BROWSER_PROFILE_COLORS,
  DEFAULT_BROWSER_PROFILE_SLUG,
  isNamedBrowserProfileSlug,
  pickNextBrowserProfileColor,
} from "./profiles";

const MAX_NAME_LENGTH = 80;
const MAX_SLUG_LENGTH = 48;

/** Where a catalog keeps its one value. `read` resolves with null before the first `write`. */
export interface ProfileCatalogStorage {
  read(): Promise<string | null>;
  write(value: string): Promise<void>;
}

function parseName(value: unknown): string | null {
  if (typeof value !== "string") return null;
  const name = value.trim();
  return name.length >= 1 && name.length <= MAX_NAME_LENGTH ? name : null;
}

function isColor(value: unknown): value is BrowserProfileColor {
  return BROWSER_PROFILE_COLORS.some((color) => color === value);
}

function parseEntry(value: unknown): BrowserProfileCatalogEntry {
  const { slug, name, color } = (value ?? {}) as Record<string, unknown>;
  const parsedName = parseName(name);
  if (typeof slug !== "string" || !isNamedBrowserProfileSlug(slug)) {
    throw new Error("Invalid browser profile slug");
  }
  if (!parsedName || !isColor(color)) {
    throw new Error("Invalid browser profile fields");
  }
  return { slug, name: parsedName, color };
}

function parseCatalog(text: string): BrowserProfileCatalogEntry[] {
  const value = JSON.parse(text) as { version?: unknown; profiles?: unknown } | null;
  if (value?.version !== 1 || !Array.isArray(value.profiles)) {
    throw new Error("Invalid browser profiles catalog");
  }
  return value.profiles.map(parseEntry);
}

function foldedSlug(name: string): string {
  return name
    .normalize("NFKD")
    .replace(/\p{M}+/gu, "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .slice(0, MAX_SLUG_LENGTH)
    .replace(/^-+|-+$/g, "");
}

function randomSlug(): string {
  const digits = Math.floor(Math.random() * 2 ** 32).toString(16);
  return `profile-${digits.padStart(8, "0")}`;
}

// Canonically equivalent spellings (é vs e + U+0301) name the same profile.
function nameKey(name: string): string {
  return name.normalize("NFC").trim().toLowerCase();
}

/** The named browser profiles, for a build whose host does not keep them itself. */
export function createBrowserProfileCatalog(storage: ProfileCatalogStorage) {
  let lastWrite: Promise<unknown> = Promise.resolve();
  // The data of a removed profile can still be going away. Its slug names that data.
  const retiredSlugs = new Set<string>();

  async function list(): Promise<BrowserProfileCatalogEntry[]> {
    const text = await storage.read();
    return text === null ? [] : parseCatalog(text);
  }

  async function save(profiles: BrowserProfileCatalogEntry[]): Promise<boolean> {
    try {
      await storage.write(JSON.stringify({ version: 1, profiles }));
      return true;
    } catch {
      return false;
    }
  }

  function inOrder<T>(operation: () => Promise<T>): Promise<T> {
    const result = lastWrite.then(operation);
    lastWrite = result.catch(() => undefined);
    return result;
  }

  function availableSlug(name: string, profiles: readonly BrowserProfileCatalogEntry[]): string {
    const base = foldedSlug(name) || randomSlug();
    let slug = base;
    for (let n = 2; retiredSlugs.has(slug) || profiles.some((row) => row.slug === slug); n += 1) {
      const suffix = `-${n}`;
      slug = base.slice(0, MAX_SLUG_LENGTH - suffix.length).replace(/-+$/, "") + suffix;
    }
    return slug;
  }

  async function create(input: {
    name: string;
    color?: BrowserProfileColor;
  }): Promise<BrowserProfileMutationResult> {
    const name = parseName(input.name);
    if (!name) return { ok: false, code: "invalid" };
    if (nameKey(name) === DEFAULT_BROWSER_PROFILE_SLUG) return { ok: false, code: "reserved" };
    const profiles = await list().catch(() => null);
    if (!profiles) return { ok: false, code: "io" };
    if (profiles.some((row) => nameKey(row.name) === nameKey(name))) {
      return { ok: false, code: "duplicate" };
    }
    const slug = availableSlug(name, profiles);
    if (!isNamedBrowserProfileSlug(slug)) return { ok: false, code: "reserved" };
    const profile = { slug, name, color: input.color ?? pickNextBrowserProfileColor(profiles) };
    return (await save([...profiles, profile])) ? { ok: true, profile } : { ok: false, code: "io" };
  }

  async function rename(input: BrowserProfileCatalogEntry): Promise<BrowserProfileMutationResult> {
    const name = parseName(input.name);
    if (!name) return { ok: false, code: "invalid" };
    if (
      input.slug === DEFAULT_BROWSER_PROFILE_SLUG ||
      nameKey(name) === DEFAULT_BROWSER_PROFILE_SLUG
    ) {
      return { ok: false, code: "reserved" };
    }
    const profiles = await list().catch(() => null);
    if (!profiles) return { ok: false, code: "io" };
    if (!profiles.some((row) => row.slug === input.slug)) return { ok: false, code: "not_found" };
    if (profiles.some((row) => row.slug !== input.slug && nameKey(row.name) === nameKey(name))) {
      return { ok: false, code: "duplicate" };
    }
    const profile = { slug: input.slug, name, color: input.color };
    const next = profiles.map((row) => (row.slug === input.slug ? profile : row));
    return (await save(next)) ? { ok: true, profile } : { ok: false, code: "io" };
  }

  async function remove(input: { slug: string }): Promise<BrowserProfileRemoveResult> {
    if (input.slug === DEFAULT_BROWSER_PROFILE_SLUG) return { ok: false, code: "reserved" };
    const profiles = await list().catch(() => null);
    if (!profiles) return { ok: false, code: "io" };
    const next = profiles.filter((row) => row.slug !== input.slug);
    if (next.length === profiles.length) return { ok: false, code: "not_found" };
    if (!(await save(next))) return { ok: false, code: "io" };
    retiredSlugs.add(input.slug);
    return { ok: true };
  }

  return {
    list,
    create: (input: Parameters<typeof create>[0]) => inOrder(() => create(input)),
    rename: (input: Parameters<typeof rename>[0]) => inOrder(() => rename(input)),
    remove: (input: Parameters<typeof remove>[0]) => inOrder(() => remove(input)),
  };
}
