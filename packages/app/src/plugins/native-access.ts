/**
 * What the platform gives plugin code besides what Paseo hands it. Browsers give no native modules,
 * and on phones plugins get React Native as it is.
 */

/** The `react-native` that plugins import. */
export function limitReactNative(source: Record<string, unknown>): Record<string, unknown> {
  return source;
}

/** Runs before the first plugin does. */
export function closeNativeAccess(): void {}
