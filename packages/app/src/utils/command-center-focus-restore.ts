/** What had the keyboard before the command center: a DOM element, or something outside the DOM. */
export type CommandCenterFocusTarget = HTMLElement | { focus(): void; isFocused(): boolean };

let focusRestoreElement: CommandCenterFocusTarget | null = null;

export function setCommandCenterFocusRestoreElement(el: CommandCenterFocusTarget | null): void {
  focusRestoreElement = el;
}

export function takeCommandCenterFocusRestoreElement(): CommandCenterFocusTarget | null {
  const el = focusRestoreElement;
  focusRestoreElement = null;
  return el;
}

export function clearCommandCenterFocusRestoreElement(): void {
  focusRestoreElement = null;
}
