/**
 * Calls the listener when the app should give back what it can rebuild. Only a platform whose
 * JavaScript shares one process with the rest of the app needs that.
 */
export function onMemoryWarning(_listener: () => void): () => void {
  return () => undefined;
}
