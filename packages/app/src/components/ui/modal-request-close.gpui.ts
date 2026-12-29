import { getTopOverlayKeys } from "@/keyboard";

/**
 * The renderer asks a modal to close for every Escape press, also one its overlay has used for
 * something else, such as clearing a search. An overlay that takes the key closes the modal itself.
 */
export function ownedRequestClose(onRequestClose: () => void): () => void {
  return () => {
    if (!getTopOverlayKeys().includes("Escape")) onRequestClose();
  };
}
