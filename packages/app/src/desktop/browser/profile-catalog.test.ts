import { describe, expect, it, vi } from "vitest";
import { createBrowserProfileCatalog, type ProfileCatalogStorage } from "./profile-catalog";

vi.mock("@react-native-async-storage/async-storage", () => ({ default: {} }));

function memoryStorage(initial: string | null = null): ProfileCatalogStorage & { text(): string } {
  let value = initial;
  return {
    read: async () => value,
    write: async (next) => {
      value = next;
    },
    text: () => value ?? "",
  };
}

describe("browser profile catalog", () => {
  it("keeps what was created for the next catalog", async () => {
    const storage = memoryStorage();
    const created = await createBrowserProfileCatalog(storage).create({
      name: "  Travail à côté ",
      color: "blue",
    });
    expect(created).toEqual({
      ok: true,
      profile: { slug: "travail-a-cote", name: "Travail à côté", color: "blue" },
    });
    await expect(createBrowserProfileCatalog(storage).list()).resolves.toEqual([
      { slug: "travail-a-cote", name: "Travail à côté", color: "blue" },
    ]);
  });

  it("refuses names that another profile or the default one has", async () => {
    const catalog = createBrowserProfileCatalog(memoryStorage());
    await catalog.create({ name: "Café" });
    await expect(catalog.create({ name: "cafe\u0301" })).resolves.toEqual({
      ok: false,
      code: "duplicate",
    });
    await expect(catalog.create({ name: "Default" })).resolves.toEqual({
      ok: false,
      code: "reserved",
    });
    await expect(catalog.create({ name: "   " })).resolves.toEqual({ ok: false, code: "invalid" });
  });

  it("gives profiles created at once slugs and colors of their own", async () => {
    const catalog = createBrowserProfileCatalog(memoryStorage());
    await Promise.all([catalog.create({ name: "Work!" }), catalog.create({ name: "Work?" })]);
    const profiles = await catalog.list();
    expect(profiles.map((profile) => profile.slug)).toEqual(["work", "work-2"]);
    expect(profiles[0].color).not.toBe(profiles[1].color);
  });

  it("names a profile whose name has no letters of a slug", async () => {
    const catalog = createBrowserProfileCatalog(memoryStorage());
    const created = await catalog.create({ name: "업무" });
    expect(created.ok && created.profile.slug).toMatch(/^profile-[0-9a-f]{8}$/);
  });

  it("renames without changing the slug", async () => {
    const catalog = createBrowserProfileCatalog(memoryStorage());
    await catalog.create({ name: "Work", color: "blue" });
    await catalog.create({ name: "Home", color: "red" });
    await expect(
      catalog.rename({ slug: "work", name: "home", color: "blue" }),
    ).resolves.toMatchObject({ code: "duplicate" });
    await expect(catalog.rename({ slug: "gone", name: "x", color: "blue" })).resolves.toMatchObject(
      { code: "not_found" },
    );
    await expect(
      catalog.rename({ slug: "work", name: "Office", color: "red" }),
    ).resolves.toMatchObject({ ok: true });
    expect((await catalog.list())[0]).toEqual({ slug: "work", name: "Office", color: "red" });
  });

  it("does not give a removed profile's slug to a new one", async () => {
    const catalog = createBrowserProfileCatalog(memoryStorage());
    await catalog.create({ name: "Work" });
    await expect(catalog.remove({ slug: "work" })).resolves.toEqual({ ok: true });
    await expect(catalog.remove({ slug: "default" })).resolves.toMatchObject({ code: "reserved" });
    const created = await catalog.create({ name: "Work" });
    expect(created.ok && created.profile.slug).toBe("work-2");
  });

  it("never replaces a catalog it cannot read", async () => {
    const storage = memoryStorage('{"version":2}');
    const catalog = createBrowserProfileCatalog(storage);
    await expect(catalog.create({ name: "Work" })).resolves.toEqual({ ok: false, code: "io" });
    expect(storage.text()).toBe('{"version":2}');
  });
});
