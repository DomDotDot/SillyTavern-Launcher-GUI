import React, { useEffect, useMemo, useRef, useState } from "react";
import { ArrowDownToLine, Copy, Search, Trash2 } from "lucide-react";
import { useLauncher } from "../context/LauncherContext";
import type { LogEntry } from "../types/ipc";

const ANSI_FG: Record<number, string> = {
  30: "#585b70",
  31: "#f38ba8",
  32: "#a6e3a1",
  33: "#f9e2af",
  34: "#74c7ec",
  35: "#cba6f7",
  36: "#89dceb",
  37: "#cdd6f4",
  90: "#7f849c",
  91: "#f38ba8",
  92: "#a6e3a1",
  93: "#f9e2af",
  94: "#89b4fa",
  95: "#f5c2e7",
  96: "#94e2d5",
  97: "#ffffff",
};

interface AnsiSegment {
  text: string;
  color?: string;
  bold?: boolean;
  dim?: boolean;
}

function parseAnsiLine(raw: string): AnsiSegment[] {
  const regex = /\x1b\[([0-9;]*)m/g;
  const segments: AnsiSegment[] = [];
  let lastIndex = 0;
  let currentColor: string | undefined;
  let bold = false;
  let dim = false;

  let match: RegExpExecArray | null;
  while ((match = regex.exec(raw)) !== null) {
    if (match.index > lastIndex) {
      segments.push({
        text: raw.slice(lastIndex, match.index),
        color: currentColor,
        bold,
        dim,
      });
    }
    const codes = match[1]
      .split(";")
      .filter(Boolean)
      .map((n) => Number.parseInt(n, 10));
    if (codes.length === 0) {
      currentColor = undefined;
      bold = false;
      dim = false;
    } else {
      for (const code of codes) {
        if (code === 0) {
          currentColor = undefined;
          bold = false;
          dim = false;
        } else if (code === 1) {
          bold = true;
        } else if (code === 2) {
          dim = true;
        } else if (code === 22) {
          bold = false;
          dim = false;
        } else if (code === 39) {
          currentColor = undefined;
        } else if (ANSI_FG[code]) {
          currentColor = ANSI_FG[code];
        }
      }
    }
    lastIndex = regex.lastIndex;
  }

  if (lastIndex < raw.length) {
    segments.push({
      text: raw.slice(lastIndex),
      color: currentColor,
      bold,
      dim,
    });
  }

  if (segments.length === 0) {
    segments.push({ text: raw });
  }
  return segments;
}

function stripAnsiPlain(raw: string): string {
  return raw.replace(/\x1b\[[0-9;?]*[ -/]*[@-~]/g, "");
}

const SOURCE_BADGE: Record<string, { label: string; color: string }> = {
  sillytavern: { label: "ST", color: "#60cdff" },
  bridge: { label: "AGY", color: "#f9e2af" },
  tasks: { label: "TASK", color: "#a6e3a1" },
  tunnel: { label: "TUNNEL", color: "#cba6f7" },
};

export function AnsiLogView({
  compact = false,
  maxHeightClass = "h-full",
}: {
  compact?: boolean;
  maxHeightClass?: string;
}) {
  const { logs, clearLogs, addToast } = useLauncher();
  const [sourceFilter, setSourceFilter] = useState<string>("all");
  const [searchQuery, setSearchQuery] = useState("");
  const [autoScroll, setAutoScroll] = useState(true);
  const scrollRef = useRef<HTMLDivElement>(null);

  const filtered = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    return logs.filter((entry) => {
      if (sourceFilter !== "all" && entry.source !== sourceFilter) return false;
      if (q && !stripAnsiPlain(entry.text).toLowerCase().includes(q)) return false;
      return true;
    });
  }, [logs, searchQuery, sourceFilter]);

  useEffect(() => {
    if (!autoScroll) return;
    const el = scrollRef.current;
    if (el) {
      el.scrollTop = el.scrollHeight;
    }
  }, [filtered.length, autoScroll]);

  const handleCopyAll = async () => {
    const plain = filtered
      .map((l) => `[${l.timestamp}] [${l.source}] ${stripAnsiPlain(l.text)}`)
      .join("\n");
    try {
      await navigator.clipboard.writeText(plain);
      addToast({ kind: "success", title: "Copied console logs to clipboard" });
    } catch {
      addToast({ kind: "error", title: "Could not access clipboard" });
    }
  };

  return (
    <div className={`flex flex-col border border-[var(--border-control)] rounded-lg overflow-hidden ${maxHeightClass}`}>
      <div className="flex flex-wrap items-center justify-between gap-2 px-3 py-2 bg-[#1c1c1c] border-b border-[#2e2e2e] text-[#e5e5e5]">
        <div className="flex items-center gap-1">
          {[
            { id: "all", label: "All" },
            { id: "sillytavern", label: "SillyTavern" },
            { id: "bridge", label: "Bridge" },
            { id: "tasks", label: "Tasks" },
            { id: "tunnel", label: "Tunnel" },
          ].map((tab) => {
            const active = sourceFilter === tab.id;
            return (
              <button
                key={tab.id}
                type="button"
                onClick={() => setSourceFilter(tab.id)}
                className="px-2.5 py-1 rounded text-[12px] font-medium cursor-pointer transition-colors"
                style={{
                  backgroundColor: active ? "#333333" : "transparent",
                  color: active ? "#ffffff" : "#a3a3a3",
                }}
              >
                {tab.label}
              </button>
            );
          })}
        </div>

        <div className="flex items-center gap-1.5">
          {!compact && (
            <div className="relative">
              <Search className="w-3.5 h-3.5 text-[#8c8c8c] absolute left-2 top-1/2 -translate-y-1/2 pointer-events-none" />
              <input
                type="search"
                value={searchQuery}
                onChange={(e) => setSearchQuery(e.target.value)}
                placeholder="Filter output..."
                aria-label="Filter console output"
                className="pl-7 pr-2.5 py-1 rounded text-[12px] bg-[#262626] text-[#f0f0f0] border border-[#3a3a3a] focus:outline-none focus:border-[#60cdff] w-44"
              />
            </div>
          )}

          <button
            type="button"
            onClick={() => setAutoScroll((v) => !v)}
            title="Toggle auto-scroll"
            className="inline-flex items-center gap-1 px-2 py-1 rounded text-[12px] border cursor-pointer"
            style={{
              backgroundColor: autoScroll ? "rgba(96,205,255,0.16)" : "#262626",
              borderColor: autoScroll ? "rgba(96,205,255,0.4)" : "#3a3a3a",
              color: autoScroll ? "#60cdff" : "#b3b3b3",
            }}
          >
            <ArrowDownToLine className="w-3.5 h-3.5" />
            {!compact && <span>Follow</span>}
          </button>

          <button
            type="button"
            onClick={handleCopyAll}
            title="Copy visible logs"
            className="inline-flex items-center gap-1 px-2 py-1 rounded text-[12px] bg-[#262626] border border-[#3a3a3a] text-[#d4d4d4] hover:bg-[#323232] cursor-pointer"
          >
            <Copy className="w-3.5 h-3.5" />
            {!compact && <span>Copy</span>}
          </button>

          <button
            type="button"
            onClick={() => void clearLogs()}
            title="Clear console"
            className="inline-flex items-center gap-1 px-2 py-1 rounded text-[12px] bg-[#262626] border border-[#3a3a3a] text-[#d4d4d4] hover:bg-[#323232] cursor-pointer"
          >
            <Trash2 className="w-3.5 h-3.5" />
            {!compact && <span>Clear</span>}
          </button>
        </div>
      </div>

      <div
        ref={scrollRef}
        className="fluent-console-surface fluent-scroll flex-1 overflow-y-auto p-3 space-y-0.5 selectable"
      >
        {filtered.length === 0 ? (
          <div className="text-[#787878] text-[12px] py-6 text-center">
            No console output yet. Start SillyTavern or run an update/task to stream live logs here without opening terminal windows.
          </div>
        ) : (
          filtered.map((entry) => <LogRow key={entry.id} entry={entry} />)
        )}
      </div>
    </div>
  );
}

const LogRow = React.memo(function LogRow({ entry }: { entry: LogEntry }) {
  const segments = useMemo(() => parseAnsiLine(entry.text), [entry.text]);
  const badge = SOURCE_BADGE[entry.source] ?? {
    label: entry.source.toUpperCase(),
    color: "#a1a1aa",
  };

  return (
    <div className="flex items-start gap-2 leading-[1.45] break-all whitespace-pre-wrap">
      <span className="text-[#6b7280] shrink-0 select-none">[{entry.timestamp}]</span>
      <span
        className="shrink-0 text-[11px] font-semibold px-1 rounded select-none"
        style={{
          color: badge.color,
          backgroundColor: "rgba(255,255,255,0.06)",
        }}
      >
        {badge.label}
      </span>
      <span className="flex-1 min-w-0">
        {segments.map((seg, i) => (
          <span
            key={i}
            style={{
              color:
                seg.color ??
                (entry.stream === "stderr" ? "#f9c6c9" : "#e5e7eb"),
              fontWeight: seg.bold ? 600 : 400,
              opacity: seg.dim ? 0.72 : 1,
            }}
          >
            {seg.text}
          </span>
        ))}
      </span>
    </div>
  );
});
