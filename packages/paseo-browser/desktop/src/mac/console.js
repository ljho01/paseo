// Runs in the page's own world, before its scripts, once an agent has asked for
// its logs. It tells guest.js of each message through an event whose name only
// the two know. The texts are those of Chromium's `console-message`: each value
// as a string, with no formatting.
((channel) => {
  const target = window;
  const { dispatchEvent } = EventTarget.prototype;
  const { apply } = Reflect;
  const { stringify } = JSON;
  const { CustomEvent, console, Error, String } = window;

  function text(value) {
    try {
      return String(value);
    } catch {
      return "[object Object]";
    }
  }
  function send(level, message, source, line) {
    const detail = stringify({ level, message, source, line });
    apply(dispatchEvent, target, [new CustomEvent(channel, { detail })]);
  }
  // The first place in the stack that is the page's.
  function place(stack, skipped) {
    const lines = text(stack ?? "")
      .split("\n")
      .slice(skipped);
    for (const line of lines) {
      const match = /(?:^|@)([a-z][a-z0-9+.-]*:.*):(\d+):\d+$/i.exec(line);
      if (match) return [match[1], Number(match[2])];
    }
    return [location.href, 0];
  }
  function wrap(name, level, message) {
    const original = console[name];
    if (typeof original !== "function") return;
    console[name] = function (...values) {
      const shown = message(values);
      if (shown !== null) send(level, shown, ...place(new Error().stack, 1));
      return apply(original, this, values);
    };
  }

  const joined = (values) => values.map(text).join(" ");
  const counts = new Map();
  for (const name of ["log", "info", "dir", "dirxml", "table", "group", "groupCollapsed"]) {
    wrap(name, 1, joined);
  }
  wrap("debug", 0, joined);
  wrap("warn", 2, joined);
  wrap("error", 3, joined);
  wrap("trace", 1, (values) => (values.length > 0 ? joined(values) : "console.trace"));
  wrap("assert", 3, ([holds, ...values]) => {
    if (holds) return null;
    return values.length > 0 ? joined(values) : "console.assert";
  });
  wrap("count", 1, ([label = "default"]) => {
    counts.set(label, (counts.get(label) ?? 0) + 1);
    return `${label}: ${counts.get(label)}`;
  });

  // The page's own listeners come before the one that is added last, and can
  // keep an error to themselves.
  function uncaught(type, report) {
    const last = (event) => {
      if (!event.defaultPrevented) report(event);
    };
    addEventListener(type, () => addEventListener(type, last, { once: true }), { capture: true });
  }
  uncaught("error", (event) => {
    if (event.message === undefined) return;
    send(3, `Uncaught ${event.message}`, event.filename || location.href, event.lineno ?? 0);
  });
  uncaught("unhandledrejection", ({ reason }) => {
    send(3, `Uncaught (in promise) ${text(reason)}`, ...place(reason?.stack, 0));
  });
})(CHANNEL);
