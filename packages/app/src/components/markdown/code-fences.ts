import {
  checkFenceContainerExit,
  classifyBlockLine,
  createBlockScanState,
  findLineEnd,
  isClosingFenceAt,
  measureIndentAt,
} from "./block-scan";

export interface CodeFence {
  info: string;
  code: string;
}

/**
 * A line of code without the fence's own indent. The engine turns the white space a line starts
 * with into spaces, to tab stops of 4.
 */
function readCodeLine(line: string, fenceIndent: number): string {
  const { spaces, offset } = measureIndentAt(line, 0, line.length);
  return " ".repeat(Math.max(0, spaces - fenceIndent)) + line.slice(offset);
}

/** The fenced code blocks of `source`, with the code the Markdown engine reads in them. */
export function scanCodeFences(source: string): CodeFence[] {
  if (!source.includes("```") && !source.includes("~~~")) return [];
  const fences: CodeFence[] = [];
  const state = createBlockScanState();
  let at = 0;
  while (at < source.length) {
    const { contentEnd, nextLineStart } = findLineEnd(source, at);
    const line = classifyBlockLine(state, source, at, contentEnd);
    at = nextLineStart;
    if (line.kind !== "fence") continue;
    const code: string[] = [];
    while (at < source.length) {
      const body = findLineEnd(source, at);
      const { exited, afterQuotes } = checkFenceContainerExit(
        source,
        at,
        body.contentEnd,
        line.quoteDepth,
        line.listMinIndent,
      );
      if (exited) break;
      at = body.nextLineStart;
      if (
        isClosingFenceAt(
          source,
          afterQuotes,
          body.contentEnd,
          line.maxCloseIndent,
          line.char,
          line.length,
        )
      ) {
        break;
      }
      code.push(readCodeLine(source.slice(afterQuotes, body.contentEnd), line.contentStripIndent));
    }
    fences.push({ info: line.info, code: code.join("\n") });
  }
  return fences;
}
