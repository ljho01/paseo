// Runs in the pages of remote hosts, in their own world and before their scripts.
// The content blocker redirects what a page asks of `localhost` to the alias of the
// host's one. That is too late for some: a web socket cannot be redirected, a form
// that posts would get, and a request to the page's own server would count as one
// to another. Those have the alias from the start, and so has where the page goes.
// The aliases are those of loopback.rs.
(() => {
  const { URL, Proxy, Reflect, HTMLFormElement, HTMLAnchorElement, HTMLAreaElement } = window;
  const { apply, construct } = Reflect;

  function aliased(address) {
    let url;
    try {
      url = new URL(address, document.baseURI);
    } catch {
      return address;
    }
    if (/^localhost\.?$/.test(url.hostname)) {
      url.hostname = "paseo-loopback.localhost";
    } else if (url.hostname === "[::1]") {
      url.hostname = "paseo-loopback-v6.localhost";
    } else if (/^(127\.\d+\.\d+\.\d+|0\.0\.0\.0)$/.test(url.hostname)) {
      url.hostname = `paseo-loopback-${url.hostname.replaceAll(".", "-")}.localhost`;
    } else {
      return address;
    }
    return url.href;
  }

  /** `address` is what a page passes: text, a URL, or an object such as a Request. */
  function aliasedValue(address) {
    return typeof address === "string" || address instanceof URL ? aliased(address) : address;
  }

  const withAlias = (values, at) =>
    values.map((value, index) => (index === at ? aliasedValue(value) : value));

  /** Replaces a function whose argument `at` is an address. */
  function wrapFunction(owner, name, at) {
    if (typeof owner?.[name] !== "function") return;
    owner[name] = new Proxy(owner[name], {
      apply: (target, self, values) => apply(target, self, withAlias(values, at)),
    });
  }
  /** Replaces a class whose first argument is an address. */
  function wrapClass(name) {
    if (typeof window[name] !== "function") return;
    const wrapped = new Proxy(window[name], {
      construct: (target, values, newTarget) =>
        construct(target, withAlias(values, 0), newTarget === wrapped ? target : newTarget),
    });
    wrapped.prototype.constructor = wrapped;
    window[name] = wrapped;
  }
  for (const name of ["WebSocket", "EventSource", "Request", "Worker"]) wrapClass(name);
  wrapFunction(window, "fetch", 0);
  wrapFunction(window, "open", 0);
  wrapFunction(XMLHttpRequest.prototype, "open", 1);
  wrapFunction(History.prototype, "pushState", 2);
  wrapFunction(History.prototype, "replaceState", 2);

  // A new `location`. Without this the native side stops it and loads the alias, which
  // always adds to the history.
  window.navigation?.addEventListener("navigate", (event) => {
    const { url } = event.destination;
    const alias = aliased(url);
    if (alias === url || !event.cancelable || event.formData || event.downloadRequest !== null) {
      return;
    }
    event.preventDefault();
    // Not `navigation.navigate`, which ends the process of a page that leaves its site.
    if (event.navigationType === "replace") location.replace(alias);
    else location.assign(alias);
  });

  /** Gives the element its alias for as long as `action` takes, or the event it is in. */
  function lendAlias(element, name, action) {
    const address = element.getAttribute(name);
    const alias = address === null ? null : aliased(address);
    if (alias === address) return action?.();
    element.setAttribute(name, alias);
    const restore = () => element.setAttribute(name, address);
    if (!action) return setTimeout(restore, 0);
    try {
      return action();
    } finally {
      restore();
    }
  }
  const isLink = (node) => node instanceof HTMLAnchorElement || node instanceof HTMLAreaElement;
  addEventListener("click", (event) => {
    const link = event.defaultPrevented ? null : event.composedPath().find(isLink);
    if (link) lendAlias(link, "href");
  });
  addEventListener("submit", (event) => {
    const { target: form, submitter } = event;
    if (event.defaultPrevented || !(form instanceof HTMLFormElement)) return;
    if (submitter?.hasAttribute("formaction")) lendAlias(submitter, "formaction");
    else lendAlias(form, "action");
  });
  const { submit } = HTMLFormElement.prototype;
  HTMLFormElement.prototype.submit = new Proxy(submit, {
    apply: (target, form, values) =>
      form instanceof HTMLFormElement
        ? lendAlias(form, "action", () => apply(target, form, values))
        : apply(target, form, values),
  });
})();
