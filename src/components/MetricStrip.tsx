import { Activity, ArrowDown, ArrowUp, Database } from "lucide-react";

import { formatBytes, formatSpeed } from "../utils/format";

interface MetricStripProps {
  downBps: number;
  upBps: number;
  activeProcessCount: number;
  activeConnections: number;
  todayTotalBytes: number;
  todayDownBytes: number;
  todayUpBytes: number;
  monitoringLocal: boolean;
}

export function MetricStrip({
  downBps,
  upBps,
  activeProcessCount,
  activeConnections,
  todayTotalBytes,
  todayDownBytes,
  todayUpBytes,
  monitoringLocal,
}: MetricStripProps) {
  return (
    <div className="grid grid-cols-4 gap-3.5">
      <div className="hig-card p-3.5 flex flex-col justify-between min-h-[82px]">
        <div className="flex items-center justify-between text-ink-secondary text-[12px]">
          <span>当前下载</span>
          <ArrowDown className="w-4 h-4 text-[var(--accent)]" strokeWidth={1.5} />
        </div>
        <div className="text-[19px] font-semibold tracking-tight tabular-nums text-ink mt-1.5">
          {formatSpeed(downBps)}
        </div>
      </div>

      <div className="hig-card p-3.5 flex flex-col justify-between min-h-[82px]">
        <div className="flex items-center justify-between text-ink-secondary text-[12px]">
          <span>当前上传</span>
          <ArrowUp
            className="w-4 h-4 text-[var(--status-green)]"
            strokeWidth={1.5}
          />
        </div>
        <div className="text-[19px] font-semibold tracking-tight tabular-nums text-ink mt-1.5">
          {formatSpeed(upBps)}
        </div>
      </div>

      <div className="hig-card p-3.5 flex flex-col justify-between min-h-[82px]">
        <div className="flex items-center justify-between text-ink-secondary text-[12px]">
          <span>今日流量</span>
          <Database className="w-4 h-4 text-ink-secondary" strokeWidth={1.5} />
        </div>
        <div className="mt-1.5">
          <div className="text-[19px] font-semibold tracking-tight tabular-nums text-ink">
            {formatBytes(todayTotalBytes)}
          </div>
          <div className="text-[11px] text-ink-secondary tabular-nums mt-0.5 truncate">
            ↓{formatBytes(todayDownBytes)} · ↑{formatBytes(todayUpBytes)}
          </div>
        </div>
      </div>

      <div className="hig-card p-3.5 flex flex-col justify-between min-h-[82px]">
        <div className="flex items-center justify-between text-ink-secondary text-[12px]">
          <span>联网软件</span>
          <Activity className="w-4 h-4 text-ink-secondary" strokeWidth={1.5} />
        </div>
        <div className="mt-1.5">
          <div className="text-[19px] font-semibold tracking-tight tabular-nums text-ink">
            {monitoringLocal ? `${activeProcessCount} 个` : "已暂停"}
          </div>
          {monitoringLocal && (
            <div className="text-[11px] text-ink-secondary tabular-nums mt-0.5">
              {activeConnections} 条活跃连接
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
