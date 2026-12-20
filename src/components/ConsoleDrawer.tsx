import { ChevronDown, Maximize2 } from "lucide-react";
import { useLauncher } from "../context/LauncherContext";
import { AnsiLogView } from "./AnsiLogView";

export function ConsoleDrawer() {
  const {
    activeTab,
    consoleDrawerOpen,
    setConsoleDrawerOpen,
    setActiveTab,
    logs,
  } = useLauncher();

  if (!consoleDrawerOpen || activeTab === "console") {
    return null;
  }

  return (
    <div className="border-t border-[var(--border-control)] bg-[var(--bg-card)] px-4 pt-2 pb-3 shrink-0">
      <div className="flex items-center justify-between mb-1.5">
        <div className="flex items-center gap-2 text-[12px] font-semibold text-[var(--text-secondary)]">
          <span>Live Console Drawer</span>
          <span className="text-[11px] font-normal text-[var(--text-tertiary)]">
            ({logs.length} lines)
          </span>
        </div>
        <div className="flex items-center gap-1.5">
          <button
            type="button"
            className="fluent-btn fluent-btn-subtle !min-h-6 !px-2 text-[12px]"
            onClick={() => {
              setConsoleDrawerOpen(false);
              setActiveTab("console");
            }}
          >
            <Maximize2 className="w-3.5 h-3.5" />
            Full Console
          </button>
          <button
            type="button"
            aria-label="Collapse console drawer"
            className="fluent-btn fluent-btn-subtle !min-h-6 !px-2 text-[12px]"
            onClick={() => setConsoleDrawerOpen(false)}
          >
            <ChevronDown className="w-4 h-4" />
            Hide
          </button>
        </div>
      </div>
      <div className="h-52">
        <AnsiLogView compact />
      </div>
    </div>
  );
}
