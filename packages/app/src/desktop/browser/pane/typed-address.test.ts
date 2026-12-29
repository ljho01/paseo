import { describe, expect, it } from "vitest";
import { browserOfPage, failTypedAddress, followPage, type TypedAddress } from "./typed-address";

const PAGE = {
  browserId: "browser",
  url: "http://localhost:3000/",
  title: "Home",
  loading: false,
  canGoBack: false,
  canGoForward: false,
  error: "",
};

const typed = (): TypedAddress => ({
  url: "http://localhost:4000/a b",
  href: "http://localhost:4000/a%20b",
  failure: null,
});

function failed(reason: string): TypedAddress {
  const address = typed();
  failTypedAddress(address, `${reason} loading '${address.href}'`);
  return address;
}
const refused = () => failed("ERR_CONNECTION_REFUSED (-102)");
const stayed = () => failed("ERR_ABORTED (-3)");

describe("browserOfPage", () => {
  it("shows the page's own address without one from the URL bar", () => {
    expect(browserOfPage(PAGE, null)).toMatchObject({ url: PAGE.url, lastError: null });
    expect(browserOfPage({ ...PAGE, error: "ERR_CONNECTION_REFUSED" }, null)).toMatchObject({
      url: PAGE.url,
      lastError: "ERR_CONNECTION_REFUSED: http://localhost:3000/",
    });
  });

  it("keeps an address as it was typed until the page is there", () => {
    const url = typed().href;
    expect(browserOfPage({ ...PAGE, url, loading: true }, typed()).url).toBe(typed().url);
    expect(browserOfPage({ ...PAGE, url }, typed()).url).toBe(url);
    expect(browserOfPage({ ...PAGE, loading: true }, typed()).url).toBe(PAGE.url);
  });

  it("says why a typed address did not load in Electron's words", () => {
    const state = { ...PAGE, url: typed().href, error: "ERR_CONNECTION_REFUSED" };
    expect(browserOfPage(state, refused())).toMatchObject({
      url: "http://localhost:4000/a b",
      lastError:
        "Error invoking remote method 'GUEST_VIEW_MANAGER_CALL': Error: ERR_CONNECTION_REFUSED (-102) loading 'http://localhost:4000/a%20b'",
    });
  });

  it("leaves the title of the last page alone when a page does not load", () => {
    const state = { ...PAGE, title: "localhost" };
    expect(browserOfPage({ ...state, error: "ERR_CONNECTION_REFUSED" }, null)).not.toHaveProperty(
      "title",
    );
    expect(browserOfPage(state, refused())).not.toHaveProperty("title");
    const reload = { ...state, loading: true };
    expect(browserOfPage(reload, null, "localhost")).not.toHaveProperty("title");
    expect(browserOfPage({ ...PAGE, loading: true }, null, "localhost").title).toBe(PAGE.title);
    // The page that came in the end may have the same title.
    expect(browserOfPage(state, null, "localhost").title).toBe("localhost");
    expect(browserOfPage(PAGE, stayed()).title).toBe(PAGE.title);
    expect(browserOfPage({ ...PAGE, title: "" }, null)).not.toHaveProperty("title");
  });

  it("keeps the typed address and says nothing when the page asked to stay", () => {
    expect(browserOfPage(PAGE, stayed())).toMatchObject({
      url: "http://localhost:4000/a b",
      isLoading: false,
      lastError: null,
    });
  });
});

describe("failTypedAddress", () => {
  it("leaves the address to a page that is not open yet", () => {
    const address = typed();
    failTypedAddress(address, "The page is closed");
    expect(address).toEqual(typed());
  });

  it("knows the address again when the page that spells it otherwise loads once more", () => {
    const url = "http://한국.example/";
    const href = "http://xn--3e0b707e.example/";
    const address: TypedAddress = { url, href: url, failure: null };
    failTypedAddress(address, `ERR_NAME_NOT_RESOLVED (-105) loading '${href}'`);

    const reload = { ...PAGE, url: href, loading: true };
    followPage(address, reload);
    expect(browserOfPage(reload, address).url).toBe(url);
  });
});

describe("followPage", () => {
  it("keeps a failure while the page does nothing else", () => {
    const address = refused();
    followPage(address, { ...PAGE, title: "" });
    // The empty page that stands for the one that did not load.
    followPage(address, { ...PAGE, url: address.href });
    expect(address.failure?.error).toContain("ERR_CONNECTION_REFUSED");
  });

  it("forgets a failure with the next load", () => {
    const address = refused();
    followPage(address, { ...PAGE, loading: true });
    expect(address.failure).toBeNull();
  });

  it("shows the page's own address again once a page that stayed moves on without a load", () => {
    const address = stayed();
    followPage(address, PAGE);
    followPage(address, { ...PAGE, title: "Draft" });
    expect(browserOfPage(PAGE, address).url).toBe(address.url);

    const moved = { ...PAGE, url: "http://localhost:3000/draft/2" };
    followPage(address, moved);
    expect(browserOfPage(moved, address).url).toBe(moved.url);
  });
});
