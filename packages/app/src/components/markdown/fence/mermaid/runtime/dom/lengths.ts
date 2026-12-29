const PIXELS: Record<string, number> = {
  px: 1,
  pt: 4 / 3,
  pc: 16,
  in: 96,
  cm: 96 / 2.54,
  mm: 96 / 25.4,
  rem: 16,
};

/** A CSS length in pixels, or null for `auto` and for what is no length. */
export function parseLength(text: string, em: number, whole = 0, ex = em / 2): number | null {
  const match = /^\s*([+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?)\s*([a-z%]*)/i.exec(text);
  if (!match) return null;
  const amount = Number(match[1]);
  const unit = match[2].toLowerCase();
  if (unit === "") return amount;
  if (unit === "%") return (amount / 100) * whole;
  if (unit === "em") return amount * em;
  if (unit === "ex") return amount * ex;
  if (unit === "ch") return (amount * em) / 2;
  return unit in PIXELS ? amount * PIXELS[unit] : null;
}
