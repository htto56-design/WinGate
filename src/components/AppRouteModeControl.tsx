import { useState } from "react";
import { Shield } from "lucide-react";

import { useAppStore } from "../stores/useAppStore";
import type { AppRouteMode } from "../types";
import { isProtectedRouteExe, resolveAppRouteMode } from "../utils/appFamilies";
import { StatusPill } from "./StatusPill";

const OPTIONS: Array<{ mode: AppRouteMode; label: string }> = [
  { mode: "direct", label: "强制本地" },
  { mode: "proxy", label: "强制代理" },
  { mode: "default", label: "不管" },
];

/** 三态路由管理开关：强制本地 / 强制代理 / 不管（跟随默认规则） */
export function AppRouteModeControl({
  exeName,
  displayName,
  compact = false,
}: {
  exeName: string;
  displayName?: string;
  compact?: boolean;
}) {
  const settings = useAppStore((s) => s.settings);
  const directMode = useAppStore((s) => s.gateway.directMode);
  const busy = useAppStore(
    (s) => s.loading.togglingDirect || s.loading.togglingTakeover
  );
  const setAppRouteMode = useAppStore((s) => s.setAppRouteMode);
  const [saving, setSaving] = useState(false);

  if (isProtectedRouteExe(exeName)) {
    return (
      <StatusPill tone="neutral" className="text-[11px] px-2 py-0.5 whitespace-nowrap">
        <Shield className="w-3 h-3" />
        核心受保护
      </StatusPill>
    );
  }

  const currentMode = resolveAppRouteMode(exeName, settings);

  const handleSelect = async (
    e: React.MouseEvent,
    nextMode: AppRouteMode
  ) => {
    e.stopPropagation();
    if (saving || busy || nextMode === currentMode) return;
    setSaving(true);
    try {
      await setAppRouteMode(exeName, nextMode, displayName);
    } finally {
      setSaving(false);
    }
  };

  return (
    <div
      role="group"
      aria-label={`${displayName || exeName} 分流方式`}
      onClick={(e) => e.stopPropagation()}
      onKeyDown={(e) => e.stopPropagation()}
      className={`inline-flex items-center rounded-control bg-sidebar border border-hairline/80 p-0.5 shrink-0 ${
        saving ? "opacity-65 pointer-events-none" : ""
      }`}
    >
      {OPTIONS.map((opt) => {
        const active = currentMode === opt.mode;
        const activeClass =
          opt.mode === "direct"
            ? "bg-[var(--status-green-soft)] text-[var(--status-green)] border border-[var(--status-green)]/45 font-semibold"
            : opt.mode === "proxy"
            ? "bg-[var(--accent-soft)] text-[var(--accent)] border border-[var(--accent)]/45 font-semibold"
            : "bg-surface text-ink border border-hairline font-medium shadow-[0_1px_2px_rgba(0,0,0,0.06)]";

        return (
          <button
            key={opt.mode}
            type="button"
            disabled={saving || busy || (directMode && opt.mode === "proxy")}
            aria-pressed={active}
            onClick={(e) => void handleSelect(e, opt.mode)}
            className={`${
              compact ? "px-2 py-0.5 text-[11px]" : "px-2.5 py-1 text-[12px]"
            } rounded-[5px] transition-all whitespace-nowrap cursor-pointer ${
              active
                ? activeClass
                : "text-ink-secondary hover:text-ink border border-transparent"
            }`}
          >
            {opt.label}
          </button>
        );
      })}
    </div>
  );
}
