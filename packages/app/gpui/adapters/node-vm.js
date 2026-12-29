/** Compiles like Node's, and throws the engine's error for code that does not. It runs nothing. */
export function Script(code) {
  // oxlint-disable-next-line no-new-func -- compiling is the point, and nothing calls the result.
  void new Function(`return ${code}`);
}
