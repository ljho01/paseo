export function annotationAdapter(
  _installation: { serverId: string; pluginId: string },
  _source: string,
  _signal?: AbortSignal,
): { source: string; install: unknown } | null {
  return null;
}
