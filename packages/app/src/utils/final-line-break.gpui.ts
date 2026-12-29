/** Text to show, whose final line break is not a line of its own, as in a browser. */
export function withoutFinalLineBreak(text: string): string {
  return text.endsWith("\n") ? text.slice(0, -1) : text;
}
