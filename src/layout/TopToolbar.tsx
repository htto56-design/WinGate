import { Activity, Minus, ShieldAlert, Square, X } from "lucide-react";

import { windowControls } from "../api/tauri";
import { useAppStore } from "../stores/useAppStore";

export function TopToolbar() {
  const status = useAppStore((s) => s.gateway.status);
  const isAdmin = useAppStore((s) => s.gateway.isAdmin);
  const forceTakeover = useAppStore((s) => s.forceTakeover);
  const isTakeover = forceTakeover.enabled;
  const minimizeToTray = useAppStore((s) => s.settings.minimizeToTray);

  const statusDotColor =
    isTakeover || status === "running"
      ? "bg-[var(--status-green)]"
      : status === "error"
      ? "bg-[var(--status-red)]"
      : status === "starting"
      ? "bg-[var(--status-amber)] animate-pulse"
      : "bg-ink-secondary/45";

  const statusText = isTakeover
    ? forceTakeover.targetKind === "app_groups"
      ? "WinGate 网卡分流中"
      : "全局接管中"
    : status === "running"
    ? "代理运行中"
    : status === "starting"
    ? "正在连接..."
    : status === "error" ? "代理连接异常" : "WinGate 代理已关闭";

  return (
    <header
      data-tauri-drag-region
      onDoubleClick={(e) => {
        if (e.target === e.currentTarget) {
          void windowControls.toggleMaximize();
        }
      }}
      className="h-[42px] shrink-0 bg-sidebar border-b border-hairline px-3.5 flex items-center justify-between gap-3 select-none"
    >
      {/* 左侧：应用名与当前一句白话状态 */}
      <div
        data-tauri-drag-region
        className="flex items-center gap-2.5 min-w-0"
      >
        <div className="w-5 h-5 rounded-[6px] bg-[var(--accent)] flex items-center justify-center shrink-0">
          <Activity size={14} className="text-white" />
        </div>
        <span
          data-tauri-drag-region
          className="text-[14px] font-semibold tracking-tight text-ink"
        >
          WinGate
        </span>
        <span className={`w-2 h-2 rounded-full shrink-0 ${statusDotColor}`} />
        <span
          data-tauri-drag-region
          className="text-[12px] text-ink-secondary truncate"
        >
          {statusText}
        </span>
        {isAdmin === false && (
          <span
            title="未获得管理员权限，请右键以管理员身份运行 WinGate"
            className="inline-flex items-center gap-1 px-2 py-0.5 rounded-pill bg-[var(--status-amber-soft)] text-[var(--status-amber)] text-[11px] font-medium"
          >
            <ShieldAlert className="w-3 h-3" />
            需管理员权限
          </span>
        )}
      </div>

      {/* 右侧：干净的窗口最小化 / 最大化 / 收进托盘按钮 */}
      <div className="flex items-center shrink-0">
        <button
          type="button"
          onClick={() => void windowControls.minimize()}
          className="w-7 h-7 rounded-[6px] flex items-center justify-center text-ink-secondary hover:bg-black/5 dark:hover:bg-white/10 hover:text-ink transition-colors"
          aria-label="最小化"
          title="最小化"
        >
          <Minus className="w-3.5 h-3.5" strokeWidth={1.75} />
        </button>
        <button
          type="button"
          onClick={() => void windowControls.toggleMaximize()}
          className="w-7 h-7 rounded-[6px] flex items-center justify-center text-ink-secondary hover:bg-black/5 dark:hover:bg-white/10 hover:text-ink transition-colors"
          aria-label="最大化或还原"
          title="最大化 / 还原"
        >
          <Square className="w-3 h-3" strokeWidth={1.75} />
        </button>
        <button
          type="button"
          onClick={() => void windowControls.close()}
          className="w-7 h-7 rounded-[6px] flex items-center justify-center text-ink-secondary hover:bg-[var(--status-red)] hover:text-white transition-colors"
          aria-label={minimizeToTray ? "收进右下角托盘" : "退出程序"}
          title={
            minimizeToTray
              ? "关闭窗口并放到右下角托盘（右键托盘可彻底退出）"
              : "退出程序"
          }
        >
          <X className="w-3.5 h-3.5" strokeWidth={1.75} />
        </button>
      </div>
    </header>
  );
}
