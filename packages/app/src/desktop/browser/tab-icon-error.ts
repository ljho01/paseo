/** Electron leaves a gap where an icon does not load. */
export function onTabIconError(_browserId: string, _faviconUrl: string): (() => void) | undefined {
  return undefined;
}
