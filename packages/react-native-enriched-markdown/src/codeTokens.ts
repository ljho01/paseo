import { CODE_HIGHLIGHT_ROLES, type CodeHighlightRole } from './codeHighlightRoles';

/** A run of code in one colour, plain text without a role. */
export interface CodeToken {
  text: string;
  role: CodeHighlightRole | null;
}

const PLAIN = 'A';
const FIRST_ROLE = 'B'.charCodeAt(0);
const LETTERS = new Map<string, string>(
  CODE_HIGHLIGHT_ROLES.map((role, index) => [
    role,
    String.fromCharCode(FIRST_ROLE + index),
  ])
);

/**
 * Names a piece of code in `DesktopOptions.codeTokens`: its length and 32 bit
 * FNV-1a hash over UTF-16 units. The renderer computes the same name (`code_key`
 * in desktop/src/model.rs).
 */
export function codeTokensKey(code: string): string {
  let hash = 0x811c9dc5;
  for (let index = 0; index < code.length; index++) {
    hash = Math.imul(hash ^ code.charCodeAt(index), 0x01000193);
  }
  return `${code.length}:${(hash >>> 0).toString(16)}`;
}

/**
 * Encodes tokens for `DesktopOptions.codeTokens`: for each run its length in
 * UTF-16 units in base 36, then a letter for its role. Text after the last run
 * is plain.
 */
export function encodeCodeTokens(tokens: Iterable<CodeToken>): string {
  let encoded = '';
  let length = 0;
  let letter = PLAIN;
  for (const token of tokens) {
    const next = (token.role && LETTERS.get(token.role)) ?? PLAIN;
    if (next !== letter && length > 0) {
      encoded += length.toString(36) + letter;
      length = 0;
    }
    letter = next;
    length += token.text.length;
  }
  return letter === PLAIN || length === 0
    ? encoded
    : encoded + length.toString(36) + letter;
}
