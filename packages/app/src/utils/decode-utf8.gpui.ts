/**
 * Decodes UTF-8 text, dropping a leading byte order mark and replacing malformed sequences. The
 * GPUI runtime has a native TextDecoder, which the other native platforms lack.
 */
export function decodeUtf8(bytes: Uint8Array): string {
  return new TextDecoder().decode(bytes);
}
