import { CheckCircle2, Info, AlertCircle, X } from "lucide-react";

import { useAppStore } from "../stores/useAppStore";

export function ToastHost() {
  const toasts = useAppStore((s) => s.toasts);
  const dismissToast = useAppStore((s) => s.dismissToast);

  if (toasts.length === 0) return null;

  return (
    <div className="fixed bottom-5 right-5 z-50 flex flex-col gap-2 max-w-[360px]">
      {toasts.map((t) => {
        const icon =
          t.tone === "success" ? (
            <CheckCircle2 className="w-4 h-4 text-[var(--status-green)] shrink-0" strokeWidth={1.75} />
          ) : t.tone === "error" ? (
            <AlertCircle className="w-4 h-4 text-[var(--status-red)] shrink-0" strokeWidth={1.75} />
          ) : t.tone === "warning" ? (
            <AlertCircle className="w-4 h-4 text-[var(--status-amber)] shrink-0" strokeWidth={1.75} />
          ) : (
            <Info className="w-4 h-4 text-[var(--accent)] shrink-0" strokeWidth={1.75} />
          );

        return (
          <div
            key={t.id}
            className="flex items-center gap-2.5 px-3.5 py-2.5 rounded-card bg-surface border border-hairline shadow-[var(--shadow-popover)] text-[13px] text-ink"
          >
            {icon}
            <span className="flex-1 leading-snug">{t.message}</span>
            <button
              type="button"
              onClick={() => dismissToast(t.id)}
              className="text-ink-secondary hover:text-ink transition-colors"
              aria-label="关闭提示"
            >
              <X className="w-3.5 h-3.5" strokeWidth={1.75} />
            </button>
          </div>
        );
      })}
    </div>
  );
}
