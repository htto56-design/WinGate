import { CheckCircle2, LifeBuoy, Loader2, XCircle } from "lucide-react";
import { DiagnosticLogsPanel } from "../components/DiagnosticLogsPanel";
import { useAppStore } from "../stores/useAppStore";

export function RecoveryPage() {
  const rescueReport = useAppStore((s) => s.rescueReport);
  const loading = useAppStore((s) => s.loading);
  const runNetworkRescue = useAppStore((s) => s.runNetworkRescue);
  return (
      <div className="space-y-4">
      <section className="hig-card p-5 space-y-3">
        <div className="flex items-center justify-between gap-4 flex-wrap">
          <div>
            <h2 className="text-[14px] font-semibold text-ink">
              恢复 Windows 默认上网设置
            </h2>
            <p className="text-[12px] text-ink-secondary mt-0.5">
              点击后会停止 WinGate 代理，关闭 Windows 系统代理，并刷新网页地址缓存。使用公司代理的电脑可能需要重新配置。
            </p>
          </div>
          <button
            type="button"
            disabled={loading.rescuing}
            onClick={() => void runNetworkRescue()}
            className="inline-flex items-center gap-2 px-4 py-2 rounded-control bg-[var(--status-red)] hover:brightness-95 disabled:opacity-60 text-white text-[13px] font-medium transition-all cursor-pointer"
          >
            {loading.rescuing ? (
              <Loader2 className="w-4 h-4 animate-spin" />
            ) : (
              <LifeBuoy className="w-4 h-4" strokeWidth={1.75} />
            )}
            {loading.rescuing ? "正在恢复..." : "一键恢复默认网络"}
          </button>
        </div>

        {rescueReport && (
          <div className="pt-3 border-t border-hairline space-y-2">
            {rescueReport.steps.map((step) => (
              <div
                key={step.label}
                className="flex items-center gap-2 text-[12px]"
              >
                {step.ok ? (
                  <CheckCircle2 className="w-3.5 h-3.5 text-[var(--status-green)] shrink-0" />
                ) : (
                  <XCircle className="w-3.5 h-3.5 text-[var(--status-red)] shrink-0" />
                )}
                <span className="font-medium text-ink">{step.label}</span>
                <span className="text-ink-secondary">— {step.detail}</span>
              </div>
            ))}
          </div>
        )}
      </section>
      <DiagnosticLogsPanel compact />
      </div>
  );
}
