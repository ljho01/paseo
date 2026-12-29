import type { PromptEditorProps, PromptTokenPill } from "@/rich-text";
import type { Theme } from "@/styles/theme";

// Pills are drawn by the web editor and by GPUI's text input. The text input of iOS and Android
// shows a prompt as plain text, so there is nothing to draw here.
export const renderPromptToken: PromptEditorProps["renderToken"] = undefined;

export function promptTokenPill(_theme: Theme): PromptTokenPill | undefined {
  return undefined;
}
