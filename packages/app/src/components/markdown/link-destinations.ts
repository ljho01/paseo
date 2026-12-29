// A destination in angle brackets, or one that ends at a space or an unmatched parenthesis.
const DESTINATION = String.raw`<((?:\\.|[^<>\\\n])*)>|((?:\\.|[^\s()\\]|\((?:\\.|[^\s()\\]|\((?:\\.|[^\s()\\])*\))*\))+)`;
const INLINE_LINK = new RegExp(String.raw`\]\(\s*(?:${DESTINATION})`, "g");
const DEFINITION = new RegExp(String.raw`^[\s>]*\[(?:\\.|[^\]\\])+\]:\s*(?:${DESTINATION})`, "gm");
const AUTOLINK = /<([a-z][a-z0-9+.-]{1,31}:[^\s<>]*)>/gi;
const ESCAPED = /\\([!-/:-@[-`{-~])/g;

/**
 * The destinations of the links and images of `source`. It may find some in code too, so use it only
 * to look up the links the Markdown engine reads.
 */
export function scanLinkDestinations(source: string): string[] {
  const destinations = new Set<string>();
  if (source.includes("](")) collect(source.matchAll(INLINE_LINK));
  if (source.includes("]:")) collect(source.matchAll(DEFINITION));
  if (source.includes("<")) {
    for (const [, url] of source.matchAll(AUTOLINK)) destinations.add(url);
  }
  return [...destinations];

  function collect(matches: Iterable<RegExpMatchArray>) {
    for (const [, bracketed, bare] of matches) {
      destinations.add((bracketed ?? bare).replace(ESCAPED, "$1"));
    }
  }
}
