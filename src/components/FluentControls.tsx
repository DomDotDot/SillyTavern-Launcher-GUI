import React from "react";
import { AlertTriangle, CheckCircle2, Info, XCircle } from "lucide-react";
import type { ServerStatus } from "../types/ipc";

export function FluentCard({
  children,
  className = "",
}: {
  children: React.ReactNode;
  className?: string;
}) {
  return <section className={`fluent-card p-4 ${className}`}>{children}</section>;
}

export function SettingRow({
  title,
  description,
  children,
  icon,
}: {
  title: React.ReactNode;
  description?: React.ReactNode;
  children: React.ReactNode;
  icon?: React.ReactNode;
}) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-4 py-3 border-b last:border-b-0 border-[var(--border-hairline)]">
      <div className="flex items-start gap-3 min-w-0 flex-1">
        {icon && (
          <div className="mt-0.5 text-[var(--text-secondary)] shrink-0">{icon}</div>
        )}
        <div className="min-w-0">
          <div className="text-[13.5px] font-medium text-[var(--text-primary)]">
            {title}
          </div>
          {description && (
            <div className="text-[12px] text-[var(--text-secondary)] mt-0.5">
              {description}
            </div>
          )}
        </div>
      </div>
      <div className="shrink-0 flex items-center gap-2">{children}</div>
    </div>
  );
}

export function ToggleSwitch({
  checked,
  onChange,
  disabled = false,
  label,
}: {
  checked: boolean;
  onChange: (next: boolean) => void;
  disabled?: boolean;
  label: string;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className="relative inline-flex h-5 w-10 items-center rounded-full border transition-colors cursor-pointer disabled:opacity-45 disabled:cursor-not-allowed focus-visible:outline-2 focus-visible:outline-[var(--accent)] focus-visible:outline-offset-2"
      style={{
        backgroundColor: checked ? "var(--accent)" : "var(--bg-control)",
        borderColor: checked ? "transparent" : "var(--border-strong)",
      }}
    >
      <span
        className="inline-block h-3.5 w-3.5 rounded-full transition-transform"
        style={{
          transform: checked ? "translateX(21px)" : "translateX(3px)",
          backgroundColor: checked ? "var(--accent-fg)" : "var(--text-secondary)",
        }}
      />
    </button>
  );
}

export function StatusPill({ status }: { status: ServerStatus }) {
  const cfg = (() => {
    switch (status.state) {
      case "running":
        return {
          label: "Running",
          color: "var(--success)",
          bg: "var(--success-bg)",
        };
      case "starting":
        return {
          label: "Starting...",
          color: "var(--info)",
          bg: "var(--info-bg)",
        };
      case "installing_deps":
        return {
          label: "Installing Deps...",
          color: "var(--info)",
          bg: "var(--info-bg)",
        };
      case "stopping":
        return {
          label: "Stopping...",
          color: "var(--warning)",
          bg: "var(--warning-bg)",
        };
      case "error":
        return {
          label: "Error",
          color: "var(--danger)",
          bg: "var(--danger-bg)",
        };
      default:
        return {
          label: "Stopped",
          color: "var(--text-secondary)",
          bg: "var(--bg-control-hover)",
        };
    }
  })();

  return (
    <span
      className="inline-flex items-center gap-1.5 rounded-full px-2.5 py-0.5 text-[12px] font-medium"
      style={{ backgroundColor: cfg.bg, color: cfg.color }}
    >
      <span
        className="h-2 w-2 rounded-full"
        style={{ backgroundColor: cfg.color }}
      />
      {cfg.label}
    </span>
  );
}

export function InfoBar({
  kind = "info",
  title,
  message,
  action,
  onDismiss,
}: {
  kind?: "info" | "success" | "warning" | "error";
  title: string;
  message?: string;
  action?: React.ReactNode;
  onDismiss?: () => void;
}) {
  const palette = {
    info: { bg: "var(--info-bg)", fg: "var(--info)", Icon: Info },
    success: { bg: "var(--success-bg)", fg: "var(--success)", Icon: CheckCircle2 },
    warning: { bg: "var(--warning-bg)", fg: "var(--warning)", Icon: AlertTriangle },
    error: { bg: "var(--danger-bg)", fg: "var(--danger)", Icon: XCircle },
  }[kind];

  const Icon = palette.Icon;

  return (
    <div
      className="flex flex-wrap items-center justify-between gap-3 rounded-lg px-3.5 py-2.5 border"
      style={{
        backgroundColor: palette.bg,
        borderColor: "color-mix(in srgb, currentColor 20%, transparent)",
        color: "var(--text-primary)",
      }}
    >
      <div className="flex items-start gap-2.5 min-w-0 flex-1">
        <Icon className="w-4 h-4 mt-0.5 shrink-0" style={{ color: palette.fg }} />
        <div className="min-w-0">
          <div className="text-[13px] font-semibold">{title}</div>
          {message && (
            <div className="text-[12px] text-[var(--text-secondary)] mt-0.5 break-words">
              {message}
            </div>
          )}
        </div>
      </div>
      <div className="flex items-center gap-2 shrink-0">
        {action}
        {onDismiss && (
          <button type="button" className="fluent-btn fluent-btn-subtle text-xs" onClick={onDismiss}>
            Dismiss
          </button>
        )}
      </div>
    </div>
  );
}

export function ProgressBar({
  label,
  percent,
}: {
  label: string;
  percent: number | null;
}) {
  return (
    <div className="w-full space-y-1">
      <div className="flex items-center justify-between text-[12px] text-[var(--text-secondary)]">
        <span className="truncate">{label}</span>
        {percent !== null && <span className="font-mono">{percent}%</span>}
      </div>
      <progress
        className="fluent-progress"
        max={100}
        value={percent === null ? undefined : Math.max(0, Math.min(100, percent))}
        aria-label={label}
      />
    </div>
  );
}

export function SegmentedControl<T extends string>({
  options,
  value,
  onChange,
  ariaLabel,
}: {
  options: Array<{ value: T; label: string }>;
  value: T;
  onChange: (next: T) => void;
  ariaLabel: string;
}) {
  return (
    <div
      role="tablist"
      aria-label={ariaLabel}
      className="inline-flex rounded-md p-0.5 border border-[var(--border-control)] bg-[var(--bg-card-secondary)]"
    >
      {options.map((opt) => {
        const selected = opt.value === value;
        return (
          <button
            key={opt.value}
            type="button"
            role="tab"
            aria-selected={selected}
            onClick={() => onChange(opt.value)}
            className="px-3 py-1 rounded-[4px] text-[12.5px] font-medium cursor-pointer transition-colors"
            style={{
              backgroundColor: selected ? "var(--bg-card)" : "transparent",
              color: selected ? "var(--text-primary)" : "var(--text-secondary)",
              boxShadow: selected ? "var(--shadow-card)" : "none",
            }}
          >
            {opt.label}
          </button>
        );
      })}
    </div>
  );
}
