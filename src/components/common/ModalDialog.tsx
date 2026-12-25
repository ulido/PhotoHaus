import React, { useEffect, useId, useRef } from "react";
import { X } from "lucide-react";
import { useI18n } from "../../i18n";

interface ModalDialogProps {
  open: boolean;
  onClose: () => void;
  title: string;
  widthClass?: string;
  lightDismiss?: boolean;
  children: React.ReactNode;
}

/**
 * Accessible native <dialog> modal following Modern Web Guidance:
 * - Opens via showModal() for native top-layer, inert background, Esc dismissal, and focus return.
 * - Includes pointer-bounds fallback for light-dismiss on Safari 15.6 / macOS 12.
 */
export function ModalDialog({
  open,
  onClose,
  title,
  widthClass = "w-[620px]",
  lightDismiss = true,
  children,
}: ModalDialogProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const titleId = useId();
  const pressedOutsideRef = useRef(false);
  const { t } = useI18n();

  useEffect(() => {
    const dlg = dialogRef.current;
    if (!dlg) return;
    if (open && !dlg.open) {
      dlg.showModal();
    } else if (!open && dlg.open) {
      dlg.close();
    }
  }, [open]);

  const isOutside = (e: React.PointerEvent<HTMLDialogElement>) => {
    const dlg = dialogRef.current;
    if (!dlg) return false;
    const rect = dlg.getBoundingClientRect();
    return (
      e.clientX < rect.left ||
      e.clientX > rect.right ||
      e.clientY < rect.top ||
      e.clientY > rect.bottom
    );
  };

  if (!open) return null;

  return (
    <dialog
      ref={dialogRef}
      aria-labelledby={titleId}
      className={`${widthClass} overflow-hidden`}
      onClose={() => {
        if (dialogRef.current) {
          dialogRef.current.returnValue = "";
        }
        onClose();
      }}
      onPointerDown={(e) => {
        if (lightDismiss) {
          pressedOutsideRef.current = isOutside(e);
        }
      }}
      onPointerUp={(e) => {
        if (lightDismiss && pressedOutsideRef.current && isOutside(e)) {
          dialogRef.current?.close();
        }
        pressedOutsideRef.current = false;
      }}
    >
      <div className="flex items-center justify-between border-b border-line px-6 py-4 bg-subtle">
        <h1 id={titleId} className="text-xl font-semibold text-ink m-0">
          {title}
        </h1>
        <button
          type="button"
          onClick={() => dialogRef.current?.close()}
          className="inline-flex items-center gap-1.5 rounded-lg px-3 py-2 text-sm font-medium text-ink hover:bg-surface border border-line min-h-[40px]"
        >
          <X className="w-4 h-4" aria-hidden="true" />
          <span>{t.close}</span>
        </button>
      </div>
      <div className="overflow-y-auto p-6">{children}</div>
    </dialog>
  );
}
