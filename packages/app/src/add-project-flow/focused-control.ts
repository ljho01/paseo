/** Tells which view holds the result rows. Only a renderer without a document needs it. */
export const resultRowsRef = undefined;

/** Native moves no focus to buttons from a hardware keyboard, so Enter always reaches the sheet. */
export function focusedControlOwnsEnter(): boolean {
  return false;
}
