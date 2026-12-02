import {
  Activity,
  Check,
  FolderOpen,
  X,
} from "lucide-react";

import { AppRouteModeControl } from "../components/AppRouteModeControl";
import { StatusPill } from "../components/StatusPill";
import { isTauriRuntime } from "../api/tauri";
import { useAppStore } from "../stores/useAppStore";
import {
  displaySample,
  resultKey,
  useNodeMeasurements,
} from "../stores/nodeMeasurements";
import { formatBytes, formatSpeed } from "../utils/format";

export function RightInspector() {
  const inspector = useAppStore((s) => s.inspector);
  const setInspector = useAppStore((s) => s.setInspector);
  const subscriptions = useAppStore((s) => s.subscriptions);
  const proxies = useAppStore((s) => s.proxies);
  const topProcesses = useAppStore((s) => s.telemetry.topProcesses);
  const liveFlows = useAppStore((s) => s.telemetry.liveFlows);
  const openPorts = useAppStore((s) => s.telemetry.openPorts);
  const selectProxy = useAppStore((s) => s.selectProxy);
  const { results, job, stopping, run: runMeasure, stop: stopMeasure } = useNodeMeasurements();
  const activeSubId = subscriptions.find((s) => s.isActive)?.id ?? "";

  const open = inspector !== null;

  const node =
    inspector?.kind === "node"
      ? proxies.nodes.find((n) => n.name === inspector.nodeName) ?? null
      : null;

  const proc =
    inspector?.kind === "process"
      ? topProcesses.find((p) => p.name === inspector.processName) ?? null
      : null;

  const flow =
    inspector?.kind === "flow"
      ? liveFlows.find((f) => f.id === inspector.flowId) ?? null
      : null;

  const portInfo =
    inspector?.kind === "port"
      ? openPorts.find(
          (p) => `${p.protocol}-${p.port}-${p.bindAddress}` === inspector.key
        ) ?? null
      : null;

  return (
    <aside
      className={`shrink-0 bg-sidebar border-l border-hairline overflow-hidden transition-[width,opacity] duration-200 ease-spring ${
        open ? "w-[300px] opacity-100" : "w-0 opacity-0 border-l-0"
      }`}
      aria-hidden={!open}
    >
      <div className="w-[300px] h-full flex flex-col">
        <div className="h-[48px] px-4 border-b border-hairline flex items-center justify-between shrink-0">
          <span className="text-[14px] font-semibold text-ink">
            {inspector?.kind === "node"
              ? "线路详情"
              : inspector?.kind === "flow"
              ? "单条流向详情"
              : inspector?.kind === "process"
              ? "应用流量详情"
              : inspector?.kind === "port"
              ? "开放端口详情"
              : "详情"}
          </span>
          <button
            type="button"
            onClick={() => setInspector(null)}
            className="w-7 h-7 rounded-control flex items-center justify-center text-ink-secondary hover:bg-black/5 dark:hover:bg-white/10 hover:text-ink transition-colors"
            aria-label="关闭检查器"
          >
            <X className="w-4 h-4" strokeWidth={1.75} />
          </button>
        </div>

        <div className="flex-1 overflow-y-auto p-4 space-y-4">
          {inspector?.kind === "node" && node && (
            <>
              <div className="hig-card p-4 space-y-3">
                <div className="flex items-start gap-2.5">
                  <span className="text-[22px] leading-none">{node.flag}</span>
                  <div className="min-w-0 flex-1">
                    <div className="text-[15px] font-semibold text-ink break-words">
                      {node.name}
                    </div>
                    <div className="text-[12px] text-ink-secondary mt-0.5">
                      {node.regionName} · {node.protocol}
                    </div>
                  </div>
                </div>

                <div className="pt-2 border-t border-hairline flex items-center justify-between text-[12px]">
                  <span className="text-ink-secondary">使用状态</span>
                  <span className="font-medium text-ink">
                    {proxies.selectedNode === node.name ? "当前正在使用" : "备用线路"}
                  </span>
                </div>
              </div>

              {(() => {
                const nodeRes = activeSubId ? results[resultKey(activeSubId, node.name)] : undefined;
                const activeThis = Boolean(job && job.subscription === activeSubId && job.name === node.name);
                return (
                  <div className="hig-card p-4 space-y-2.5 text-[12px]">
                    <div className="flex items-center justify-between">
                      <span className="font-medium text-ink">隔离测速结果</span>
                      {activeThis && (
                        <button
                          type="button"
                          disabled={stopping}
                          onClick={() => void stopMeasure()}
                          className="text-rose-500 hover:underline"
                        >
                          {stopping ? "停止中…" : "停止"}
                        </button>
                      )}
                    </div>
                    <div className="grid grid-cols-3 gap-2 tabular-nums">
                      <div className="p-2 rounded-control bg-sidebar border border-hairline">
                        <div className="text-[10px] text-ink-secondary">TCP</div>
                        <div className="font-medium text-ink mt-0.5">
                          {activeThis && job?.kind === "tcp" ? "测中…" : displaySample(nodeRes?.tcp, "tcp")}
                        </div>
                      </div>
                      <div className="p-2 rounded-control bg-sidebar border border-hairline">
                        <div className="text-[10px] text-ink-secondary">真连接</div>
                        <div className="font-medium text-ink mt-0.5">
                          {activeThis && job?.kind === "delay" ? "测中…" : displaySample(nodeRes?.delay, "delay")}
                        </div>
                      </div>
                      <div className="p-2 rounded-control bg-sidebar border border-hairline">
                        <div className="text-[10px] text-ink-secondary">下载峰值</div>
                        <div className="font-medium text-ink mt-0.5">
                          {activeThis && job?.kind === "download"
                            ? job.speed != null
                              ? `${job.speed.toFixed(1)} MB/s`
                              : "测中…"
                            : displaySample(nodeRes?.download, "download")}
                        </div>
                      </div>
                    </div>
                    {(nodeRes?.tcp?.error || nodeRes?.delay?.error || nodeRes?.download?.error) && (
                      <div className="text-[11px] text-rose-500 break-words">
                        {nodeRes?.download?.error || nodeRes?.delay?.error || nodeRes?.tcp?.error}
                      </div>
                    )}
                    <div className="grid grid-cols-3 gap-1.5 pt-0.5">
                      <button
                        type="button"
                        disabled={!activeSubId || !isTauriRuntime() || Boolean(job)}
                        onClick={() => void runMeasure(activeSubId, [node.name], "tcp")}
                        className="py-1.5 rounded-control border border-hairline bg-surface hover:bg-surface-hover disabled:opacity-50 text-ink"
                      >
                        测 TCP
                      </button>
                      <button
                        type="button"
                        disabled={!activeSubId || !isTauriRuntime() || Boolean(job)}
                        onClick={() => void runMeasure(activeSubId, [node.name], "delay")}
                        className="py-1.5 rounded-control border border-hairline bg-surface hover:bg-surface-hover disabled:opacity-50 text-ink"
                      >
                        测真连接
                      </button>
                      <button
                        type="button"
                        disabled={!activeSubId || !isTauriRuntime() || Boolean(job)}
                        onClick={() => void runMeasure(activeSubId, [node.name], "download")}
                        className="py-1.5 rounded-control border border-hairline bg-surface hover:bg-surface-hover disabled:opacity-50 text-ink"
                      >
                        测下载
                      </button>
                    </div>
                    <div className="text-[10px] text-ink-secondary">
                      通过隔离临时内核运行，不会切换首页独立 TUN 与当前上网出口。
                    </div>
                  </div>
                );
              })()}

              <div className="space-y-2">
                <button
                  type="button"
                  disabled={proxies.selectedNode === node.name}
                  onClick={() =>
                    void selectProxy(proxies.primaryGroup, node.name)
                  }
                  className="w-full py-2.5 px-3.5 rounded-control bg-[var(--accent)] hover:bg-[var(--accent-hover)] disabled:opacity-55 text-white text-[14px] font-medium flex items-center justify-center gap-2 transition-colors"
                >
                  <Check className="w-4 h-4" strokeWidth={1.75} />
                  {proxies.selectedNode === node.name
                    ? "当前已选中此线路"
                    : "切换为此地区线路"}
                </button>
              </div>
            </>
          )}

          {inspector?.kind === "flow" && (
            flow ? (
              <>
                <div className="hig-card p-4 space-y-3">
                  <div className="flex items-start gap-2.5">
                    <span className="text-[22px] leading-none">
                      {flow.remoteFlag}
                    </span>
                    <div className="min-w-0 flex-1">
                      <div className="text-[15px] font-semibold text-ink break-words">
                        {flow.serviceLabel}
                      </div>
                      <div className="text-[12px] text-ink-secondary mt-0.5 break-all">
                        {flow.resolvedDomain || flow.remoteTarget}
                      </div>
                    </div>
                  </div>

                  <div className="grid grid-cols-2 gap-2 pt-2 border-t border-hairline">
                    <div className="p-2.5 rounded-control bg-sidebar">
                      <div className="text-[12px] text-ink-secondary">实时下载</div>
                      <div className="text-[14px] font-semibold text-ink tabular-nums mt-0.5">
                        {formatSpeed(flow.downBps)}
                      </div>
                    </div>
                    <div className="p-2.5 rounded-control bg-sidebar">
                      <div className="text-[12px] text-ink-secondary">实时上传</div>
                      <div className="text-[14px] font-semibold text-ink tabular-nums mt-0.5">
                        {formatSpeed(flow.upBps)}
                      </div>
                    </div>
                  </div>

                  <div className="space-y-2 text-[12px] pt-1">
                    <div className="flex items-center justify-between gap-2">
                      <span className="text-ink-secondary shrink-0">所属应用</span>
                      <span className="font-medium text-ink truncate">
                        {flow.displayName} (#{flow.pid})
                      </span>
                    </div>
                    <div className="flex items-center justify-between gap-2">
                      <span className="text-ink-secondary shrink-0">所走出口</span>
                      <span className="font-medium text-ink truncate">
                        {flow.exitLabel}
                      </span>
                    </div>
                    <div className="flex items-center justify-between gap-2">
                      <span className="text-ink-secondary shrink-0">路由方式</span>
                      <span className="font-medium text-ink truncate">
                        {flow.matchedRule}
                      </span>
                    </div>
                    <div className="flex items-center justify-between gap-2">
                      <span className="text-ink-secondary shrink-0">目标归属地</span>
                      <span className="font-medium text-ink">
                        {flow.remoteFlag} {flow.remoteCountry}
                      </span>
                    </div>
                    <div className="flex items-center justify-between gap-2">
                      <span className="text-ink-secondary shrink-0">连接端点</span>
                      <span className="font-medium text-ink tabular-nums">
                        :{flow.localPort} → {flow.remoteTarget}
                      </span>
                    </div>
                    <div className="flex items-center justify-between gap-2">
                      <span className="text-ink-secondary shrink-0">此连接累计</span>
                      <span className="font-medium text-ink tabular-nums">
                        {formatBytes(flow.sessionBytes)}
                      </span>
                    </div>
                  </div>
                </div>

                <div className="hig-card p-3.5 space-y-2">
                  <div className="text-[12px] font-medium text-ink-secondary">
                    分流去向管理
                  </div>
                  <AppRouteModeControl
                    exeName={flow.processName}
                    displayName={flow.displayName}
                  />
                </div>

                {flow.exePath && (
                  <div className="hig-card p-3.5 space-y-1.5">
                    <div className="flex items-center gap-1.5 text-[12px] font-medium text-ink-secondary">
                      <FolderOpen className="w-3.5 h-3.5" strokeWidth={1.5} />
                      <span>应用程序路径</span>
                    </div>
                    <div className="text-[12px] text-ink break-all leading-relaxed select-text">
                      {flow.exePath}
                    </div>
                  </div>
                )}
              </>
            ) : (
              <div className="hig-card p-4 text-[13px] text-ink-secondary">
                该条连接已结束。
              </div>
            )
          )}

          {inspector?.kind === "process" && (
            proc ? (
              <>
                <div className="hig-card p-4 space-y-3">
                  <div className="flex items-start gap-2.5">
                    <div className="w-9 h-9 rounded-control bg-[var(--accent-soft)] text-[var(--accent)] flex items-center justify-center shrink-0">
                      <Activity className="w-4 h-4" strokeWidth={1.75} />
                    </div>
                    <div className="min-w-0 flex-1">
                      <div className="text-[15px] font-semibold text-ink break-words">
                        {proc.displayName}
                      </div>
                      <div className="text-[12px] text-ink-secondary mt-0.5 truncate">
                        {proc.name} · 进程 #{proc.pid}
                      </div>
                    </div>
                  </div>

                  <div className="grid grid-cols-2 gap-2 pt-2 border-t border-hairline">
                    <div className="p-2.5 rounded-control bg-sidebar">
                      <div className="text-[12px] text-ink-secondary">实时下载</div>
                      <div className="text-[14px] font-semibold text-ink tabular-nums mt-0.5">
                        {formatSpeed(proc.downBps)}
                      </div>
                    </div>
                    <div className="p-2.5 rounded-control bg-sidebar">
                      <div className="text-[12px] text-ink-secondary">实时上传</div>
                      <div className="text-[14px] font-semibold text-ink tabular-nums mt-0.5">
                        {formatSpeed(proc.upBps)}
                      </div>
                    </div>
                  </div>

                  <div className="space-y-1.5 text-[12px] pt-1">
                    <div className="flex items-center justify-between">
                      <span className="text-ink-secondary">本次运行累计</span>
                      <span className="font-medium text-ink tabular-nums">
                        {formatBytes(proc.sessionBytes)}
                      </span>
                    </div>
                    <div className="flex items-center justify-between">
                      <span className="text-ink-secondary">活跃网络连接</span>
                      <span className="font-medium text-ink tabular-nums">
                        {proc.tcpConnections} 条连接
                        {proc.udpEndpoints > 0 ? ` · ${proc.udpEndpoints} 个数据通道` : ""}
                      </span>
                    </div>
                  </div>
                </div>

                <div className="hig-card p-3.5 space-y-2">
                  <div className="text-[12px] font-medium text-ink-secondary">
                    分流去向管理
                  </div>
                  <AppRouteModeControl
                    exeName={proc.name}
                    displayName={proc.displayName}
                  />
                </div>

                {proc.channels.length > 0 && (
                  <div className="hig-card p-3.5 space-y-2">
                    <div className="text-[12px] font-medium text-ink-secondary">
                      正在使用的网络出口
                    </div>
                    <div className="flex flex-wrap gap-1.5">
                      {proc.channels.map((ch) => (
                        <span
                          key={ch}
                          className="px-2 py-0.5 rounded-pill bg-sidebar border border-hairline text-[12px] text-ink"
                        >
                          {ch}
                        </span>
                      ))}
                    </div>
                  </div>
                )}

                {proc.services.length > 0 && (
                  <div className="hig-card p-3.5 space-y-2">
                    <div className="text-[12px] font-medium text-ink-secondary">
                      当前访问的服务
                    </div>
                    <div className="flex flex-wrap gap-1.5">
                      {proc.services.map((svc) => (
                        <span
                          key={svc}
                          className="px-2 py-0.5 rounded-pill bg-[var(--accent-soft)] text-[var(--accent)] text-[12px]"
                        >
                          {svc}
                        </span>
                      ))}
                    </div>
                  </div>
                )}

                {proc.exePath && (
                  <div className="hig-card p-3.5 space-y-1.5">
                    <div className="flex items-center gap-1.5 text-[12px] font-medium text-ink-secondary">
                      <FolderOpen className="w-3.5 h-3.5" strokeWidth={1.5} />
                      <span>程序所在路径</span>
                    </div>
                    <div className="text-[12px] text-ink break-all leading-relaxed select-text">
                      {proc.exePath}
                    </div>
                  </div>
                )}

                {proc.remoteTargets.length > 0 && (
                  <div className="hig-card p-3.5 space-y-2">
                    <div className="text-[12px] font-medium text-ink-secondary">
                      当前正在连接的远端地址（{proc.remoteTargets.length}）
                    </div>
                    <div className="space-y-1">
                      {proc.remoteTargets.map((addr) => (
                        <div
                          key={addr}
                          className="text-[12px] text-ink tabular-nums px-2 py-1 rounded-[6px] bg-sidebar truncate select-text"
                        >
                          {addr}
                        </div>
                      ))}
                    </div>
                  </div>
                )}
              </>
            ) : (
              <div className="hig-card p-4 text-[13px] text-ink-secondary">
                该程序当前已停止联网或已退出。
              </div>
            )
          )}

          {inspector?.kind === "port" && (
            portInfo ? (
              <>
                <div className="hig-card p-4 space-y-3">
                  <div className="flex items-start justify-between gap-2">
                    <div>
                      <div className="text-[18px] font-semibold text-ink tabular-nums">
                        {portInfo.protocol} :{portInfo.port}
                      </div>
                      <div className="text-[12px] text-ink-secondary mt-0.5">
                        {portInfo.serviceHint}
                      </div>
                    </div>
                    <StatusPill
                      tone={
                        portInfo.riskLevel === "high"
                          ? "red"
                          : portInfo.riskLevel === "notice"
                          ? "amber"
                          : "green"
                      }
                      dot
                    >
                      {portInfo.riskLevel === "high"
                        ? "高敏感"
                        : portInfo.riskLevel === "notice"
                        ? "对外开放"
                        : "仅本机安全"}
                    </StatusPill>
                  </div>

                  <div className="space-y-2 pt-2 border-t border-hairline text-[12px]">
                    <div className="flex items-center justify-between">
                      <span className="text-ink-secondary">当前使用状态</span>
                      <span className="font-medium text-ink tabular-nums">
                        {portInfo.inUse
                          ? `正在使用（${portInfo.activePeers} 条连接）`
                          : "空闲等待连接"}
                      </span>
                    </div>
                    <div className="flex items-center justify-between">
                      <span className="text-ink-secondary">监听绑定地址</span>
                      <span className="font-medium text-ink tabular-nums">
                        {portInfo.bindAddress}
                      </span>
                    </div>
                    <div className="flex items-center justify-between">
                      <span className="text-ink-secondary">占用程序</span>
                      <span className="font-medium text-ink truncate max-w-[160px]">
                        {portInfo.displayName}
                      </span>
                    </div>
                    <div className="flex items-center justify-between">
                      <span className="text-ink-secondary">进程号</span>
                      <span className="font-medium text-ink tabular-nums">
                        #{portInfo.pid} ({portInfo.processName})
                      </span>
                    </div>
                  </div>
                </div>

                <div className="hig-card p-3.5 space-y-1.5">
                  <div className="text-[12px] font-medium text-ink-secondary">
                    安全评估说明
                  </div>
                  <p className="text-[12px] text-ink leading-relaxed">
                    {portInfo.riskReason}
                  </p>
                </div>

                {portInfo.exePath && (
                  <div className="hig-card p-3.5 space-y-1.5">
                    <div className="flex items-center gap-1.5 text-[12px] font-medium text-ink-secondary">
                      <FolderOpen className="w-3.5 h-3.5" strokeWidth={1.5} />
                      <span>程序路径</span>
                    </div>
                    <div className="text-[12px] text-ink break-all leading-relaxed select-text">
                      {portInfo.exePath}
                    </div>
                  </div>
                )}
              </>
            ) : (
              <div className="hig-card p-4 text-[13px] text-ink-secondary">
                该端口目前已关闭监听。
              </div>
            )
          )}
        </div>
      </div>
    </aside>
  );
}
