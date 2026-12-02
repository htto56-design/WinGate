import { Globe2, Laptop } from "lucide-react";

import type { RouteAppSummary } from "../types";
import { formatSpeed } from "../utils/format";
import { StatusPill } from "./StatusPill";

interface TrafficSplitBoardProps {
  proxyBps: number;
  directBps: number;
  proxyDownBps: number;
  proxyUpBps: number;
  directDownBps: number;
  directUpBps: number;
  proxyApps: RouteAppSummary[];
  directApps: RouteAppSummary[];
  activeAdapterName: string;
}

function AppRow({
  item,
  tone,
}: {
  item: RouteAppSummary;
  tone: "blue" | "green";
}) {
  const totalBps = item.downBps + item.upBps;
  return (
    <div className="flex items-center justify-between gap-2 py-1.5 text-[12px]">
      <div className="min-w-0 flex items-center gap-2">
        <span
          className={`w-1.5 h-1.5 rounded-full shrink-0 ${
            tone === "blue" ? "bg-[var(--accent)]" : "bg-[var(--status-green)]"
          }`}
        />
        <span className="font-medium text-ink truncate">{item.displayName}</span>
        <span className="text-[11px] text-ink-secondary truncate hidden sm:inline">
          {item.viaLabel}
        </span>
      </div>
      <div className="shrink-0 flex items-center gap-2 tabular-nums">
        {totalBps > 0 && (
          <span className="text-ink font-medium">{formatSpeed(totalBps)}</span>
        )}
        <StatusPill tone={tone}>{item.connections} 连接</StatusPill>
      </div>
    </div>
  );
}

/** 首页「代理流量 vs 本地直连流量」左右双栏实时分流对照板 */
export function TrafficSplitBoard({
  proxyBps,
  directBps,
  proxyDownBps,
  proxyUpBps,
  directDownBps,
  directUpBps,
  proxyApps,
  directApps,
  activeAdapterName,
}: TrafficSplitBoardProps) {
  const proxyConns = proxyApps.reduce((acc, a) => acc + a.connections, 0);
  const directConns = directApps.reduce((acc, a) => acc + a.connections, 0);

  return (
    <section className="grid grid-cols-1 min-[980px]:grid-cols-2 gap-3.5">
      {/* 左栏：正在走代理 */}
      <div className="hig-card p-4 flex flex-col justify-between gap-3 border-[var(--accent)]/30">
        <div className="flex items-start justify-between gap-3">
          <div className="flex items-center gap-2.5 min-w-0">
            <div className="w-8 h-8 rounded-control bg-[var(--accent-soft)] text-[var(--accent)] flex items-center justify-center shrink-0">
              <Globe2 className="w-4 h-4" strokeWidth={1.8} />
            </div>
            <div className="min-w-0">
              <div className="flex items-center gap-2 flex-wrap">
                <h2 className="text-[14px] font-semibold text-ink">
                  正在走代理
                </h2>
                <StatusPill tone="blue">
                  {proxyApps.length} 个软件 · {proxyConns} 条连接
                </StatusPill>
              </div>
              <p className="text-[11px] text-ink-secondary mt-0.5 tabular-nums">
                下载 {formatSpeed(proxyDownBps)} · 上传 {formatSpeed(proxyUpBps)}
              </p>
            </div>
          </div>
          <div className="text-right shrink-0">
            <div className="text-[18px] font-semibold text-[var(--accent)] tabular-nums">
              {formatSpeed(proxyBps)}
            </div>
            <div className="text-[11px] text-ink-secondary">代理实时总速</div>
          </div>
        </div>

        <div className="border-t border-hairline pt-2 divide-y divide-hairline/60">
          {proxyApps.length === 0 ? (
            <p className="text-[12px] text-ink-secondary py-2">
              当前没有活跃软件走代理线路
            </p>
          ) : (
            proxyApps.slice(0, 6).map((app) => (
              <AppRow key={app.name} item={app} tone="blue" />
            ))
          )}
          {proxyApps.length > 6 && (
            <p className="text-[11px] text-ink-secondary pt-1.5">
              另有 {proxyApps.length - 6} 个软件正在走代理（可在左侧「软件与流量」查看全部）
            </p>
          )}
        </div>
      </div>

      {/* 右栏：正在走本地直连 */}
      <div className="hig-card p-4 flex flex-col justify-between gap-3 border-[var(--status-green)]/35">
        <div className="flex items-start justify-between gap-3">
          <div className="flex items-center gap-2.5 min-w-0">
            <div className="w-8 h-8 rounded-control bg-[var(--status-green-soft)] text-[var(--status-green)] flex items-center justify-center shrink-0">
              <Laptop className="w-4 h-4" strokeWidth={1.8} />
            </div>
            <div className="min-w-0">
              <div className="flex items-center gap-2 flex-wrap">
                <h2 className="text-[14px] font-semibold text-ink">
                  正在走本地直连
                </h2>
                <StatusPill tone="green">
                  {directApps.length} 个软件 · {directConns} 条连接
                </StatusPill>
              </div>
              <p className="text-[11px] text-ink-secondary mt-0.5 tabular-nums">
                下载 {formatSpeed(directDownBps)} · 上传 {formatSpeed(directUpBps)}
                {activeAdapterName ? ` · 网卡 ${activeAdapterName}` : ""}
              </p>
            </div>
          </div>
          <div className="text-right shrink-0">
            <div className="text-[18px] font-semibold text-[var(--status-green)] tabular-nums">
              {formatSpeed(directBps)}
            </div>
            <div className="text-[11px] text-ink-secondary">本地宽带总速</div>
          </div>
        </div>

        <div className="border-t border-hairline pt-2 divide-y divide-hairline/60">
          {directApps.length === 0 ? (
            <p className="text-[12px] text-ink-secondary py-2">
              当前没有活跃软件走本地宽带直连
            </p>
          ) : (
            directApps.slice(0, 6).map((app) => (
              <AppRow key={app.name} item={app} tone="green" />
            ))
          )}
          {directApps.length > 6 && (
            <p className="text-[11px] text-ink-secondary pt-1.5">
              另有 {directApps.length - 6} 个软件正在走本地直连（可在左侧「软件与流量」查看全部）
            </p>
          )}
        </div>
      </div>
    </section>
  );
}
