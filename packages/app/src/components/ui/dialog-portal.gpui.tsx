import type { ReactNode } from "react";
import { Modal } from "@/components/ui/modal";

export const hasDialogPortal = true;

/** A GPUI modal is a layer of the window, which keeps keyboard focus inside it. */
export function DialogPortal({ children }: { children: ReactNode }): ReactNode {
  return (
    <Modal visible transparent animationType="none">
      {children}
    </Modal>
  );
}
