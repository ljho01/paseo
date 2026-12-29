const HTML_PREFIX = "data:text/html;charset=utf-8,";

/** The plugin encodes its complete document with encodeURIComponent, not form encoding. */
export function readVisualizeDocument(url: string): string | null {
  if (!url.startsWith(HTML_PREFIX)) return null;
  try {
    return decodeURIComponent(url.slice(HTML_PREFIX.length));
  } catch {
    return null;
  }
}

// An embedded screenshot can be a single line several million characters long. Use bounded
// text runs even then. Prefer whole lines and keep UTF-16 pairs and CRLF together.
export function sourceRuns(source: string): string[] {
  const result: string[] = [];
  for (let start = 0; start < source.length; ) {
    let end = Math.min(start + 2048, source.length);
    if (end < source.length) {
      const newline = source.slice(start, end).lastIndexOf("\n");
      if (newline >= 0) end = start + newline + 1;
      else {
        const last = source.charCodeAt(end - 1);
        if ((last >= 0xd800 && last <= 0xdbff) || (last === 13 && source[end] === "\n")) end--;
      }
    }
    result.push(source.slice(start, end));
    start = end;
  }
  return result;
}
