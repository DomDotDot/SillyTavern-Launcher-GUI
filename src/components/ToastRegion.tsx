import { useEffect, useRef, useState } from "react";
import { AlertTriangle, CheckCircle2, Info, X, XCircle } from "lucide-react";
import { useLauncher, type ToastItem } from "../context/LauncherContext";

function ToastCard({
  toast,
  onDismiss,
}: {
  toast: ToastItem;
  onDismiss: (id: string) => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [focused, setFocused] = useState(false);

  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const modalOpen = Boolean(document.querySelector("dialog[open]"));
    if (modalOpen) return;

    try {
      if (typeof el.showPopover === "function" && !el.matches(":popover-open")) {
        el.showPopover();
      } else {
        el.classList.add(":popover-open");
      }
    } catch {
      el.classList.add(":popover-open");
    }

    return () => {
      try {
        if (typeof el.hidePopover === "function" && el.matches(":popover-open")) {
          el.hidePopover();
        }
      } catch {
        // Ignore cleanup errors
      }
    };
  }, []);

  useEffect(() => {
    if (focused) return;
    const duration = toast.kind === "error" ? 9000 : 5000;
    const timer = window.setTimeout(() => onDismiss(toast.id), duration);
    return () => window.clearTimeout(timer);
  }, [focused, onDismiss, toast.id, toast.kind]);

  const { Icon, color } = {
    info: { Icon: Info, color: "var(--info)" },
    success: { Icon: CheckCircle2, color: "var(--success)" },
    warning: { Icon: AlertTriangle, color: "var(--warning)" },
    error: { Icon: XCircle, color: "var(--danger)" },
  }[toast.kind];

  return (
    <div
      ref={ref}
      popover="manual"
      className="fluent-toast"
      onFocus={() => setFocused(true)}
      onBlur={() => setFocused(false)}
    >
      <Icon className="w-4 h-4 mt-0.5 shrink-0" style={{ color }} />
      <div className="min-w-0 flex-1">
        <div className="text-[13px] font-semibold leading-snug">{toast.title}</div>
        {toast.message && (
          <div className="text-[12px] text-[var(--text-secondary)] mt-0.5 break-words">
            {toast.message}
          </div>
        )}
      </div>
      <button
        type="button"
        aria-label="Dismiss notification"
        onClick={() => onDismiss(toast.id)}
        className="fluent-btn fluent-btn-subtle !min-h-6 !p-1 shrink-0"
      >
        <X className="w-3.5 h-3.5" />
      </button>
    </div>
  );
}

export function ToastRegion() {
  const { toasts, dismissToast } = useLauncher();
  const [liveAnnouncement, setLiveAnnouncement] = useState("");
  const lastAnnounced = useRef<string | null>(null);

  useEffect(() => {
    const latest = toasts[toasts.length - 1];
    if (!latest || latest.id === lastAnnounced.current) return;
    lastAnnounced.current = latest.id;

    const text = latest.message ? `${latest.title}. ${latest.message}` : latest.title;
    const doc = document as Document & { ariaNotify?: (msg: string) => void };
    if (typeof doc.ariaNotify === "function") {
      doc.ariaNotify(text);
    } else {
      setLiveAnnouncement(text);
    }
  }, [toasts]);

  return (
    <>
      <p className="inclusively-hidden">Screen reader notifications</p>
      <div aria-live="polite" className="inclusively-hidden">
        {liveAnnouncement}
      </div>
      <div role="region" aria-label="Notifications" className="fluent-toast-region">
        {toasts.map((toast) => (
          <ToastCard key={toast.id} toast={toast} onDismiss={dismissToast} />
        ))}
      </div>
    </>
  );
}
