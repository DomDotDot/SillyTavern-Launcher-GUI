import React, { useEffect, useId, useRef } from "react";

interface ConfirmDialogProps {
  open: boolean;
  title: string;
  description: string;
  confirmLabel?: string;
  cancelLabel?: string;
  destructive?: boolean;
  busy?: boolean;
  onConfirm: () => void;
  onCancel: () => void;
  extraContent?: React.ReactNode;
}

export function ConfirmDialog({
  open,
  title,
  description,
  confirmLabel = "Confirm",
  cancelLabel = "Cancel",
  destructive = false,
  busy = false,
  onConfirm,
  onCancel,
  extraContent,
}: ConfirmDialogProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const titleId = useId();

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;

    if (open && !dialog.open) {
      dialog.showModal();
    } else if (!open && dialog.open) {
      dialog.close();
    }
  }, [open]);

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;

    const handleClose = () => {
      const value = dialog.returnValue;
      dialog.returnValue = "";
      if (value !== "confirm" && open) {
        onCancel();
      }
    };

    const handleCancel = (e: Event) => {
      if (busy) {
        e.preventDefault();
        return;
      }
      e.preventDefault();
      onCancel();
    };

    dialog.addEventListener("close", handleClose);
    dialog.addEventListener("cancel", handleCancel);
    return () => {
      dialog.removeEventListener("close", handleClose);
      dialog.removeEventListener("cancel", handleCancel);
    };
  }, [busy, onCancel, open]);

  return (
    <dialog
      ref={dialogRef}
      aria-labelledby={titleId}
      className="fluent-dialog"
      {...({ closedby: busy ? "none" : "closerequest" } as Record<string, unknown>)}
    >
      <div className="p-5 space-y-3">
        <h1 id={titleId} className="text-[17px] font-semibold m-0">
          {title}
        </h1>
        <p className="text-[13px] text-[var(--text-secondary)] m-0 leading-relaxed">
          {description}
        </p>
        {extraContent}
      </div>

      <div className="flex items-center justify-end gap-2 px-5 py-3.5 bg-[var(--bg-card-secondary)] border-t border-[var(--border-hairline)] rounded-b-lg">
        <button
          type="button"
          className="fluent-btn"
          autoFocus={destructive}
          disabled={busy}
          onClick={() => {
            dialogRef.current?.close("cancel");
            onCancel();
          }}
        >
          {cancelLabel}
        </button>
        <button
          type="button"
          className={`fluent-btn ${destructive ? "fluent-btn-danger" : "fluent-btn-primary"}`}
          autoFocus={!destructive}
          disabled={busy}
          onClick={() => {
            if (dialogRef.current) {
              dialogRef.current.returnValue = "confirm";
            }
            onConfirm();
          }}
        >
          {busy ? "Working..." : confirmLabel}
        </button>
      </div>
    </dialog>
  );
}
