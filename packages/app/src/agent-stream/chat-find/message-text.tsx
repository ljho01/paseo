import type { ComponentProps } from "react";
import { AppearanceText } from "@/appearance/text";

export interface MessageTextProps extends Omit<ComponentProps<typeof AppearanceText>, "children"> {
  messageId: string;
  children: string;
}

/** The plain text of a message, which chat find searches. */
export function MessageText({ messageId: _messageId, ...props }: MessageTextProps) {
  return <AppearanceText {...props} />;
}
