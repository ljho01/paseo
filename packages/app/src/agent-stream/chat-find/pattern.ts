/** A query as a pattern: any case, and any white space where the query has some. */
export function createFindPattern(query: string): RegExp {
  const words = query
    .trim()
    .split(/\s+/)
    .map((word) => word.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
  return new RegExp(words.join("\\s+"), "giu");
}
