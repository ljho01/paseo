/** Reads the files that are dropped on an editor, as CodeMirror does. */

/** Two control characters in a row, which text does not have. */
// eslint-disable-next-line no-control-regex
const BINARY = /[\x00-\x08\x0e-\x1f]{2}/;

/** The text of each file, without those that are not text or cannot be read. */
export async function readDroppedFiles(
  paths: readonly string[],
  read: (path: string) => Promise<string>,
): Promise<string[]> {
  const texts = await Promise.all(paths.map((path) => read(path).catch(() => null)));
  return texts.filter((text) => text !== null && !BINARY.test(text)) as string[];
}
