import { useRef, type ReactNode } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { motion } from "motion/react";
import { cn } from "@/lib/cn";
import { SPRING_GENTLE, TRANSITION_FAST } from "@/lib/motion";

export function ModalDialog({
  open, onOpenChange, label, backdropClassName, panelClassName, focusPanelOnOpen, children,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  label: string;
  backdropClassName: string;
  panelClassName: string;
  focusPanelOnOpen?: boolean;
  children: ReactNode;
}) {
  const opener = useRef<HTMLElement | null>(null);

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay asChild>
          <motion.div
            data-ignore-keyboard
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            transition={TRANSITION_FAST}
            className={cn("fixed inset-0 flex items-center justify-center backdrop-blur-xs p-4", backdropClassName)}
          >
            <Dialog.Content
              asChild
              aria-modal="true"
              aria-describedby={undefined}
              onOpenAutoFocus={(event) => {
                const active = document.activeElement;
                opener.current = active instanceof HTMLElement ? active : null;
                if (focusPanelOnOpen && event.currentTarget instanceof HTMLElement) {
                  event.preventDefault();
                  event.currentTarget.focus({ preventScroll: true });
                }
              }}
              onCloseAutoFocus={(event) => {
                event.preventDefault();
                const trigger = opener.current;
                if (trigger?.isConnected) trigger.focus({ preventScroll: true });
              }}
            >
              <motion.div
                initial={{ opacity: 0, scale: 0.96, y: 8 }}
                animate={{ opacity: 1, scale: 1, y: 0 }}
                transition={SPRING_GENTLE}
                className={panelClassName}
              >
                <Dialog.Title className="sr-only">{label}</Dialog.Title>
                {children}
              </motion.div>
            </Dialog.Content>
          </motion.div>
        </Dialog.Overlay>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
