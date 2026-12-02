import { useCallback, useEffect, useState } from "react";
import { AlertTriangle, Copy, Download, FileText, Loader2, RefreshCw } from "lucide-react";

import { api, isTauriRuntime, writeClipboardSafe } from "../api/tauri";
import { useAppStore } from "../stores/useAppStore";
import type { DiagnosticLogsSnapshot } from "../types";
import { StatusPill } from "./StatusPill";

function isAlertLine(line: string): boolean {
  const lower = line.toLowerCase();
  return (
    lower.includes("[error]") ||
    lower.includes("error") ||
    lower.includes("panic") ||
    lower.includes("failed") ||
    line.includes("失败") ||
    line.includes("错误") ||
    line.includes("异常") ||
    line.includes("崩溃") ||
    line.includes("中断")
  );
}

/** 诊断日志与错误报错排查面板：支持筛选报错/崩溃、一键复制报错及导出完整 .txt 日志 */
export function DiagnosticLogsPanel({ compact = false }: { compact?: boolean }) {
  const pushToast = useAppStore((s) => s.pushToast);
  const [snap, setSnap] = useState<DiagnosticLogsSnapshot | null>(null);
  const [loading, setLoading] = useState(false);
  const [exporting, setExporting] = useState(false);
  const [view, setView] = useState<"errors" | "all">("errors");

  const loadLogs = useCallback(async () => {
    if (!isTauriRuntime()) return;
    setLoading(true);
    try {
      const data = await api.diagnosticLogsRead();
      setSnap(data);
    } catch (err) {
      pushToast("error", `读取日志失败：${String(err)}`);
    } finally {
      setLoading(false);
    }
  }, [pushToast]);

  useEffect(() => {
    void loadLogs();
  }, [loadLogs]);

  const handleExport = async () => {
    if (!isTauriRuntime()) return;
    setExporting(true);
    try {
      const path = await api.exportDiagnosticLog();
      if (path) {
        pushToast("success", `完整诊断与崩溃日志已导出到 ${path}`);
      }
    } catch (err) {
      pushToast("error", `导出失败：${String(err)}`);
    } finally {
      setExporting(false);
    }
  };

  const errorEntries = snap
    ? [
        ...snap.crashLines.map((l) => `[崩溃记录] ${l}`),
        ...snap.recentErrors,
      ]
    : [];

  const displayLines = view === "errors" ? errorEntries : snap?.recentLines ?? [];

  const handleCopyErrors = async () => {
    const target = displayLines.length > 0 ? displayLines.join("\n") : "";
    if (!target) {
      pushToast("info", "当前列表暂无可复制的日志记录");
      return;
    }
    const ok = await writeClipboardSafe(target);
    pushToast(ok ? "success" : "error", ok ? "已复制当前日志内容" : "复制失败");
  };

  return (
    <section className={`hig-card ${compact ? "p-3.5" : "p-4"} space-y-3`}>
      <div className="flex items-center justify-between gap-2 flex-wrap">
        <div className="flex items-center gap-2 flex-wrap">
          <div className="inline-flex items-center gap-1.5 text-[14px] font-semibold text-ink">
            <FileText className="w-4 h-4 text-[var(--accent)]" />
            <span>错误报错与运行日志</span>
          </div>
          <StatusPill tone={snap && snap.errorCount + snap.crashCount > 0 ? "amber" : "green"} dot>
            {snap
              ? `报错 ${snap.errorCount} 条 · 崩溃 ${snap.crashCount} 条 · 总计 ${snap.totalLines} 条`
              : "正在读取日志..."}
          </StatusPill>
        </div>

        <div className="flex items-center gap-1.5 flex-wrap">
          <div className="inline-flex items-center p-0.5 rounded-control bg-sidebar border border-hairline">
            <button
              type="button"
              onClick={() => setView("errors")}
              className={`px-2.5 py-1 rounded-[5px] text-[12px] font-medium transition-colors ${
                view === "errors"
                  ? "bg-surface text-ink shadow-[0_1px_2px_rgba(0,0,0,0.06)]"
                  : "text-ink-secondary hover:text-ink"
              }`}
            >
              仅看报错与崩溃 ({errorEntries.length})
            </button>
            <button
              type="button"
              onClick={() => setView("all")}
              className={`px-2.5 py-1 rounded-[5px] text-[12px] font-medium transition-colors ${
                view === "all"
                  ? "bg-surface text-ink shadow-[0_1px_2px_rgba(0,0,0,0.06)]"
                  : "text-ink-secondary hover:text-ink"
              }`}
            >
              全部近期日志 ({snap?.recentLines.length ?? 0})
            </button>
          </div>

          <button
            type="button"
            disabled={loading || !isTauriRuntime()}
            onClick={() => void loadLogs()}
            className="inline-flex items-center gap-1 px-2.5 py-1 rounded-control border border-hairline bg-surface hover:bg-surface-hover text-[12px] text-ink disabled:opacity-50"
          >
            {loading ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : (
              <RefreshCw className="w-3.5 h-3.5 text-ink-secondary" />
            )}
            刷新
          </button>

          <button
            type="button"
            onClick={() => void handleCopyErrors()}
            className="inline-flex items-center gap-1 px-2.5 py-1 rounded-control border border-hairline bg-surface hover:bg-surface-hover text-[12px] text-ink"
          >
            <Copy className="w-3.5 h-3.5 text-ink-secondary" />
            复制
          </button>

          <button
            type="button"
            disabled={exporting || !isTauriRuntime()}
            onClick={() => void handleExport()}
            className="inline-flex items-center gap-1 px-2.5 py-1 rounded-control bg-[var(--accent)] hover:bg-[var(--accent-hover)] text-white text-[12px] font-medium disabled:opacity-50"
          >
            {exporting ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : (
              <Download className="w-3.5 h-3.5" />
            )}
            {exporting ? "导出中..." : "导出完整日志 (.txt)"}
          </button>
        </div>
      </div>

      {snap?.logPath && (
        <div className="text-[11px] text-ink-secondary truncate select-text">
          日志路径：{snap.logPath}（导出时自动合并历史轮换日志与崩溃日志 `startup-error.log`）
        </div>
      )}

      <div
        className={`rounded-control bg-sidebar border border-hairline ${
          compact ? "max-h-[190px]" : "max-h-[300px]"
        } overflow-y-auto overscroll-contain p-2.5 space-y-1 font-mono text-[11.5px] leading-relaxed`}
      >
        {displayLines.length === 0 ? (
          <div className="py-4 text-center text-ink-secondary font-sans text-[12.5px] flex items-center justify-center gap-1.5">
            {view === "errors" ? (
              <>
                <AlertTriangle className="w-3.5 h-3.5 text-[var(--status-green)]" />
                近期未记录报错或崩溃信息，运行正常
              </>
            ) : (
              "暂时还没有写入运行日志"
            )}
          </div>
        ) : (
          displayLines.map((line, idx) => (
            <div
              key={`${idx}-${line.slice(0, 32)}`}
              className={`px-2 py-1 rounded-[5px] break-all select-text ${
                isAlertLine(line)
                  ? "bg-[var(--status-red-soft)]/55 text-[var(--status-red)]"
                  : "text-ink"
              }`}
            >
              {line}
            </div>
          ))
        )}
      </div>
    </section>
  );
}
