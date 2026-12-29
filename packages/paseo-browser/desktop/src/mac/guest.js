// Runs in every frame before its document, in a world of its own: it shares the
// page's DOM and events, but no page script can see or change it.
//
// `KEYBOARD`, `PREFIXES` and `FRAME` are filled in by guest.rs. A popup has no KEYBOARD, and a page
// that is only there for the frame in it has FRAME.
(() => {
  // oxlint-disable-next-line unicorn/require-post-message-target-origin -- WebKit's handler takes no origin.
  const post = (message) => webkit.messageHandlers.paseo.postMessage(message);
  const isMainFrame = window === top;
  let prefixes = PREFIXES;
  let awaitingKeyUp = false;

  window.paseoConsole = (channel) => {
    addEventListener(channel, ({ detail }) => {
      if (typeof detail === "string") post({ type: "log", ...JSON.parse(detail) });
    });
  };

  // What an agent does to the page now, or null. Nothing it does may open a
  // window of the system, which would come up in front of the person at work.
  let agent = null;
  window.paseoAgent = (next) => {
    agent = next;
  };
  const opensMenu = (target) =>
    target instanceof HTMLSelectElement && !target.multiple && target.size <= 1;
  const opensPicker = (target) =>
    target instanceof HTMLInputElement &&
    ["color", "date", "datetime-local", "month", "time", "week"].includes(target.type);
  /** Stops what the browser does for the event, after the target's own listeners. */
  function prevent(event, instead) {
    event.target.addEventListener(
      event.type,
      () => {
        if (event.defaultPrevented) return;
        event.preventDefault();
        instead?.();
      },
      { once: true },
    );
  }
  const guards = {
    mousedown(event) {
      const { target } = event;
      if (event.button === 0 && opensMenu(target)) prevent(event, () => target.focus());
    },
    click(event) {
      if (opensPicker(event.target)) prevent(event);
    },
    keydown(event) {
      if (opensMenu(event.target) && [" ", "ArrowDown", "ArrowUp"].includes(event.key)) {
        prevent(event);
      }
    },
    // Electron types nothing for a key that has a name, such as Enter.
    keypress(event) {
      if (agent.quiet) hide(event);
    },
  };
  function hide(event) {
    event.preventDefault();
    event.stopImmediatePropagation();
  }
  for (const [type, guard] of Object.entries(guards)) {
    addEventListener(type, (event) => agent && guard(event), { capture: true });
  }
  for (const type of ["pointerup", "mouseup"]) {
    addEventListener(type, (event) => agent?.hides && hide(event), { capture: true });
  }

  function isEditable(target) {
    return (
      target instanceof Element &&
      (target.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName))
    );
  }

  function matchesCode(code, eventCode) {
    return code === "Digit" ? /^(?:Digit|Numpad)[1-9]$/.test(eventCode) : code === eventCode;
  }

  function matchPrefix(event) {
    const editable = isEditable(event.target);
    const key = event.key.toLowerCase();
    return prefixes.find((prefix) => {
      if (
        prefix.alt !== event.altKey ||
        prefix.control !== event.ctrlKey ||
        prefix.meta !== event.metaKey ||
        prefix.shift !== event.shiftKey ||
        (prefix.editable === false && editable) ||
        (prefix.repeat === false && event.repeat)
      ) {
        return false;
      }
      if (prefix.key === undefined) return matchesCode(prefix.code, event.code);
      if (key === prefix.key || (prefix.shift && key === prefix.shiftedKey)) return true;
      return (prefix.alt || prefix.codeFallback === true) && matchesCode(prefix.code, event.code);
    });
  }

  function forward(event, phase) {
    post({
      type: "key",
      phase,
      key: event.key,
      code: event.code,
      alt: event.altKey,
      control: event.ctrlKey,
      meta: event.metaKey,
      shift: event.shiftKey,
      repeat: event.repeat,
    });
  }

  if (KEYBOARD) {
    window.paseoSetPrefixes = (next) => {
      prefixes = next;
    };
    addEventListener(
      "keydown",
      (event) => {
        if (!event.isTrusted || event.defaultPrevented) return;
        if (awaitingKeyUp && event.key === "Escape") {
          event.preventDefault();
          event.stopPropagation();
          awaitingKeyUp = false;
          forward(event, "down");
          return;
        }
        const prefix = matchPrefix(event);
        if (!prefix) return;
        // The page's own listeners run first and can keep the key.
        addEventListener(
          "keydown",
          (completed) => {
            if (completed !== event || completed.defaultPrevented) return;
            completed.preventDefault();
            if (prefix.holdRelease && (event.ctrlKey || event.altKey || event.metaKey)) {
              awaitingKeyUp = true;
            }
            forward(completed, "down");
          },
          { once: true },
        );
      },
      { capture: true },
    );
    addEventListener(
      "keyup",
      (event) => {
        if (!event.isTrusted || !awaitingKeyUp) return;
        if (!event.ctrlKey && !event.altKey && !event.metaKey) awaitingKeyUp = false;
        forward(event, "up");
      },
      { capture: true },
    );
    addEventListener("blur", () => {
      awaitingKeyUp = false;
    });
    // Tells the app which frames to give changed prefixes to.
    post({ type: "frame" });
  }

  function selectedText(target) {
    if (target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement) {
      const { selectionStart, selectionEnd, value } = target;
      return selectionStart === null ? "" : value.slice(selectionStart, selectionEnd);
    }
    return String(getSelection() ?? "");
  }

  function isTextField(target) {
    if (target instanceof HTMLTextAreaElement) return !target.readOnly && !target.disabled;
    if (target instanceof HTMLInputElement) {
      return target.selectionStart !== null && !target.readOnly && !target.disabled;
    }
    return target.isContentEditable;
  }

  addEventListener(
    "contextmenu",
    (event) => {
      const target = event.composedPath()[0];
      if (!event.isTrusted || !(target instanceof Element)) return;
      const link = target.closest("a[href], area[href]");
      post({
        type: "menu",
        link: typeof link?.href === "string" ? link.href : "",
        image: target instanceof HTMLImageElement ? target.currentSrc || target.src : "",
        editable: isTextField(target),
        hasSelection: selectedText(target).length > 0,
      });
    },
    { capture: true },
  );

  // The page around a frame hands messages on. The frame itself can only post to its parent.
  function relayFrame() {
    const maxLength = 4 * 1024 * 1024;
    const frame = () => document.querySelector("iframe");
    post({ type: "frame-start" });
    addEventListener("message", (event) => {
      if (event.source === null || event.source !== frame()?.contentWindow) return;
      let json;
      try {
        json = JSON.stringify(event.data);
      } catch {
        // Handled as a value without JSON.
      }
      let error = "";
      if (json === undefined) error = "message is not JSON-serializable";
      else if (json.length > maxLength) error = "message is larger than 4 MB";
      post({ type: "frame-message", json: error ? "" : json, error });
    });
    document.addEventListener(
      "load",
      (event) => {
        if (event.target === frame()) post({ type: "frame-load" });
      },
      { capture: true },
    );
    window.paseoPostToFrame = (json) => frame()?.contentWindow.postMessage(JSON.parse(json), "*");
    window.paseoSetFrameScrolls = (scrolls) =>
      frame()?.setAttribute("scrolling", scrolls ? "yes" : "no");
  }

  // WebKit keeps every wheel event over the page. What the document cannot scroll by is for the
  // list that the frame is in.
  function reportRoom() {
    let target = null;
    let last = "";
    function roomOf(element) {
      const { direction } = getComputedStyle(element);
      const width = element.scrollWidth - element.clientWidth;
      const left = element.scrollLeft + (direction === "rtl" ? width : 0);
      const height = element.scrollHeight - element.clientHeight;
      return (
        (element.scrollTop >= 1 ? 1 : 0) +
        (element.scrollTop <= height - 1 ? 2 : 0) +
        (left >= 1 ? 4 : 0) +
        (left <= width - 1 ? 8 : 0)
      );
    }
    function report() {
      const root = document.scrollingElement ?? document.documentElement;
      let content = 0;
      for (let element = target; element && element !== root; element = element.parentElement) {
        const { overflowX, overflowY } = getComputedStyle(element);
        const scrolls = (overflow) => overflow === "auto" || overflow === "scroll";
        const mask = (scrolls(overflowY) ? 3 : 0) + (scrolls(overflowX) ? 12 : 0);
        if (mask) content |= roomOf(element) & mask;
      }
      const room = { document: root ? roomOf(root) : 0, content };
      const next = JSON.stringify(room);
      if (next === last) return;
      last = next;
      post({ type: "room", ...room });
    }
    const options = { capture: true, passive: true };
    addEventListener(
      "mousemove",
      (event) => {
        const next = event.composedPath()[0];
        target = next instanceof Element ? next : null;
        report();
      },
      options,
    );
    addEventListener("scroll", report, options);
    addEventListener("load", report);
  }

  if (FRAME) {
    if (isMainFrame) relayFrame();
    else reportRoom();
  }
  if (!isMainFrame) return;

  let icon = null;
  function reportIcon() {
    const link = document.querySelector('link[rel~="icon" i][href]');
    const next =
      link?.href || (/^https?:$/.test(location.protocol) ? `${location.origin}/favicon.ico` : "");
    if (next === icon) return;
    icon = next;
    post({ type: "icon", url: next });
  }

  function hasBackground(element) {
    if (!element) return false;
    const { backgroundColor, backgroundImage } = getComputedStyle(element);
    return backgroundImage !== "none" || !/^rgba\(.*, 0\)$/.test(backgroundColor);
  }
  function reportBackground() {
    const own = hasBackground(document.documentElement) || hasBackground(document.body);
    post({ type: "background", own });
  }
  // A style sheet can still come after the document.
  addEventListener("load", reportBackground);

  addEventListener("DOMContentLoaded", () => {
    post({ type: "ready" });
    reportBackground();
    reportIcon();
    if (document.head) {
      new MutationObserver(reportIcon).observe(document.head, {
        attributeFilter: ["href", "rel"],
        childList: true,
        subtree: true,
      });
    }
  });
})();
