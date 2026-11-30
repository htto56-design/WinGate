import { AlertTriangle, LifeBuoy, X } from "lucide-react";

import { useAppStore } from "../stores/useAppStore";

export function CrashRecoveryBanner() {
  const detected = useAppStore((s) => s.gateway.uncleanExitDetected);
  const navigate = useAppStore((s) => s.setNavTab);
  const dismissCrashBanner = useAppStore((s) => s.dismissCrashBanner);

  if (!detected) return null;

  return (
    <div className="mb-4 rounded-card border border-[var(--status-amber)]/35 bg-[var(--status-amber-soft)] px-4 py-3 flex items-center justify-between gap-3">
      <div className="flex items-center gap-2.5 min-w-0">
        <AlertTriangle
          className="w-4 h-4 text-[var(--status-amber)] shrink-0"
          strokeWidth={1.75}
        />
        <div className="text-[13px] text-ink">
          <span className="font-medium">检测到上次未正常退出</span>
          <span className="text-ink-secondary ml-1.5">
            如果网页打不开，可以查看恢复选项。
          </span>
        </div>
      </div>

      <div className="flex items-center gap-2 shrink-0">
        <button
          type="button"
          onClick={() => navigate("recovery")}
          className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-control bg-[var(--status-amber)] text-white text-[12px] font-medium hover:opacity-90 transition-opacity"
        >
          <LifeBuoy className="w-3.5 h-3.5" strokeWidth={1.75} />
          查看恢复选项
        </button>
        <button
          type="button"
          onClick={() => dismissCrashBanner()}
          className="p-1.5 rounded-control text-ink-secondary hover:bg-black/5 dark:hover:bg-white/10 transition-colors"
          aria-label="关闭提醒"
        >
          <X className="w-3.5 h-3.5" strokeWidth={1.75} />
        </button>
      </div>
    </div>
  );
}
