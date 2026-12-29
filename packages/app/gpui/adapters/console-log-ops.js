const LEVELS = { debug: "debug", log: "info", info: "info", warn: "warn", error: "error" };
const LONGEST_MESSAGE = 20_000;

function describe(value) {
  if (typeof value === "string") return value;
  if (value instanceof Error) return value.stack || String(value);
  if (typeof value !== "object" || value === null) return String(value);
  try {
    return JSON.stringify(value, (_key, inner) => (inner instanceof Error ? String(inner) : inner));
  } catch {
    // A cycle, or a getter that throws.
    return String(value);
  }
}

/** Copies what the console prints to `write(level, message)`. */
export function copyConsole(target, write) {
  for (const [method, level] of Object.entries(LEVELS)) {
    const print = target[method];
    target[method] = (...values) => {
      print?.apply(target, values);
      write(level, values.map(describe).join(" ").slice(0, LONGEST_MESSAGE));
    };
  }
}
