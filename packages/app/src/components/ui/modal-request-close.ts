/** Which of the platform's own requests to close a modal reach its owner: all of them. */
export function ownedRequestClose(onRequestClose: () => void): () => void {
  return onRequestClose;
}
