import { useMemo, useState } from "react";
import {
  Activity,
  ArrowDown,
  ArrowUp,
  Cable,
  GitBranch,
  Loader2,
  Lock,
  Network,
  RefreshCw,
  Search,
  ShieldAlert,
  Wifi,
} from "lucide-react";

import { StatusPill } from "../components/StatusPill";
import { useAppStore } from "../stores/useAppStore";
import { formatBytes, formatSpeed } from "../utils/format";

type TrafficSubTab = "channels" | "processes" | "ports" | "adapters";
type PortFilter = "all" | "exposed" | "in_use" | "high";

function channelTone(
  channelId: string
): "blue" | "amber" | "green" | "neutral" {
  switch (channelId) {
    case "wingate_proxy":
      return "blue";
    case "external_proxy":
      return "amber";
    case "direct_nic":
      return "green";
    default:
      return "neutral";
  }
}

export function DevicesPage() {
  const telemetry = useAppStore((s) => s.telemetry);
  const inspector = useAppStore((s) => s.inspector);
  const refreshingPorts = useAppStore((s) => s.loading.refreshingPorts);
  const setInspector = useAppStore((s) => s.setInspector);
  const refreshOpenPorts = useAppStore((s) => s.refreshOpenPorts);

  const [subTab, setSubTab] = useState<TrafficSubTab>("processes");
  const [keyword, setKeyword] = useState("");
  const [selectedChannel, setSelectedChannel] = useState<string>("all");
  const [portFilter, setPortFilter] = useState<PortFilter>("all");

  const filteredFlows = useMemo(() => {
    const q = keyword.trim().toLowerCase();
    return telemetry.liveFlows.filter((f) => {
      if (selectedChannel !== "all" && f.channelId !== selectedChannel) {
        return false;
      }
      if (!q) return true;
      return (
        f.displayName.toLowerCase().includes(q) ||
        f.processName.toLowerCase().includes(q) ||
        f.resolvedDomain.toLowerCase().includes(q) ||
        f.serviceLabel.toLowerCase().includes(q) ||
        f.remoteTarget.toLowerCase().includes(q) ||
        f.exitLabel.toLowerCase().includes(q) ||
        f.remoteCountry.toLowerCase().includes(q)
      );
    });
  }, [telemetry.liveFlows, selectedChannel, keyword]);

  const filteredProcesses = useMemo(() => {
    const q = keyword.trim().toLowerCase();
    if (!q) return telemetry.topProcesses;
    return telemetry.topProcesses.filter(
      (p) =>
        p.displayName.toLowerCase().includes(q) ||
        p.name.toLowerCase().includes(q) ||
        p.channels.some((c) => c.toLowerCase().includes(q)) ||
        p.services.some((s) => s.toLowerCase().includes(q))
    );
  }, [telemetry.topProcesses, keyword]);

  const portStats = useMemo(() => {
    const total = telemetry.openPorts.length;
    const exposed = telemetry.openPorts.filter(
      (p) => p.scope === "lan_exposed"
    ).length;
    const inUse = telemetry.openPorts.filter((p) => p.inUse).length;
    const high = telemetry.openPorts.filter(
      (p) => p.riskLevel === "high"
    ).length;
    return { total, exposed, inUse, high };
  }, [telemetry.openPorts]);

  const filteredPorts = useMemo(() => {
    const q = keyword.trim().toLowerCase();
    return telemetry.openPorts.filter((p) => {
      if (portFilter === "exposed" && p.scope !== "lan_exposed") return false;
      if (portFilter === "in_use" && !p.inUse) return false;
      if (portFilter === "high" && p.riskLevel !== "high") return false;
      if (!q) return true;
      return (
        String(p.port).includes(q) ||
        p.displayName.toLowerCase().includes(q) ||
        p.processName.toLowerCase().includes(q) ||
        p.serviceHint.toLowerCase().includes(q)
      );
    });
  }, [telemetry.openPorts, portFilter, keyword]);

  const maxDailyBytes = useMemo(() => {
    return Math.max(1, ...telemetry.dailyHistory.map((d) => d.totalBytes));
  }, [telemetry.dailyHistory]);

  const totalChannelBps = useMemo(() => {
    return telemetry.channels.reduce((acc, c) => acc + c.totalBps, 0);
  }, [telemetry.channels]);

  return (
    <div className="space-y-5">

      {/* 4 项本机监控核心指标（纯展示不乱跳） */}
      <section className="grid grid-cols-4 gap-3">
        <div className="hig-card p-3.5 space-y-1">
          <div className="flex items-center justify-between text-[12px] text-ink-secondary">
            <span>今日下载</span>
            <ArrowDown
              className="w-3.5 h-3.5 text-[var(--accent)]"
              strokeWidth={1.5}
            />
          </div>
          <div className="text-[18px] font-semibold text-ink tabular-nums">
            {formatBytes(telemetry.todayDownBytes)}
          </div>
          <div className="text-[12px] text-ink-secondary tabular-nums">
            实时 {formatSpeed(telemetry.downBps)}
          </div>
        </div>

        <div className="hig-card p-3.5 space-y-1">
          <div className="flex items-center justify-between text-[12px] text-ink-secondary">
            <span>今日上传</span>
            <ArrowUp
              className="w-3.5 h-3.5 text-[var(--status-green)]"
              strokeWidth={1.5}
            />
          </div>
          <div className="text-[18px] font-semibold text-ink tabular-nums">
            {formatBytes(telemetry.todayUpBytes)}
          </div>
          <div className="text-[12px] text-ink-secondary tabular-nums">
            实时 {formatSpeed(telemetry.upBps)}
          </div>
        </div>

        <div className="hig-card p-3.5 space-y-1">
          <div className="flex items-center justify-between text-[12px] text-ink-secondary">
            <span>联网软件</span>
            <GitBranch
              className="w-3.5 h-3.5 text-ink-secondary"
              strokeWidth={1.5}
            />
          </div>
          <div className="text-[18px] font-semibold text-ink tabular-nums">
            {telemetry.topProcesses.length} 个
          </div>
          <div className="text-[12px] text-ink-secondary tabular-nums">
            {telemetry.activeConnections} 条实时连接
          </div>
        </div>

        <div className="hig-card p-3.5 space-y-1">
          <div className="flex items-center justify-between text-[12px] text-ink-secondary">
            <span>开放端口</span>
            <Lock className="w-3.5 h-3.5 text-ink-secondary" strokeWidth={1.5} />
          </div>
          <div className="text-[18px] font-semibold text-ink tabular-nums">
            {portStats.total} 个
          </div>
          <div className="text-[12px] text-ink-secondary tabular-nums">
            对外 {portStats.exposed} · 使用中 {portStats.inUse}
          </div>
        </div>
      </section>

      {/* 四段式视图切换条 + 搜索框 */}
      <div className="flex items-center justify-between gap-3 flex-wrap">
        <div className="inline-flex items-center p-0.5 rounded-control bg-[var(--bg-control)] border border-hairline/60">
          {(
            [
              { id: "processes", label: "联网软件" },
              { id: "channels", label: "实时连接与出口" },
              {
                id: "ports",
                label: `开放端口 (${portStats.total})`,
              },
              { id: "adapters", label: "网卡与 7 天历史" },
            ] as Array<{ id: TrafficSubTab; label: string }>
          ).map((t) => (
            <button
              key={t.id}
              type="button"
              onClick={() => {
                setSubTab(t.id);
                setKeyword("");
              }}
              className={`px-3 py-1.5 rounded-[6px] text-[13px] font-medium transition-all ${
                subTab === t.id
                  ? "bg-surface text-ink shadow-[0_1px_2px_rgba(0,0,0,0.08)]"
                  : "text-ink-secondary hover:text-ink"
              }`}
            >
              {t.label}
            </button>
          ))}
        </div>

        {subTab !== "adapters" && (
          <div className="flex items-center gap-2">
            <div className="relative">
              <Search
                className="w-3.5 h-3.5 text-ink-secondary absolute left-2.5 top-1/2 -translate-y-1/2 pointer-events-none"
                strokeWidth={1.5}
              />
              <input
                type="text"
                value={keyword}
                onChange={(e) => setKeyword(e.target.value)}
                placeholder={
                  subTab === "ports"
                    ? "搜端口号或占用程序"
                    : subTab === "channels"
                    ? "搜应用、域名、服务或出口"
                    : "搜应用名、服务或出口"
                }
                className="w-[210px] pl-8 pr-2.5 py-1.5 rounded-control bg-sidebar border border-hairline text-[13px] text-ink placeholder:text-ink-secondary/70 focus:outline-none focus:border-[var(--accent)]"
              />
            </div>

            {subTab === "ports" && (
              <button
                type="button"
                disabled={refreshingPorts}
                onClick={() => void refreshOpenPorts()}
                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-control border border-hairline bg-surface hover:bg-surface-hover text-[13px] text-ink transition-colors"
              >
                {refreshingPorts ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                ) : (
                  <RefreshCw className="w-3.5 h-3.5 text-ink-secondary" />
                )}
                刷新
              </button>
            )}
          </div>
        )}
      </div>

      {/* Tab 1：实时流向与出口（哪个应用 -> 哪条服务/域名 -> 走哪个出口） */}
      {subTab === "channels" && (
        <div className="space-y-4">
          {!telemetry.monitoringLocal ? (
            <div className="hig-group-box p-6 text-center text-[13px] text-ink-secondary">
              已暂停后台本机流量统计；可在左侧「软件设置」中重新开启流量记录。
            </div>
          ) : (
            <>
              {/* 各出口通道概览卡片（点击按出口过滤下方流向明细） */}
              <div className="grid grid-cols-2 gap-3">
                {telemetry.channels.length === 0 ? (
                  <div className="col-span-2 hig-group-box p-6 text-center text-[13px] text-ink-secondary">
                    暂无活跃连接（数据每 2 秒自动刷新）
                  </div>
                ) : (
                  telemetry.channels.map((ch) => {
                    const pct =
                      totalChannelBps > 0
                        ? Math.round((ch.totalBps / totalChannelBps) * 100)
                        : 0;
                    const active = selectedChannel === ch.channelId;

                    return (
                      <button
                        key={ch.channelId}
                        type="button"
                        onClick={() =>
                          setSelectedChannel(active ? "all" : ch.channelId)
                        }
                        className={`hig-card p-4 text-left space-y-2 transition-colors ${
                          active
                            ? "border-[var(--accent)] bg-[var(--accent-soft)]/35"
                            : "hover:bg-surface-hover"
                        }`}
                      >
                        <div className="flex items-center justify-between gap-2">
                          <StatusPill tone={channelTone(ch.channelId)} dot>
                            {ch.label}
                          </StatusPill>
                          <span className="text-[14px] font-semibold text-ink tabular-nums">
                            {formatSpeed(ch.totalBps)}
                          </span>
                        </div>
                        <div className="text-[12px] text-ink-secondary truncate">
                          {ch.detail}
                        </div>
                        <div className="flex items-center justify-between text-[12px] text-ink-secondary tabular-nums pt-1 border-t border-hairline">
                          <span>
                            {ch.processCount} 个后台应用 · {ch.connections} 条连接
                          </span>
                          <span>
                            {totalChannelBps > 0
                              ? `占比 ${pct}%`
                              : "静默保活中"}
                          </span>
                        </div>
                      </button>
                    );
                  })
                )}
              </div>

              {/* 精细到「应用 + 域名/服务 + 目标地 + 精确出口 + 实时速率」的流向表 */}
              <div className="space-y-2.5">
                <div className="flex items-center justify-between gap-2">
                  <div className="text-[14px] font-semibold text-ink">
                    后台实时流向明细（{filteredFlows.length}）
                    <span className="text-[12px] font-normal text-ink-secondary ml-2">
                      点击任意行在右侧查看完整路径与端口详情
                    </span>
                  </div>
                  {selectedChannel !== "all" && (
                    <button
                      type="button"
                      onClick={() => setSelectedChannel("all")}
                      className="text-[12px] text-[var(--accent)] hover:underline"
                    >
                      显示全部通道
                    </button>
                  )}
                </div>

                {filteredFlows.length === 0 ? (
                  <div className="hig-group-box p-6 text-center text-[13px] text-ink-secondary">
                    当前筛选条件下暂无活跃流向连接
                  </div>
                ) : (
                  <div className="hig-card divide-y divide-hairline overflow-hidden">
                    {filteredFlows.map((flow) => {
                      const isInspected =
                        inspector?.kind === "flow" &&
                        inspector.flowId === flow.id;
                      return (
                        <button
                          key={flow.id}
                          type="button"
                          onClick={() =>
                            setInspector({ kind: "flow", flowId: flow.id })
                          }
                          className={`w-full min-h-[60px] px-4 py-2.5 flex items-center justify-between gap-3 text-left transition-colors ${
                            isInspected
                              ? "bg-[var(--accent-soft)]"
                              : "hover:bg-surface-hover"
                          }`}
                        >
                          {/* 左侧：应用名 + 访问的服务/域名 + 国家归属 */}
                          <div className="min-w-0 flex-1 space-y-0.5">
                            <div className="flex items-center gap-2 min-w-0">
                              <span className="text-[14px] font-medium text-ink truncate">
                                {flow.displayName}
                              </span>
                              <span className="text-[12px] text-ink-secondary shrink-0">
                                →
                              </span>
                              <span className="text-[14px] leading-none shrink-0">
                                {flow.remoteFlag}
                              </span>
                              <span className="text-[13px] font-medium text-ink truncate">
                                {flow.serviceLabel}
                              </span>
                              <span className="text-[12px] text-ink-secondary shrink-0">
                                {flow.remoteCountry}
                              </span>
                            </div>

                            <div className="text-[12px] text-ink-secondary truncate tabular-nums">
                              {flow.resolvedDomain
                                ? `${flow.resolvedDomain} · ${flow.remoteTarget}`
                                : flow.remoteTarget}
                              <span className="mx-1.5 opacity-50">|</span>
                              本机 :{flow.localPort}
                            </div>
                          </div>

                          {/* 中间：精确所走出口胶囊 */}
                          <div className="shrink-0 max-w-[230px]">
                            <StatusPill
                              tone={channelTone(flow.channelId)}
                              dot
                              className="max-w-full truncate"
                            >
                              {flow.exitLabel}
                            </StatusPill>
                          </div>

                          {/* 右侧：实时速率 + 本连接累计 */}
                          <div className="w-[106px] text-right shrink-0 tabular-nums">
                            <div className="text-[13px] font-medium text-ink">
                              ↓ {formatSpeed(flow.downBps)}
                            </div>
                            <div className="text-[12px] text-ink-secondary">
                              {flow.upBps > 0
                                ? `↑ ${formatSpeed(flow.upBps)}`
                                : `累计 ${formatBytes(flow.sessionBytes)}`}
                            </div>
                          </div>
                        </button>
                      );
                    })}
                  </div>
                )}
              </div>
            </>
          )}
        </div>
      )}

      {/* Tab 2：后台联网应用全景排行（附带每个应用所走出口 + 访问的服务标签） */}
      {subTab === "processes" && (
        <div className="space-y-3">
          {filteredProcesses.length === 0 ? (
            <div className="hig-group-box p-6 text-center text-[13px] text-ink-secondary">
              {keyword.trim()
                ? "没有找到匹配该条件的后台应用"
                : "暂未发现正在联网的软件（数据每 2 秒自动刷新）"}
            </div>
          ) : (
            <div className="hig-card divide-y divide-hairline overflow-hidden">
              {filteredProcesses.map((proc) => {
                const totalSpeed = proc.downBps + proc.upBps;
                const isInspected =
                  inspector?.kind === "process" &&
                  inspector.processName === proc.name;

                return (
                  <button
                    key={proc.name}
                    type="button"
                    onClick={() =>
                      setInspector({ kind: "process", processName: proc.name })
                    }
                    className={`w-full px-4 py-3 flex items-center justify-between gap-4 text-left transition-colors ${
                      isInspected
                        ? "bg-[var(--accent-soft)]"
                        : "hover:bg-surface-hover"
                    }`}
                  >
                    <div className="flex items-start gap-3 min-w-0 flex-1">
                      <div
                        className={`w-8 h-8 rounded-control flex items-center justify-center shrink-0 mt-0.5 ${
                          totalSpeed > 0
                            ? "bg-[var(--accent-soft)] text-[var(--accent)]"
                            : "bg-sidebar text-ink-secondary"
                        }`}
                      >
                        <Activity className="w-4 h-4" strokeWidth={1.5} />
                      </div>
                      <div className="min-w-0 space-y-1">
                        <div className="flex items-center gap-2 flex-wrap">
                          <span className="text-[14px] font-medium text-ink truncate">
                            {proc.displayName}
                          </span>
                          <span className="text-[12px] text-ink-secondary">
                            {proc.name} · {proc.tcpConnections} 连接
                          </span>
                        </div>

                        {/* 该应用当前正在走的出口通道与服务 */}
                        <div className="flex items-center gap-1.5 flex-wrap">
                          {proc.channels.slice(0, 2).map((ch) => (
                            <span
                              key={ch}
                              className="px-2 py-0.5 rounded-pill bg-sidebar border border-hairline text-[12px] text-ink"
                            >
                              出口：{ch}
                            </span>
                          ))}
                          {proc.services.slice(0, 3).map((svc) => (
                            <span
                              key={svc}
                              className="px-2 py-0.5 rounded-pill bg-[var(--accent-soft)] text-[var(--accent)] text-[12px]"
                            >
                              {svc}
                            </span>
                          ))}
                        </div>
                      </div>
                    </div>

                    <div className="flex items-center gap-4 shrink-0">
                      <div className="text-right">
                        <div className="text-[13px] font-medium text-ink tabular-nums">
                          ↓ {formatSpeed(proc.downBps)}
                        </div>
                        <div className="text-[12px] text-ink-secondary tabular-nums">
                          ↑ {formatSpeed(proc.upBps)}
                        </div>
                      </div>

                      <div className="w-[82px] text-right">
                        <div className="text-[12px] text-ink-secondary">
                          本次累计
                        </div>
                        <div className="text-[13px] font-medium text-ink tabular-nums">
                          {formatBytes(proc.sessionBytes)}
                        </div>
                      </div>
                    </div>
                  </button>
                );
              })}
            </div>
          )}
        </div>
      )}

      {/* Tab 3：本机开放监听端口与使用状态审计 */}
      {subTab === "ports" && (
        <div className="space-y-3">
          <div className="flex items-center gap-2 flex-wrap">
            {(
              [
                { id: "all", label: `全部端口 (${portStats.total})` },
                { id: "exposed", label: `对外开放 (${portStats.exposed})` },
                { id: "in_use", label: `正在被使用 (${portStats.inUse})` },
                { id: "high", label: `敏感端口 (${portStats.high})` },
              ] as Array<{ id: PortFilter; label: string }>
            ).map((f) => (
              <button
                key={f.id}
                type="button"
                onClick={() => setPortFilter(f.id)}
                className={`px-3 py-1 rounded-pill text-[12px] font-medium border transition-colors ${
                  portFilter === f.id
                    ? "bg-[var(--accent)] text-white border-[var(--accent)]"
                    : "bg-surface text-ink-secondary border-hairline hover:text-ink"
                }`}
              >
                {f.label}
              </button>
            ))}
          </div>

          {filteredPorts.length === 0 ? (
            <div className="hig-group-box p-6 text-center text-[13px] text-ink-secondary">
              当前筛选条件下没有开放端口记录
            </div>
          ) : (
            <div className="hig-card divide-y divide-hairline overflow-hidden">
              {filteredPorts.map((p) => {
                const portKey = `${p.protocol}-${p.port}-${p.bindAddress}`;
                const isInspected =
                  inspector?.kind === "port" && inspector.key === portKey;

                return (
                  <button
                    key={portKey}
                    type="button"
                    onClick={() => setInspector({ kind: "port", key: portKey })}
                    className={`w-full min-h-[56px] px-4 py-2.5 flex items-center justify-between gap-3 text-left transition-colors ${
                      isInspected
                        ? "bg-[var(--accent-soft)]"
                        : "hover:bg-surface-hover"
                    }`}
                  >
                    <div className="flex items-center gap-3 min-w-0 flex-1">
                      <div
                        className={`w-8 h-8 rounded-control flex items-center justify-center shrink-0 ${
                          p.riskLevel === "high"
                            ? "bg-[var(--status-red-soft)] text-[var(--status-red)]"
                            : p.scope === "lan_exposed"
                            ? "bg-[var(--status-amber-soft)] text-[var(--status-amber)]"
                            : "bg-sidebar text-ink-secondary"
                        }`}
                      >
                        {p.riskLevel === "high" ? (
                          <ShieldAlert className="w-4 h-4" strokeWidth={1.75} />
                        ) : (
                          <Network className="w-4 h-4" strokeWidth={1.5} />
                        )}
                      </div>

                      <div className="min-w-0">
                        <div className="flex items-center gap-2">
                          <span className="text-[14px] font-semibold text-ink tabular-nums">
                            {p.protocol} :{p.port}
                          </span>
                          <span className="text-[12px] text-ink-secondary truncate">
                            {p.serviceHint}
                          </span>
                        </div>
                        <div className="text-[12px] text-ink-secondary truncate mt-0.5">
                          占用程序：{p.displayName}（{p.processName}）· 绑定{" "}
                          <span className="tabular-nums">{p.bindAddress}</span>
                        </div>
                      </div>
                    </div>

                    <div className="flex items-center gap-2 shrink-0">
                      <StatusPill tone={p.inUse ? "blue" : "neutral"}>
                        {p.inUse
                          ? `正在使用 (${p.activePeers})`
                          : "等待连接"}
                      </StatusPill>

                      <StatusPill
                        tone={
                          p.riskLevel === "high"
                            ? "red"
                            : p.scope === "lan_exposed"
                            ? "amber"
                            : "green"
                        }
                        dot
                      >
                        {p.riskLevel === "high"
                          ? "敏感对外"
                          : p.scope === "lan_exposed"
                          ? "局域网可连"
                          : "仅本机"}
                      </StatusPill>
                    </div>
                  </button>
                );
              })}
            </div>
          )}
        </div>
      )}

      {/* Tab 4：本机活跃网卡与近 7 天用量趋势 */}
      {subTab === "adapters" && (
        <div className="space-y-5">
          {telemetry.adapters.length > 0 && (
            <section className="space-y-3">
              <h2 className="text-[15px] font-semibold text-ink">本机活跃网卡</h2>
              <div className="grid grid-cols-2 gap-3">
                {telemetry.adapters.map((nic) => (
                  <div key={nic.id} className="hig-card p-4 space-y-2.5">
                    <div className="flex items-start justify-between gap-2">
                      <div className="flex items-center gap-2.5 min-w-0">
                        <div className="w-8 h-8 rounded-control bg-sidebar border border-hairline flex items-center justify-center text-ink-secondary shrink-0">
                          {nic.adapterType === "wifi" ? (
                            <Wifi className="w-4 h-4" strokeWidth={1.5} />
                          ) : (
                            <Cable className="w-4 h-4" strokeWidth={1.5} />
                          )}
                        </div>
                        <div className="min-w-0">
                          <div className="text-[14px] font-medium text-ink truncate">
                            {nic.name}
                          </div>
                          <div className="text-[12px] text-ink-secondary truncate">
                            {nic.description}
                          </div>
                        </div>
                      </div>
                      {nic.isPrimary && <StatusPill tone="green">主网卡</StatusPill>}
                    </div>

                    <div className="flex items-center justify-between text-[12px] pt-2 border-t border-hairline tabular-nums">
                      <span className="text-ink">
                        ↓ {formatSpeed(nic.downBps)} · ↑ {formatSpeed(nic.upBps)}
                      </span>
                      <span className="text-ink-secondary">
                        开机累计{" "}
                        {formatBytes(nic.totalInBytes + nic.totalOutBytes)}
                      </span>
                    </div>
                  </div>
                ))}
              </div>
            </section>
          )}

          {telemetry.dailyHistory.length > 0 && (
            <section className="hig-card p-5 space-y-4">
              <div className="flex items-center justify-between">
                <div>
                  <h2 className="text-[15px] font-semibold text-ink">
                    最近 7 天本机用量
                  </h2>
                  <p className="text-[12px] text-ink-secondary mt-0.5">
                    自动保存在本地，重启电脑不丢失
                  </p>
                </div>
                <span className="text-[12px] text-ink-secondary tabular-nums">
                  7 天合计{" "}
                  {formatBytes(
                    telemetry.dailyHistory.reduce(
                      (acc, d) => acc + d.totalBytes,
                      0
                    )
                  )}
                </span>
              </div>

              <div className="grid grid-cols-7 gap-3 items-end h-[116px] pt-2">
                {telemetry.dailyHistory.map((day, idx) => {
                  const pct = Math.max(
                    6,
                    Math.round((day.totalBytes / maxDailyBytes) * 100)
                  );
                  const isToday = idx === telemetry.dailyHistory.length - 1;

                  return (
                    <div
                      key={day.dateKey}
                      className="h-full flex flex-col items-center justify-end gap-1.5"
                    >
                      <span className="text-[12px] text-ink-secondary tabular-nums">
                        {day.totalBytes > 0 ? formatBytes(day.totalBytes) : "0"}
                      </span>
                      <div className="w-full max-w-[34px] flex-1 flex items-end">
                        <div
                          className={`w-full rounded-t-[6px] transition-all duration-300 ${
                            isToday
                              ? "bg-[var(--accent)]"
                              : "bg-ink-secondary/25"
                          }`}
                          style={{ height: `${pct}%` }}
                        />
                      </div>
                      <span
                        className={`text-[12px] ${
                          isToday
                            ? "font-medium text-ink"
                            : "text-ink-secondary"
                        }`}
                      >
                        {day.label}
                      </span>
                    </div>
                  );
                })}
              </div>
            </section>
          )}
        </div>
      )}
    </div>
  );
}
