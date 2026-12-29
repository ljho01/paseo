import { type CodeHighlightRole } from './codeHighlightRoles';
/** A run of code in one colour, plain text without a role. */
export interface CodeToken {
    text: string;
    role: CodeHighlightRole | null;
}
/**
 * Names a piece of code in `DesktopOptions.codeTokens`: its length and 32 bit
 * FNV-1a hash over UTF-16 units. The renderer computes the same name (`code_key`
 * in desktop/src/model.rs).
 */
export declare function codeTokensKey(code: string): string;
/**
 * Encodes tokens for `DesktopOptions.codeTokens`: for each run its length in
 * UTF-16 units in base 36, then a letter for its role. Text after the last run
 * is plain.
 */
export declare function encodeCodeTokens(tokens: Iterable<CodeToken>): string;
